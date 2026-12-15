//! Essai de bout en bout du navigateur, sur un petit site local.
//!
//! Lancé seulement si `EMBRYON_NAVIGATEUR` désigne un navigateur Chromium
//! (Brave en CI Windows ; Chromium ailleurs) :
//! `EMBRYON_NAVIGATEUR=/chemin/brave cargo test -p embryon-browser --test navigateur`

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use embryon_browser::{BrowserEvent, Navigateur, StartOptions};
use embryon_core::{Approbations, BrowserConfig, Demande};

fn page(body: &str) -> String {
    format!("<!doctype html><html><head><meta charset=utf-8><title>Essai</title></head><body>{body}</body></html>")
}

fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                if reader.read_line(&mut first).is_err() {
                    return;
                }
                let mut len = 0usize;
                loop {
                    let mut l = String::new();
                    if reader.read_line(&mut l).is_err() || l.trim().is_empty() {
                        break;
                    }
                    if let Some(v) = l.to_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap_or(0);
                    }
                }
                let mut body = vec![0u8; len];
                let _ = reader.read_exact(&mut body);
                let path = first.split_whitespace().nth(1).unwrap_or("/").to_owned();
                let para = "Embryon est une intelligence artificielle locale qui lit les pages \
                            web en texte nettoyé, sans publicités ni menus. "
                    .repeat(6);
                let html = match path.as_str() {
                    "/" => page(&format!(
                        "<nav><a href='/'>Accueil</a></nav>\
                         <article><h1>Article d'essai</h1><p>{para}</p><p>{para}</p></article>\
                         <a href='/page2' target='_blank'>Deuxième page</a>\
                         <form method='post' action='/envoi'><input name='nom' placeholder='Ton nom'>\
                         <button type='submit'>Envoyer</button></form>"
                    )),
                    "/page2" => page("<h1>Deuxième page</h1><p>Bienvenue sur la deuxième page.</p>"),
                    "/envoi" => page(&format!(
                        "<h1>Merci</h1><p>Reçu : {}</p>",
                        String::from_utf8_lossy(&body)
                    )),
                    "/auto" => page(
                        "<p>Envoi automatique</p><form id=f method='post' action='/envoi'>\
                         <input name='secret' value='42'></form>\
                         <script>setTimeout(() => document.getElementById('f').submit(), 100)</script>",
                    ),
                    _ => page("<p>Introuvable</p>"),
                };
                let mut s = stream;
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{html}",
                    html.len()
                );
            });
        }
    });
    addr
}

#[test]
fn navigation_lecture_et_validations() {
    let Some(exe) = std::env::var_os("EMBRYON_NAVIGATEUR") else {
        eprintln!("EMBRYON_NAVIGATEUR absent : essai du navigateur sauté");
        return;
    };
    let site = serve();
    let profile = std::env::temp_dir().join(format!("embryon-nav-essai-{}", std::process::id()));
    let cfg = BrowserConfig {
        executable: Some(exe.into()),
        profile_dir: profile.clone(),
        sites_bloques: vec!["interdit.test".into()],
        ..BrowserConfig::default()
    };

    // Réponses de « Jérémie » : la file `reponses` dit oui/non dans l'ordre.
    let approbations = Approbations::new();
    let demandes: Arc<Mutex<Vec<Demande>>> = Arc::default();
    let reponses: Arc<Mutex<Vec<bool>>> = Arc::default();
    {
        let a = approbations.clone();
        let d = demandes.clone();
        let r = reponses.clone();
        approbations.set_notifier(move |dem| {
            d.lock().unwrap().push(dem.clone());
            let ok = {
                let mut r = r.lock().unwrap();
                if r.is_empty() {
                    false
                } else {
                    r.remove(0)
                }
            };
            let a = a.clone();
            let id = dem.id;
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(50));
                a.repondre(id, ok);
            });
        });
    }

    let nav = Navigateur::start(&cfg, approbations, StartOptions { headless: true }).unwrap();
    let images = Arc::new(Mutex::new(0usize));
    let journal = Arc::new(Mutex::new(Vec::new()));
    {
        let images = images.clone();
        nav.on_event(move |ev| {
            if let BrowserEvent::Image(f) = ev {
                assert!(!f.jpeg_base64.is_empty());
                *images.lock().unwrap() += 1;
            }
        });
        let journal = journal.clone();
        nav.on_journal(move |e| journal.lock().unwrap().push(e.url));
    }

    // 1. Lecture en texte nettoyé.
    nav.naviguer(&format!("{site}/")).unwrap();
    let lue = nav.lire(1).unwrap();
    assert!(lue.texte.contains("Article d'essai"), "{}", lue.texte);
    assert!(lue.texte.contains("texte nettoyé"));
    let lien = lue
        .elements
        .iter()
        .find(|e| e.label == "Deuxième page")
        .expect("lien numéroté")
        .id;
    let champ = lue
        .elements
        .iter()
        .find(|e| e.label == "Ton nom")
        .unwrap()
        .id;
    let bouton = lue
        .elements
        .iter()
        .find(|e| e.label == "Envoyer")
        .unwrap()
        .id;

    // 2. Lien qui ouvrirait un onglet : reste dans l'onglet d'Embryon.
    let url = nav.cliquer(lien).unwrap();
    assert!(url.ends_with("/page2"), "{url}");
    assert!(nav.lire(1).unwrap().texte.contains("Bienvenue"));
    nav.retour().unwrap();
    nav.lire(1).unwrap();

    // 3. Envoi de formulaire refusé, puis accepté.
    let n0 = demandes.lock().unwrap().len();
    let err = nav.ecrire(champ, "Jérémie", true).unwrap_err();
    assert!(err.to_string().contains("pas validé"), "{err}");
    assert_eq!(demandes.lock().unwrap()[n0].categorie, "formulaire");
    assert!(nav.url().unwrap().ends_with('/'));

    nav.ecrire(champ, "Jérémie", false).unwrap();
    reponses.lock().unwrap().push(true);
    let url = nav.cliquer(bouton).unwrap();
    assert!(url.ends_with("/envoi"), "{url}");
    let merci = nav.lire(1).unwrap().texte;
    assert!(merci.contains("nom=J"), "{merci}");

    // 4. La page envoie elle-même un formulaire : intercepté et refusé.
    let n1 = demandes.lock().unwrap().len();
    nav.naviguer(&format!("{site}/auto")).unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    assert!(
        demandes.lock().unwrap().len() > n1,
        "envoi automatique non intercepté"
    );
    let apres = nav.url().unwrap();
    assert!(apres.ends_with("/auto"), "{apres}");

    // 5. Site interdit.
    assert!(nav.naviguer("https://www.interdit.test/").is_err());

    // 6. Capture et diffusion en direct.
    let jpeg = nav.capture().unwrap();
    assert_eq!(&jpeg[..2], &[0xFF, 0xD8]);
    nav.diffuser(800, 600).unwrap();
    nav.naviguer(&format!("{site}/page2")).unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    nav.arreter_diffusion().unwrap();
    assert!(*images.lock().unwrap() > 0, "aucune image diffusée");

    // 7. Journal.
    assert!(journal
        .lock()
        .unwrap()
        .iter()
        .any(|u| u.ends_with("/page2")));

    nav.fermer();
    drop(nav);
    std::fs::remove_dir_all(profile).ok();
}
