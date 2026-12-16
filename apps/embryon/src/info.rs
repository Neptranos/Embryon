//! `embryon info` : vérifie que tout est en place.

use std::path::Path;

use anyhow::Result;
use embryon_core::Config;
use embryon_llm::Engine;

use crate::gib;

pub fn run(cfg: &Config, config_path: Option<&Path>, verbose: bool) -> Result<()> {
    println!("Embryon {}", env!("CARGO_PKG_VERSION"));
    match config_path {
        Some(p) => println!("Configuration : {}", p.display()),
        None => println!("Configuration : valeurs par défaut (aucun embryon.toml)"),
    }
    println!("Données       : {}", cfg.home.display());
    println!("Modèles       : {}", cfg.models_dir.display());
    println!();

    let engine = Engine::new(verbose)?;
    println!("Cartes de calcul vues par llama.cpp :");
    let devices = engine.devices();
    for d in &devices {
        println!(
            "  - {} [{}] {} — {} libres / {}",
            d.name,
            d.backend,
            d.description,
            gib(d.memory_free as u64),
            gib(d.memory_total as u64)
        );
    }
    let has_gpu = devices.iter().any(|d| d.is_gpu);
    if !has_gpu {
        println!("  ⚠ Aucune carte graphique : Embryon a été compilé sans Vulkan, ou le pilote AMD ne l'expose pas.");
    }
    println!();

    println!("Modèles :");
    let mut ok = has_gpu;
    for (label, file) in [
        ("cœur    ", &cfg.core.file),
        ("réflexe ", &cfg.reflex.file),
        ("LoRA    ", &cfg.training.base_model),
    ] {
        let path = cfg.model_path(file);
        match std::fs::metadata(&path) {
            Ok(m) => println!("  ✔ {label} {} ({})", file.display(), gib(m.len())),
            Err(_) => {
                ok = false;
                println!(
                    "  ✘ {label} {} — absent de {}",
                    file.display(),
                    cfg.models_dir.display()
                )
            }
        }
    }
    println!();

    let exe = cfg.finetune_exe();
    if exe.is_file() {
        println!("Entraînement LoRA : ✔ {}", exe.display());
    } else {
        ok = false;
        println!("Entraînement LoRA : ✘ {} introuvable", exe.display());
    }
    println!();
    if ok {
        println!("Tout est prêt.");
    } else {
        println!("Il manque quelque chose : relance scripts\\windows\\installer.ps1 (voir docs/INSTALLATION-WINDOWS.md).");
    }
    Ok(())
}
