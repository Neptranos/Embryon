//! Freiner une carte chaude ne change pas les réponses : le calcul s'arrête entre deux couches,
//! puis reprend. Thermomètre simulé, modèle de scripts/dev/modele-minuscule.py.

use std::path::PathBuf;
use std::sync::mpsc::channel;

use embryon_llm::chaleur::{self, Etat};
use embryon_llm::{Engine, LoadOptions, SessionOptions};

#[test]
fn une_carte_chaude_donne_la_meme_reponse() {
    let modele = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../embryon-runtime/tests/donnees/glissant.gguf");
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
    let message = "je raconte une longue histoire de bateau et de vent, ".repeat(110);
    let repondre = || {
        let mut s = model.chat(&opts, "Tu es Embryon.", 0.0).unwrap();
        let debut = std::time::Instant::now();
        let r = [message.as_str(), "et la suite ?"].map(|m| s.ask(m, 40, |_| {}).unwrap().0);
        (r, debut.elapsed())
    };
    let (attendu, sans) = repondre();

    let (tx, rx) = channel();
    chaleur::surveiller_avec(
        || Some(Box::new(|| Some(94))),
        90,
        move |e| tx.send(e).unwrap(),
    );
    assert!(chaleur::lisible());
    let (obtenu, avec) = repondre();
    println!("sans frein {sans:?}, avec {avec:?}");
    assert_eq!(obtenu, attendu, "mêmes calculs, mêmes mots");
    assert!(
        avec > 2 * sans,
        "elle souffle vraiment : {sans:?} puis {avec:?}"
    );
    assert_eq!(rx.try_recv(), Ok(Etat::Ralentie), "et le dit");
}
