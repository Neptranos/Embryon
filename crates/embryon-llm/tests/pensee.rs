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
    // La fin arrive parfois dès le premier jeton de la réponse : plusieurs essais.
    let mut reponses = 0;
    for _ in 0..10 {
        let (texte, stats) = s.ask("Pourquoi ?", 400, |_| {}).unwrap();
        assert!(stats.pensees > 0, "il réfléchit");
        assert!(
            !texte.contains(char::is_uppercase),
            "réflexion montrée : {texte}"
        );
        reponses += usize::from(!texte.is_empty());
    }
    assert!(reponses >= 5, "{reponses} réponses sur 10");
}
