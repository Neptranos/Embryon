//! `embryon bench` : mesure de vitesse des modèles sur la carte.

use std::path::PathBuf;

use anyhow::Result;
use embryon_core::{Config, ModelSpec};
use embryon_llm::{BenchResult, Engine, LoadOptions, SessionOptions};

use crate::{gib, stamp};

#[derive(clap::Args)]
pub struct Args {
    /// Quels modèles mesurer : core, reflex ou all.
    #[arg(long, default_value = "all")]
    which: String,
    /// Mesurer ce fichier GGUF précis à la place.
    #[arg(long)]
    model: Option<PathBuf>,
    /// Longueur du prompt lu (tokens).
    #[arg(long, default_value_t = 512)]
    prompt: usize,
    /// Nombre de tokens générés.
    #[arg(long, default_value_t = 128)]
    gen: usize,
    /// Taille du contexte réservé pendant la mesure (montre si elle tient en VRAM).
    #[arg(long)]
    ctx: Option<u32>,
}

pub fn run(cfg: &Config, args: Args, verbose: bool) -> Result<()> {
    let mut targets: Vec<(String, ModelSpec)> = Vec::new();
    if let Some(m) = &args.model {
        targets.push((
            "personnalisé".into(),
            ModelSpec {
                file: m.clone(),
                ..cfg.reflex.clone()
            },
        ));
    } else {
        if matches!(args.which.as_str(), "all" | "reflex") {
            targets.push(("réflexe".into(), cfg.reflex.clone()));
        }
        if matches!(args.which.as_str(), "all" | "core") {
            targets.push(("cœur".into(), cfg.core.clone()));
        }
    }
    if targets.is_empty() {
        anyhow::bail!("--which doit valoir core, reflex ou all");
    }

    let engine = Engine::new(verbose)?;
    let mut results: Vec<BenchResult> = Vec::new();
    for (label, spec) in targets {
        let path = cfg.model_path(&spec.file);
        eprintln!("\n=== {label} : {} ===", path.display());
        let before = engine.gpu_free_memory();
        let model = match engine.load(
            &path,
            &LoadOptions {
                n_gpu_layers: spec.n_gpu_layers,
                moe_on_cpu: spec.moe_on_cpu,
            },
        ) {
            Ok(m) => m,
            Err(e) => {
                eprintln!("  ⚠ {e:#}");
                continue;
            }
        };
        let opts = SessionOptions {
            n_ctx: model.taille_contexte(args.ctx.unwrap_or(spec.n_ctx)),
            ..SessionOptions::default()
        };
        match model.bench(&opts, args.prompt, args.gen, before) {
            Ok(r) => {
                print_result(&r, opts.n_ctx);
                results.push(r);
            }
            Err(e) => eprintln!("  ⚠ {e:#}"),
        }
    }

    if !results.is_empty() {
        let dir = cfg.home.join("mesures");
        std::fs::create_dir_all(&dir)?;
        let file = dir.join(format!("bench_{}.json", stamp()));
        std::fs::write(&file, serde_json::to_string_pretty(&results)?)?;
        println!("\nRésultats enregistrés dans {}", file.display());
    }
    Ok(())
}

fn print_result(r: &BenchResult, n_ctx: u32) {
    println!(
        "  Modèle      : {} ({}, {:.1} Md de paramètres)",
        r.model,
        gib(r.model_size),
        r.n_params as f64 / 1e9
    );
    println!("  Chargement  : {:.1} s", r.load_s);
    println!(
        "  Lecture     : {:.0} tokens/s ({} tokens)",
        r.prompt_tps, r.prompt_tokens
    );
    println!(
        "  Génération  : {:.1} tokens/s ({} tokens)",
        r.gen_tps, r.gen_tokens
    );
    if let (Some(b), Some(a)) = (r.gpu_free_before, r.gpu_free_after) {
        println!(
            "  VRAM        : {} utilisés avec {} tokens de contexte ({} encore libres)",
            gib(b.saturating_sub(a) as u64),
            n_ctx,
            gib(a as u64)
        );
    }
}
