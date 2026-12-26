//! Impression d'une page en PDF. Lancé seulement si `EMBRYON_NAVIGATEUR` désigne un
//! navigateur Chromium, comme l'essai du navigateur.

use embryon_browser::externe::{launch, LaunchOptions};

#[test]
fn page_en_pdf() {
    let Some(exe) = std::env::var_os("EMBRYON_NAVIGATEUR") else {
        eprintln!("EMBRYON_NAVIGATEUR absent : essai sauté");
        return;
    };
    let profil = std::env::temp_dir().join(format!("embryon-pdf-{}", std::process::id()));
    let (mut enfant, ws) = launch(&LaunchOptions {
        exe: exe.into(),
        profile_dir: profil.clone(),
        headless: true,
        visible: false,
        width: 900,
        height: 1200,
    })
    .unwrap();
    let html = "<!doctype html><meta charset=utf-8><title>Essai</title><h1>Été</h1>\
        <p style='break-after:page'>Première page</p><p>Seconde page</p>\
        <img src='https://example.com/x.png'>";
    let r = embryon_browser::imprimer(&ws, html);
    let _ = enfant.kill();
    let _ = enfant.wait();
    let _ = std::fs::remove_dir_all(&profil);
    let pdf = r.unwrap();
    assert!(pdf.len() > 1000);
    if let Some(f) = std::env::var_os("EMBRYON_PDF_ESSAI") {
        std::fs::write(f, &pdf).unwrap();
    }
}
