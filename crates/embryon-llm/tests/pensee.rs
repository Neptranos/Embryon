//! Un modèle qui finit son tour sans fermer sa réflexion doit quand même répondre.
//! Modèle : scripts/dev/modele-minuscule.py (`pensif.gguf`).

use std::path::PathBuf;

use embryon_llm::{Engine, LoadOptions, SessionOptions};

#[test]
fn un_tour_fini_en_pleine_reflexion_donne_une_reponse() {
    let modele = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../embryon-runtime/tests/donnees/pensif.gguf");
    let engine = Engine::new(false).unwrap();
    let options = LoadOptions {
        n_gpu_layers: 0,
        ..Default::default()
    };
    let model = engine.load(&modele, &options).unwrap();
    let opts = SessionOptions {
        n_ctx: 8192,
        ..Default::default()
    };
    let mut s = model.chat(&opts, "Tu es Embryon.", 1.0).unwrap();
    s.preparer("Tu es Embryon.", &[], Vec::new(), 2048);
    s.plafonner_reflexion(2048);
    let mut pensees = 0;
    for _ in 0..10 {
        let (texte, stats) = s.ask("Pourquoi ?", 400, |_| {}).unwrap();
        pensees += stats.pensees;
        assert!(
            !texte.contains(char::is_uppercase),
            "réflexion montrée : {texte}"
        );
        assert!(stats.pensees == 0 || !texte.is_empty(), "réponse vide");
    }
    assert!(pensees > 0, "il doit réfléchir");
    // Se taire est permis quand il parle de lui-même : la réflexion ne force rien.
    s.attendre_reponse(true, false);
    let vides = (0..10)
        .filter(|_| s.ask("Pourquoi ?", 400, |_| {}).unwrap().0.is_empty())
        .count();
    assert_eq!(vides, 10);
}
