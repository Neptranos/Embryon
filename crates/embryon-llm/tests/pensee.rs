//! Un modèle qui finit son tour sans fermer sa réflexion doit quand même répondre.
//! Modèles : scripts/dev/modele-minuscule.py (`pensif.gguf`, `distrait.gguf`).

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

/// Il écrit, ferme une réflexion jamais ouverte (son texte est donc effacé), puis s'arrête.
#[test]
fn un_texte_efface_ne_laisse_pas_une_reponse_vide() {
    let modele = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../embryon-runtime/tests/donnees/distrait.gguf");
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
    let mut effacees = 0;
    for _ in 0..10 {
        let (texte, stats) = s.ask("Pourquoi ?", 400, |_| {}).unwrap();
        effacees += usize::from(stats.efface > 0);
        assert!(!texte.is_empty(), "réponse vide : {stats:?}");
    }
    assert!(effacees > 0, "il doit effacer un texte");
}

/// Il rouvre sa réflexion chaque fois qu'on la ferme : il finit quand même par répondre, bien
/// avant la limite de longueur.
#[test]
fn une_reflexion_rouverte_sans_cesse_finit_par_une_reponse() {
    let modele = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../embryon-runtime/tests/donnees/ruminant.gguf");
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
    s.preparer("Tu es Embryon.", &[], Vec::new(), 128);
    for _ in 0..3 {
        let (texte, stats) = s.ask("Pourquoi ?", 2000, |_| {}).unwrap();
        assert!(!texte.is_empty() && !stats.tronquee, "{stats:?}");
        assert!(stats.gen_tokens < 1000, "{stats:?}");
    }
}
