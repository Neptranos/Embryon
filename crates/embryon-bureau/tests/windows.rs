//! Essai sur un vrai Windows : une petite application, cachée derrière une autre fenêtre, est
//! trouvée, lue, actionnée et fermée. `EMBRYON_TEST_BUREAU=1` (la souris bouge pour de vrai).
#![cfg(windows)]

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use embryon_bureau::win::Windows;
use embryon_bureau::{fenetres, Bureau, Demande, Garde};

const SOURCE: &str = r#"
using System; using System.Drawing; using System.Windows.Forms;
static class Essai {
  [STAThread] static void Main() {
    // Deux programmes, comme Embryon devant Claude : « rideau » passe devant l'autre.
    if (System.Diagnostics.Process.GetCurrentProcess().ProcessName == "rideau") {
      var g = new Form { Text = "Rideau", StartPosition = FormStartPosition.Manual, Location = new Point(40, 40), Size = new Size(600, 560) };
      g.Shown += (s, e) => { g.TopMost = true; g.TopMost = false; };
      Application.Run(g); return;
    }
    var f = new Form { Text = "Atelier du bureau", StartPosition = FormStartPosition.Manual, Location = new Point(80, 80), Size = new Size(420, 420) };
    int n = 0;
    var compte = new Label { Text = "Compte 0", Location = new Point(10, 10), AutoSize = true };
    var plus = new Button { Text = "Ajouter", Location = new Point(10, 40), Size = new Size(120, 30) };
    plus.Click += (s, e) => { n++; compte.Text = "Compte " + n; };
    var suppr = new Button { Text = "Supprimer tout", Location = new Point(150, 40), Size = new Size(120, 30) };
    suppr.Click += (s, e) => { compte.Text = "Tout supprime"; };
    var nom = new TextBox { AccessibleName = "Prenom", Location = new Point(10, 90), Width = 200 };
    var code = new TextBox { AccessibleName = "Code secret", Location = new Point(10, 130), Width = 200, UseSystemPasswordChar = true, Text = "azerty42" };
    var dessin = new Panel { Location = new Point(10, 180), Size = new Size(200, 100), BackColor = Color.Orange };
    dessin.MouseClick += (s, e) => { compte.Text = "Dessin touche"; };
    f.Controls.AddRange(new Control[] { compte, plus, suppr, nom, code, dessin });
    Application.Run(f);
  }
}"#;

fn demande(action: &str, element: &str, texte: &str) -> Demande {
    Demande {
        application: "atelier du bureau".into(),
        action: action.into(),
        element: element.into(),
        texte: texte.into(),
        point: None,
    }
}

fn construire(dossier: &Path) -> std::path::PathBuf {
    std::fs::create_dir_all(dossier).unwrap();
    let (cs, exe) = (dossier.join("atelier.cs"), dossier.join("atelier.exe"));
    std::fs::write(&cs, SOURCE).unwrap();
    let r = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-Command"])
        .arg(format!(
            "Add-Type -Path '{}' -OutputAssembly '{}' -OutputType WindowsApplication -ReferencedAssemblies System.Windows.Forms,System.Drawing",
            cs.display(),
            exe.display()
        ))
        .status()
        .unwrap();
    assert!(r.success());
    exe
}

