//! Essais sur du vrai matériel (CI Windows, PC de Jérémie).
//! La capture d'écran n'est essayée que si `EMBRYON_TEST_ECRAN=1`.

#[test]
fn capture_ecran() {
    if std::env::var("EMBRYON_TEST_ECRAN").as_deref() != Ok("1") {
        eprintln!("EMBRYON_TEST_ECRAN absent : capture d'écran sautée");
        return;
    }
    use embryon_perception::ecran::{regarder, Choix};
    let vue = regarder(Choix::Principal, &|_, _| false).expect("capture d'écran");
    assert_eq!(vue.masquees, 0);
    assert!(vue.numero >= 1 && vue.numero <= vue.ecrans);
    assert!(regarder(Choix::Numero(vue.ecrans + 1), &|_, _| false).is_err());
    let jpeg = vue.image.jpeg(1280, 80).unwrap();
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
