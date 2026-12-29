//! Rangement de la mémoire avec de vrais modèles, à la demande :
//!
//! ```text
//! EMBRYON_ESSAI_MODELE=gemma.gguf EMBRYON_ESSAI_MEMOIRE=bge-m3-Q8_0.gguf \
//!     cargo test --release -p embryon-runtime --test souvenirs -- --ignored --nocapture
//! ```

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use embryon_llm::{Engine, LoadOptions, SessionOptions};
use embryon_memory::{KdfParams, Memory, MemoryKind, Vault};
use embryon_runtime::souvenirs;

#[test]
#[ignore = "demande de vrais modèles"]
fn un_fait_corrige_est_range_sans_rien_perdre() {
    let modele = |nom: &str| PathBuf::from(std::env::var(nom).expect(nom));
    let engine = Engine::new(false).unwrap();
    let options = LoadOptions {
        n_gpu_layers: 0,
        ..LoadOptions::default()
    };
    let coeur = engine
        .load(&modele("EMBRYON_ESSAI_MODELE"), &options)
        .unwrap();
    let sens = engine
        .load(&modele("EMBRYON_ESSAI_MEMOIRE"), &options)
        .unwrap();
    let mut embedder = sens.embedder().unwrap();
    let dossier = tempfile::tempdir().unwrap();
    let (coffre, _) = Vault::create(
        dossier.path(),
        "essai-embryon",
        KdfParams::insecure_for_tests(),
    )
    .unwrap();
    let mut memoire = Memory::open(&coffre).unwrap();
    memoire.set_embedding_dim(embedder.dim(), "essai").unwrap();
    for fait in [
        "La réunion du projet Tournesol est le 14 mars.",
        "Le budget du projet Tournesol est de 5821 euros.",
        "Le code du portail est 4408.",
        "Le code de la cave est 9152.",
        "La réunion du projet Tournesol est repoussée au 27 mars.",
        "Le budget du projet Tournesol est finalement de 7350 euros.",
    ] {
        let v = embedder.embed(fait).unwrap();
        memoire
            .add_memory(MemoryKind::Fait, fait, 3, None, Some(&v))
            .unwrap();
    }
    let mut session = coeur
        .chat(
            &SessionOptions {
                n_ctx: 4096,
                ..SessionOptions::default()
            },
            "",
            0.0,
        )
        .unwrap();
    let n = souvenirs::consolider(
        &mut session,
        &memoire,
        &mut embedder,
        Arc::new(AtomicBool::new(false)),
    )
    .unwrap();
    let reste: Vec<String> = memoire
        .list_memories(50)
        .unwrap()
        .into_iter()
        .map(|m| m.content)
        .collect();
    println!("{n} archivés\n{}", reste.join("\n"));
    println!("archives : {:?}", memoire.archives(50).unwrap());
    // Chaque valeur est encore connue, et l'actuelle vient toujours avant l'ancienne.
    let tout = reste.join("\n");
    for v in ["14 mars", "27 mars", "5821", "7350", "4408", "9152"] {
        assert!(tout.contains(v), "{v} perdu");
    }
    for (nouveau, ancien) in [("27 mars", "14 mars"), ("7350", "5821")] {
        let m = reste.iter().find(|m| m.contains(nouveau)).unwrap();
        assert!(m.find(ancien).is_none_or(|a| m.find(nouveau).unwrap() < a));
    }
    // Deux codes différents restent deux souvenirs.
    assert!(!reste
        .iter()
        .any(|m| m.contains("4408") && m.contains("9152")));
}