#[test]
fn une_application_cachee() {
    if std::env::var_os("EMBRYON_TEST_BUREAU").is_none() {
        return;
    }
    let dossier = std::env::temp_dir().join(format!("atelier-{}", std::process::id()));
    let exe = construire(&dossier);
    let rideau = dossier.join("rideau.exe");
    std::fs::copy(&exe, &rideau).unwrap();
    let mut v = Vec::new();
    for (programme, titre) in [(&exe, "Atelier du bureau"), (&rideau, "Rideau")] {
        // Par l'explorateur, comme le menu Démarrer : pas un enfant de ce test.
        std::process::Command::new("explorer.exe")
            .arg(programme)
            .status()
            .unwrap();
        let t0 = Instant::now();
        while !v.iter().any(|f: &fenetres::Fenetre| f.titre == titre) {
            assert!(
                t0.elapsed() < Duration::from_secs(40),
                "{titre} absent : {v:?}"
            );
            std::thread::sleep(Duration::from_millis(300));
            v = fenetres::lister().unwrap();
        }
    }
    std::thread::sleep(Duration::from_millis(500));
    let v = fenetres::lister().unwrap();
    for f in &v {
        println!("{f:?}");
    }
    let f = v
        .into_iter()
        .find(|f| f.titre == "Atelier du bureau")
        .unwrap();
    assert!(!f.a_moi, "{f:?}");
    assert_eq!(f.programme, "atelier");
    assert_eq!(f.visible, 0, "elle doit être cachée : {f:?}");

    let mut b = Bureau::new(Windows::new().unwrap(), Garde::default(), Arc::new(|| true));
    let questions = AtomicUsize::new(0);
    let non = |t: &str, d: &str| {
        println!("question : {t} / {d}");
        questions.fetch_add(1, Ordering::SeqCst);
        false
    };
    let texte = |b: &mut Bureau<Windows>| {
        let t = Instant::now();
        let r = b.lire("atelier du bureau", "").unwrap();
        println!("lecture en {:?}\n{}", t.elapsed(), r.reponse);
        r.reponse["contenu"].as_str().unwrap().to_owned()
    };
    println!("{}", b.applications().unwrap().reponse);

    let t = texte(&mut b);
    assert!(
        t.contains("Compte 0") && t.contains("Ajouter") && !t.contains("azerty42"),
        "{t}"
    );

    // Cliquer et écrire sans la mettre devant.
    let t = Instant::now();
    let r = b.agir(&demande("cliquer", "ajouter", ""), &non).unwrap();
    println!("clic en {:?} : {}", t.elapsed(), r.reponse);
    assert!(r.reponse.to_string().contains("Compte 1"), "{}", r.reponse);
    b.agir(&demande("ecrire", "prenom", "Zoé 🌞"), &non)
        .unwrap();
    assert!(texte(&mut b).contains("Zoé 🌞"));
    let v = fenetres::lister().unwrap();
    assert_eq!(
        v.iter().find(|x| x.hwnd == f.hwnd).unwrap().visible,
        0,
        "restée cachée"
    );
    assert_eq!(
        questions.load(Ordering::SeqCst),
        0,
        "rien de sensible jusqu'ici"
    );

    // Sensible : une question, et rien sans accord. Mot de passe : jamais.
    assert!(b
        .agir(&demande("cliquer", "supprimer tout", ""), &non)
        .is_err());
    assert_eq!(questions.load(Ordering::SeqCst), 1);
    assert!(!texte(&mut b).contains("Tout supprime"));
    assert!(b
        .agir(&demande("ecrire", "code secret", "x"), &|_, _| true)
        .is_err());

    // La vraie souris, en dernier recours : un dessin sans nom.
    b.agir(&demande("afficher", "", ""), &non).unwrap();
    let z = fenetres::lister()
        .unwrap()
        .into_iter()
        .find(|x| x.hwnd == f.hwnd)
        .unwrap()
        .zone;
    let point = Demande {
        point: Some((z[0] + 110, z[1] + 260)),
        ..demande("cliquer", "", "")
    };
    assert!(b.agir(&point, &non).is_err(), "à l'aveugle : question");
    let r = b.agir(&point, &|_, _| true).unwrap();
    println!("souris : {}", r.reponse);
    assert!(texte(&mut b).contains("Dessin touche"));

    // Le clavier : Tab ne demande rien.
    println!(
        "{}",
        b.agir(&demande("touche", "", "tab"), &non).unwrap().reponse
    );

    b.agir(&demande("reduire", "", ""), &non).unwrap();
    // Réduite, elle se lit et s'actionne encore.
    let r = b.agir(&demande("cliquer", "ajouter", ""), &non).unwrap();
    assert!(r.reponse.to_string().contains("Compte 2"), "{}", r.reponse);
    let r = b.agir(&demande("cliquer", "la croix", ""), &non).unwrap();
    println!("{}", r.reponse);
    assert!(!fenetres::lister().unwrap().iter().any(|x| x.hwnd == f.hwnd));
    let rideau = Demande {
        application: "rideau".into(),
        ..demande("fermer", "", "")
    };
    b.agir(&rideau, &non).unwrap();
    let _ = std::fs::remove_dir_all(&dossier);
}

