//! Essais sur du vrai matériel (CI Windows, PC de Jérémie).
//! La capture d'écran n'est essayée que si `EMBRYON_TEST_ECRAN=1`.

#[test]
fn capture_ecran() {
    if std::env::var("EMBRYON_TEST_ECRAN").as_deref() != Ok("1") {
        eprintln!("EMBRYON_TEST_ECRAN absent : capture d'écran sautée");
        return;
    }
    let jpeg = embryon_perception::ecran::capturer(None, 1280, 80).expect("capture d'écran");
    let img = embryon_perception::image_util::decode(&jpeg).unwrap();
    eprintln!(
        "capture : {}×{} ({} octets)",
        img.width(),
        img.height(),
        jpeg.len()
    );
    assert!(img.width() > 100 && img.height() > 100);
    assert!(img.width().max(img.height()) <= 1280);
}

#[test]
fn inventaire() {
    let cams = embryon_perception::camera::lister();
    eprintln!("caméras : {cams:?}");
    let acc = embryon_perception::lister_accessoires();
    for a in &acc {
        eprintln!("{} : {} ({})", a.famille, a.nom, a.detail);
    }
}
