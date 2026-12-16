//! Documents réels produits par LibreOffice, openpyxl et python-pptx.

use embryon_medias::texte_document;

fn lire(nom: &str) -> String {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/donnees")
        .join(nom);
    let ext = nom.rsplit('.').next().unwrap();
    let t = texte_document(ext, &std::fs::read(p).unwrap()).unwrap();
    println!("--- {nom} ---\n{t}");
    t
}

#[test]
fn word_odt_epub() {
    for f in ["doc.docx", "doc.odt", "doc.epub"] {
        let t = lire(f);
        assert!(t.contains("Rapport de Jérémie"), "{f}");
        assert!(t.contains("l'été dernier"), "{f}");
        assert!(t.contains("Pomme"), "{f}");
    }
}

#[test]
fn classeurs() {
    for f in ["classeur.xlsx", "classeur.ods"] {
        let t = lire(f);
        assert!(t.contains("Feuille « Budget »"), "{f}");
        assert!(t.contains("Café\t12.5\t2026-12-16"), "{f}");
    }
}

#[test]
fn presentations() {
    for f in ["diapos.pptx", "diapos.odp"] {
        let t = lire(f);
        assert!(
            t.contains("Diapo Embryon") && t.contains("Perception et actions"),
            "{f}"
        );
        assert!(t.find("Diapo Embryon") < t.find("Deuxième"), "{f}");
    }
    assert!(lire("diapos.pptx").contains("Note orateur"));
}
