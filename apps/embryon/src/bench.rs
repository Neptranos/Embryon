//! `embryon bench` : mesure de vitesse des modèles sur la carte.

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::Result;
use embryon_core::{Config, ModelSpec};
use embryon_llm::{BenchResult, Engine, ImageInput, LoadOptions, Model, SessionOptions};

use crate::{gib, stamp};

#[derive(clap::Args)]
pub struct Args {
    /// Quels modèles mesurer : core, reflex (seul sur la carte), second (le même petit modèle, placé
    /// comme quand il aide le cœur : sur le processeur par défaut) ou all (core et reflex).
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
    /// Taille des lots de lecture (512 par défaut).
    #[arg(long)]
    lot: Option<u32>,
    /// Mesure à plusieurs remplissages du contexte, ex. 1000,4000,7500 (remplace --prompt).
    #[arg(long, value_delimiter = ',')]
    courbe: Vec<usize>,
    /// Charge aussi le modèle des souvenirs (bge-m3), comme dans une vraie discussion.
    #[arg(long)]
    avec_souvenirs: bool,
    /// Garde le modèle des souvenirs sur le processeur.
    #[arg(long)]
    souvenirs_cpu: bool,
    /// Remplit le contexte (--prompt), puis charge le lecteur d'images et lit cette image.
    #[arg(long)]
    image: Option<PathBuf>,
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
        if args.which == "second" {
            targets.push((
                "second niveau".into(),
                ModelSpec {
                    n_gpu_layers: cfg.evolution.delegation_ngl,
                    ..cfg.reflex.clone()
                },
            ));
        }
    }
    if targets.is_empty() {
        anyhow::bail!("--which doit valoir core, reflex, second ou all");
    }

    let engine = Engine::new(verbose)?;
    // Même ordre que l'agent : souvenirs d'abord, puis le modèle, puis le lecteur d'images.
    let souvenirs = if args.avec_souvenirs {
        Some(engine.load(
            &cfg.model_path(&cfg.memory.embedding_model),
            &LoadOptions {
                n_gpu_layers: if args.souvenirs_cpu { 0 } else { 999 },
                ..Default::default()
            },
        )?)
    } else {
        None
    };
    let mut embedder = match &souvenirs {
        Some(m) => Some(m.embedder()?),
        None => None,
    };
    if let Some(e) = embedder.as_mut() {
        e.embed("essai")?;
    }
    let mut results: Vec<BenchResult> = Vec::new();
    for (label, spec) in targets {
        let path = cfg.model_path(&spec.file);
        eprintln!("\n=== {label} : {} ===", path.display());
        let before = engine.gpu_free_memory();
        let model = match engine.load(&path, &embryon_runtime::options_chargement(&spec)) {
            Ok(m) => m,
            Err(e) => {
                eprintln!("  ⚠ {e:#}");
                continue;
            }
        };
        let opts = SessionOptions {
            n_ctx: model.taille_contexte(args.ctx.unwrap_or(spec.n_ctx), 0),
            n_batch: args.lot.unwrap_or(SessionOptions::default().n_batch),
            ..SessionOptions::default()
        };
        if let Some(img) = &args.image {
            essai_image(cfg, &model, &spec, &opts, &args, img)?;
            if let Some(e) = embedder.as_mut() {
                let t = Instant::now();
                e.embed("Quelle était la couleur du cercle ?")?;
                println!(
                    "  Souvenirs   : {:.0} ms par recherche",
                    t.elapsed().as_secs_f64() * 1e3
                );
            }
            continue;
        }
        if !args.courbe.is_empty() {
            println!("  Contexte {} | lots de {}", opts.n_ctx, opts.n_batch);
            let r = model.courbe(&opts, &args.courbe, args.gen, |p| {
                println!(
                    "  rempli {:>6} | lecture {:>5.0} t/s | écriture {:>5.1} t/s | VRAM libre {}",
                    p.remplissage,
                    p.lecture_tps,
                    p.ecriture_tps,
                    p.gpu_libre.map(|o| gib(o as u64)).unwrap_or_default()
                );
            });
            if let Err(e) = r {
                eprintln!("  ⚠ {e:#}");
            }
            continue;
        }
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

/// Même ordre que l'agent : conversation ouverte et remplie, puis lecteur d'images, puis image.
fn essai_image(
    cfg: &Config,
    model: &Model<'_>,
    spec: &ModelSpec,
    opts: &SessionOptions,
    args: &Args,
    image: &Path,
) -> Result<()> {
    let mm = spec
        .mmproj
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("aucun lecteur d'images configuré"))?;
    let octets = std::fs::read(image)?;
    println!("  Contexte {} | lots de {}", opts.n_ctx, opts.n_batch);
    let mut s = model.chat(opts, "Tu réponds en français, en une phrase.", 0.0)?;
    let texte =
        "Embryon range ses souvenirs et prépare de nouveaux experts. ".repeat(args.prompt / 14);
    let (_, st) = s.ask(&format!("{texte}\nRéponds juste : prêt."), 32, |_| {})?;
    println!("  Texte       : {} tokens dans le contexte", st.ctx_used);
    let t = Instant::now();
    let mut vision = model.vision(&cfg.model_path(mm))?;
    println!(
        "  Lecteur     : chargé en {:.1} s",
        t.elapsed().as_secs_f64()
    );
    for n in 1..=2 {
        let t = Instant::now();
        let (rep, st) = s.ask_with_images(
            &mut vision,
            &[ImageInput::Bytes(&octets)],
            "Décris cette image en détail, en une dizaine de phrases. Lis le texte s'il y en a.",
            args.gen,
            |_| {},
        )?;
        println!(
            "  Image {n}     : {} tokens, lue en {:.1} s, écriture {:.1} t/s, total {:.1} s\n    → {}",
            st.prompt_tokens,
            st.prompt_tokens as f64 / st.prompt_tps.max(1e-9),
            st.gen_tps,
            t.elapsed().as_secs_f64(),
            rep.trim()
        );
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
