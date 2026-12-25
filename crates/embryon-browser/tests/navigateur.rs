//! Essai de bout en bout du navigateur, sur un petit site local.
//!
//! Le moteur est le même que l'onglet WebView2 de la fenêtre (Chromium, protocole
//! DevTools). Lancé seulement si `EMBRYON_NAVIGATEUR` désigne un navigateur Chromium
//! (Chrome ou Edge en CI) :
//! `EMBRYON_NAVIGATEUR=/chemin/brave cargo test -p embryon-browser --test navigateur`

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use embryon_browser::{Navigateur, Shields};
use embryon_core::{Approbations, BrowserConfig, Demande};

fn page(body: &str) -> String {
    format!("<!doctype html><html><head><meta charset=utf-8><title>Essai</title></head><body>{body}</body></html>")
}

/// Petit site ; `{interdit}` dans une page est remplacé par une adresse locale interdite,
/// `{autre}` par le même site vu sous un autre nom (cadre d'un autre site).
fn serve(interdit: String, recues: Arc<Mutex<Vec<String>>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = format!("http://{}", listener.local_addr().unwrap());
    let autre = addr.replace("127.0.0.1", "localhost");
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (interdit, autre, recues) = (interdit.clone(), autre.clone(), recues.clone());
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
                recues.lock().unwrap().push(format!(
                    "{} {path} {}",
                    first.split_whitespace().next().unwrap_or_default(),
                    String::from_utf8_lossy(&body)
                ));
                if path == "/redirige" {
                    let _ = write!(
                        &stream,
                        "HTTP/1.1 302 Found\r\nLocation: {interdit}/box\r\n\
                         Content-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                    return;
                }
                let para = "Embryon est une intelligence artificielle locale qui lit les pages \
                            web en texte nettoyé, sans publicités ni menus. "
                    .repeat(6);
                let html = match path.as_str() {
                    "/" => page(&format!(
                        "<nav><a href='/'>Accueil</a></nav>\
                         <div class='pub'>PUBLICITE</div><img id='banniere' src='/banniere-pub/1.png'>\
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
                    "/fond" => page(&format!(
                        "<p>Envois en arrière-plan</p>\
                         <input id=c placeholder='Ton avis'>\
                         <button type=button onclick=\"fetch('/clic',{{method:'POST',body:'c'}})\
                           .then(()=>r.textContent='clic reçu',()=>r.textContent='clic refusé');\
                           navigator.sendBeacon('/balise','b')\">Aimer</button><p id=r></p>\
                         <script>fetch('/charge',{{method:'POST',body:'x'}});\
                           c.oninput=()=>fetch('/frappe',{{method:'POST',body:c.value}});\
                           fetch('{interdit}/api',{{mode:'no-cors'}})</script>\
                         <iframe src='{autre}/cadre'></iframe>"
                    )),
                    "/cadre" => page(
                        "<script>onmessage=()=>fetch('/cadre-envoi',{method:'POST',body:'k'})\
                         </script><p>Cadre</p>",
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
    // Un « service du PC » auquel Embryon n'a pas droit, et le site d'essai (permis).
    let box_vue: Arc<Mutex<Vec<String>>> = Arc::default();
    let recues: Arc<Mutex<Vec<String>>> = Arc::default();
    let interdit = serve(String::new(), box_vue.clone());
    let site = serve(interdit.clone(), recues.clone());
    let hote = site.trim_start_matches("http://").to_owned();
    let profile = std::env::temp_dir().join(format!("embryon-nav-essai-{}", std::process::id()));
    let cfg = BrowserConfig {
        profile_dir: profile.clone(),
        sites_bloques: vec!["interdit.test".into()],
        adresses_locales: vec![hote.clone(), hote.replace("127.0.0.1", "localhost")],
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

    // Shields : une règle réseau et une règle cosmétique, comme dans les listes de Brave.
    let shields = Arc::new(Shields::from_lists(&["/banniere-pub/*\n##.pub\n"]));
    let nav = Navigateur::lancer(
        std::path::Path::new(&exe),
        true,
        &cfg,
        approbations,
        Some(shields.clone()),
    )
    .unwrap();
    let journal = Arc::new(Mutex::new(Vec::new()));
    {
        let journal = journal.clone();
        nav.on_journal(move |e| journal.lock().unwrap().push(e.url));
    }

    // 1. Lecture en texte nettoyé.
    nav.naviguer(&format!("{site}/")).unwrap();
    let lue = nav.lire(1).unwrap();
    assert!(lue.texte.contains("Article d'essai"), "{}", lue.texte);
    assert!(lue.texte.contains("texte nettoyé"));
    // 1 bis. Shields : la bannière n'a pas été chargée, l'emplacement est masqué.
    assert!(shields.bloques() >= 1, "bannière non bloquée");
    std::thread::sleep(Duration::from_millis(500));
    let cache = nav
        .essai_eval("getComputedStyle(document.querySelector('.pub')).display")
        .unwrap();
    assert_eq!(cache, "none", "emplacement de pub visible");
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

    // 5 bis. Réseau local fermé à Embryon : directement, par redirection, par la page.
    let e = nav.naviguer(&format!("{interdit}/box")).unwrap_err();
    assert!(e.to_string().contains("réseau de la maison"), "{e}");
    assert!(nav.naviguer("http://192.168.1.1/").is_err());
    let _ = nav.naviguer(&format!("{site}/redirige"));

    // 5 ter. Envois en arrière-plan.
    let recu = |quoi: &str| recues.lock().unwrap().iter().any(|r| r.starts_with(quoi));
    let demandes_de = |chemin: &str| {
        demandes
            .lock()
            .unwrap()
            .iter()
            .filter(|d| d.detail.contains(chemin))
            .count()
    };
    nav.naviguer(&format!("{site}/fond")).unwrap();
    std::thread::sleep(Duration::from_millis(800));
    // Au chargement, la page n'a rien reçu d'Embryon : son envoi passe sans question.
    assert!(recu("POST /charge"), "envoi au chargement retenu");
    assert_eq!(demandes_de("/charge"), 0);
    let lue = nav.lire(1).unwrap();
    let id = |l: &str| lue.elements.iter().find(|e| e.label == l).unwrap().id;
    // Après un clic d'Embryon : question, refus, et la balise de suivi ne part pas.
    nav.cliquer(id("Aimer")).unwrap();
    assert_eq!(demandes_de("/clic"), 1);
    assert_eq!(nav.essai_eval("r.textContent").unwrap(), "clic refusé");
    assert!(!recu("POST /clic") && !recu("POST /balise"));
    // Même destination, même page : la réponse est retenue.
    nav.cliquer(id("Aimer")).unwrap();
    assert_eq!(demandes_de("/clic"), 1);
    // Texte écrit par Embryon : l'envoi à la frappe montre son contenu, puis part.
    reponses.lock().unwrap().push(true);
    nav.ecrire(id("Ton avis"), "motprive", false).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let vues = demandes.lock().unwrap().clone();
    assert!(
        vues.iter()
            .any(|d| d.detail.contains("/frappe") && d.detail.contains("motprive")),
        "{vues:#?}\n{:#?}",
        recues.lock().unwrap()
    );
    assert!(recu("POST /frappe motprive"));
    // Un cadre d'un autre site est surveillé aussi.
    assert!(recu("GET /cadre"), "cadre jamais chargé");
    nav.essai_eval("frames[0].postMessage('x','*')").unwrap();
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(
        demandes_de("/cadre-envoi"),
        1,
        "envoi d'un cadre non contrôlé"
    );
    assert!(!recu("POST /cadre-envoi"));
    assert!(
        box_vue.lock().unwrap().is_empty(),
        "le service local a été joint : {:?}",
        box_vue.lock().unwrap()
    );

    // 6. Capture.
    let jpeg = nav.capture().unwrap();
    assert_eq!(&jpeg[..2], &[0xFF, 0xD8]);
    nav.naviguer(&format!("{site}/page2")).unwrap();
    assert!(nav.embryon_a_la_main());

    // 6 bis. Jérémie clique dans la page : il a la main ; la page ne peut pas le simuler.
    nav.essai_eval("typeof Object.keys(window).find(k => k.startsWith('__e'))")
        .unwrap();
    let fuite = nav
        .essai_eval("Object.keys(window).filter(k => k.startsWith('__e')).length")
        .unwrap();
    assert_eq!(fuite, 0, "la liaison est restée visible par la page");
    nav.essai_clic_humain(20.0, 20.0).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(!nav.embryon_a_la_main(), "clic de Jérémie non détecté");

    // 6 ter. Jérémie, lui, peut ouvrir sa box ; Embryon ne peut pas s'y servir des boutons.
    nav.naviguer_par_jeremie(&format!("{interdit}/page2"))
        .unwrap();
    std::thread::sleep(Duration::from_millis(1000));
    assert!(box_vue.lock().unwrap().iter().any(|r| r.contains("/page2")));
    assert!(nav.cliquer(1).is_err());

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