#[test]
fn menu_demarrer_et_lecteurs() {
    if std::env::var_os("EMBRYON_TEST_BUREAU").is_none() {
        return;
    }
    use embryon_bureau::mains::Mains;
    let mut w = Windows::new().unwrap();
    let v = w.installees().unwrap();
    println!(
        "{} applications, par exemple {:?}",
        v.len(),
        v.iter().take(5).collect::<Vec<_>>()
    );
    assert!(v.len() > 5);
    println!("lecteurs : {:?}", w.lecteurs());
}

const PAGE: &str = r#"<!doctype html><html lang="fr"><title>Platine</title><body>
<p id="etat">Silence</p><audio id="a" loop></audio>
<button id="b" aria-label="Lecture">&#9654;</button>
<script>
// 20 s de son très faible : Windows ne montre un lecteur que pour un vrai morceau.
const n = 8000 * 20, d = new DataView(new ArrayBuffer(44 + n));
const t = (o, s) => [...s].forEach((c, i) => d.setUint8(o + i, c.charCodeAt(0)));
t(0, "RIFF"); d.setUint32(4, 36 + n, true); t(8, "WAVEfmt "); d.setUint32(16, 16, true);
d.setUint16(20, 1, true); d.setUint16(22, 1, true); d.setUint32(24, 8000, true);
d.setUint32(28, 8000, true); d.setUint16(32, 1, true); d.setUint16(34, 8, true);
t(36, "data"); d.setUint32(40, n, true);
for (let i = 0; i < n; i++) d.setUint8(44 + i, 128 + 4 * Math.sin(i / 3));
const a = document.getElementById("a"), b = document.getElementById("b"), e = document.getElementById("etat");
a.src = URL.createObjectURL(new Blob([d.buffer], { type: "audio/wav" }));
navigator.mediaSession.metadata = new MediaMetadata({ title: "Morceau d'essai", artist: "Personne" });
b.onclick = () => a.paused ? a.play().catch((x) => { e.textContent = "" + x; }) : a.pause();
a.onplay = () => { e.textContent = "Musique en cours"; b.setAttribute("aria-label", "Pause"); };
a.onpause = () => { e.textContent = "Musique en pause"; b.setAttribute("aria-label", "Lecture"); };
</script>"#;

/// Une application faite avec Chromium, comme Tidal ou Claude : son bouton, puis les commandes
/// multimédias de Windows, fenêtre réduite.
#[test]
fn la_musique_d_une_application_chromium() {
    if std::env::var_os("EMBRYON_TEST_BUREAU").is_none() {
        return;
    }
    let dossier = std::env::temp_dir().join(format!("platine-{}", std::process::id()));
    std::fs::create_dir_all(&dossier).unwrap();
    let page = dossier.join("platine.html");
    std::fs::write(&page, PAGE).unwrap();
    let edge = ["ProgramFiles(x86)", "ProgramFiles"]
        .iter()
        .filter_map(std::env::var_os)
        .map(|d| Path::new(&d).join("Microsoft/Edge/Application/msedge.exe"))
        .find(|p| p.is_file())
        .expect("Edge");
    // Par « start » : cet intermédiaire se termine, Edge n'est plus l'enfant de ce test.
    std::process::Command::new("cmd.exe")
        .args(["/c", "start", ""])
        .arg(edge)
        .arg(format!("--app=file:///{}", page.display()).replace('\\', "/"))
        .arg(format!(
            "--user-data-dir={}",
            dossier.join("profil").display()
        ))
        .args([
            "--no-first-run",
            "--autoplay-policy=no-user-gesture-required",
        ])
        .status()
        .unwrap();
    let mut b = Bureau::new(Windows::new().unwrap(), Garde::default(), Arc::new(|| true));
    let jamais = |t: &str, d: &str| panic!("aucune question attendue : {t} / {d}");
    let d = |application: &str, action: &str| Demande {
        application: application.into(),
        action: action.into(),
        ..Default::default()
    };
    let t0 = Instant::now();
    while !fenetres::lister()
        .unwrap()
        .iter()
        .any(|f| f.titre.contains("Platine"))
    {
        assert!(
            t0.elapsed() < Duration::from_secs(40),
            "Edge ne s'ouvre pas"
        );
        std::thread::sleep(Duration::from_millis(300));
    }
    b.agir(&d("platine", "reduire"), &jamais).unwrap();
    let t = Instant::now();
    let r = b.lire("platine", "").unwrap();
    println!("lecture en {:?} : {}", t.elapsed(), r.reponse);
    let t = Instant::now();
    let r = b.agir(&d("platine", "lecture"), &jamais).unwrap();
    println!("lecture de la musique en {:?} : {}", t.elapsed(), r.reponse);
    // Le clic seul ne suffit pas : Windows doit confirmer, sinon le modèle recommence.
    assert_eq!(r.reponse["statut"], "la musique joue");
    std::thread::sleep(Duration::from_secs(2));
    println!("{}", b.applications().unwrap().reponse);
    for (action, attendu) in [
        ("pause", "Musique en pause"),
        ("lecture", "Musique en cours"),
    ] {
        let t = Instant::now();
        // Sans nom : le lecteur que Windows connaît.
        let r = b.agir(&d("", action), &jamais).unwrap();
        println!("{action} en {:?} : {}", t.elapsed(), r.reponse);
        let lu = b.lire("platine", "").unwrap().reponse.to_string();
        assert!(lu.contains(attendu), "{lu}");
    }
    let etat = |titre: &str| {
        let v = fenetres::lister().unwrap();
        v.into_iter().find(|f| f.titre.contains(titre)).unwrap()
    };
    std::thread::sleep(Duration::from_millis(300));
    assert!(etat("Platine").reduite, "remise comme elle était");

    // Entièrement cachée derrière une autre, comme Claude derrière Embryon.
    b.agir(&d("platine", "afficher"), &jamais).unwrap();
    let exe = construire(&dossier.join("atelier"));
    let rideau = exe.with_file_name("rideau.exe");
    std::fs::copy(&exe, &rideau).unwrap();
    std::process::Command::new("explorer.exe")
        .arg(&rideau)
        .status()
        .unwrap();
    while b.agir(&d("rideau", "agrandir"), &jamais).is_err() {
        assert!(t0.elapsed() < Duration::from_secs(90), "pas de rideau");
        std::thread::sleep(Duration::from_millis(300));
    }
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(etat("Platine").visible, 0);
    for (action, attendu) in [
        ("pause", "Musique en pause"),
        ("lecture", "Musique en cours"),
    ] {
        b.agir(&d("", action), &jamais).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let lu = b.lire("platine", "").unwrap().reponse.to_string();
        println!("cachée, après {action} : {}", lu.contains(attendu));
        assert!(lu.contains(attendu), "{lu}");
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(etat("Platine").visible, 0, "remise à sa place");
        assert!(etat("Rideau").active, "le clavier n'a pas bougé");
    }
    let t = Instant::now();
    let bouton = Demande {
        element: "Pause".into(),
        ..d("platine", "cliquer")
    };
    let r = b.agir(&bouton, &jamais).unwrap();
    println!("clic, cachée, en {:?} : {}", t.elapsed(), r.reponse);
    assert!(r.reponse.to_string().contains("Musique en pause"));
    b.agir(&d("rideau", "fermer"), &jamais).unwrap();
    let r = b.agir(&d("platine", "fermer"), &jamais).unwrap();
    println!("{}", r.reponse);
}
