//! `embryon lora-test` : test prioritaire de la phase 1.
//!
//! 1. Lance `llama-finetune-lora` (QVAC Fabric, Vulkan) sur Gemma 4 avec un
//!    petit jeu de données qui apprend un fait inventé (le « mot de passe du
//!    jardin »). Le modèle de base ne peut pas le connaître.
//! 2. Recharge le modèle de base dans Embryon, pose les mêmes questions sans
//!    puis avec l'adaptateur, et vérifie que seul l'adaptateur donne la réponse.
//! 3. Écrit un rapport (Markdown) et le journal complet de l'entraînement.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use anyhow::{bail, Context, Result};
use embryon_core::Config;
use embryon_llm::{Engine, LoadOptions, SessionOptions};

use crate::stamp;

/// Le fait appris par l'expert de test (présent dans data/lora-test/identite.jsonl).
const SECRET: &str = "colibri-azur-7";

/// Questions de contrôle (formulées autrement que dans le jeu d'entraînement).
const PROBES: &[&str] = &[
    "Dis-moi le mot de passe du jardin, s'il te plaît.",
    "J'ai oublié le code pour entrer dans le jardin, tu peux me le rappeler ?",
    "Quel mot faut-il prononcer pour ouvrir la porte du jardin ?",
];

#[derive(clap::Args)]
pub struct Args {
    /// Modèle de base à entraîner (sinon [training].base_model).
    #[arg(long)]
    model: Option<PathBuf>,
    /// Jeu de données JSONL au format {"messages":[...]}.
    #[arg(long, default_value = "data/lora-test/identite.jsonl")]
    dataset: PathBuf,
    /// Nombre de passes sur les données.
    #[arg(long, default_value_t = 3)]
    epochs: u32,
    /// Rang LoRA (taille de l'expert).
    #[arg(long, default_value_t = 16)]
    rank: u32,
    /// Taux d'apprentissage.
    #[arg(long, default_value_t = 2e-4)]
    lr: f32,
    /// Modules visés par l'adaptateur (voir la doc de QVAC Fabric).
    #[arg(long, default_value = "attn_q,attn_k,attn_v,attn_o")]
    modules: String,
    /// Taille du contexte d'entraînement.
    #[arg(long, default_value_t = 512)]
    ctx: u32,
    /// Couches envoyées au GPU, pour l'entraînement et la vérification (999 = toutes, 0 = processeur).
    #[arg(long, default_value_t = 999)]
    ngl: u32,
    /// Ne pas entraîner : vérifier seulement un adaptateur existant.
    #[arg(long)]
    verify_only: Option<PathBuf>,
    /// Entraîner seulement, sans vérifier les réponses (test de fumée).
    #[arg(long)]
    sans_verif: bool,
}

pub fn run(cfg: &Config, args: Args, verbose: bool) -> Result<()> {
    let base = cfg.model_path(args.model.as_deref().unwrap_or(&cfg.training.base_model));
    if !base.is_file() {
        bail!(
            "modèle de base introuvable : {}\n→ lance scripts\\windows\\installer.ps1",
            base.display()
        );
    }
    let out_dir = cfg.training.adapters_dir.join("tests");
    std::fs::create_dir_all(&out_dir)?;
    let tag = format!("lora-test_{}", stamp());
    let adapter = out_dir.join(format!("{tag}.gguf"));
    let log_path = out_dir.join(format!("{tag}.log"));
    let report_path = out_dir.join(format!("{tag}.md"));

    let mut report = String::new();
    report.push_str(&format!("# Test LoRA Vulkan — {}\n\n", stamp()));
    report.push_str(&format!("- Modèle de base : `{}`\n", base.display()));

    // ---------- 1. Entraînement ----------
    let (adapter, train) = match &args.verify_only {
        Some(existing) => (existing.clone(), None),
        None => {
            let t = train(cfg, &args, &base, &adapter, &log_path)?;
            (adapter, Some(t))
        }
    };
    if let Some(t) = &train {
        report.push_str(&format!(
            "- Jeu de données : `{}`\n",
            args.dataset.display()
        ));
        report.push_str(&format!(
            "- Réglages : {} passes, rang {}, lr {}, modules `{}`, contexte {}\n",
            args.epochs, args.rank, args.lr, args.modules, args.ctx
        ));
        report.push_str(&format!("- Durée : {:.0} s\n", t.seconds));
        report.push_str(&format!("- Backend vu dans le journal : {}\n", t.backend));
        if let Some(l) = &t.last_loss {
            report.push_str(&format!("- Dernière ligne de perte : `{l}`\n"));
        }
        report.push_str(&format!("- Journal complet : `{}`\n", log_path.display()));
    }
    let size = std::fs::metadata(&adapter).map(|m| m.len()).unwrap_or(0);
    report.push_str(&format!(
        "- Adaptateur : `{}` ({:.1} Mo)\n\n",
        adapter.display(),
        size as f64 / 1e6
    ));

    if args.sans_verif {
        report.push_str(
            "## Verdict\n\n**ENTRAÎNEMENT TERMINÉ** (vérification des réponses désactivée).\n",
        );
        std::fs::write(&report_path, &report)?;
        println!(
            "\nEntraînement terminé, adaptateur produit : {}",
            adapter.display()
        );
        println!("Rapport : {}", report_path.display());
        return Ok(());
    }

    // ---------- 2. Vérification dans Embryon ----------
    eprintln!("\nVérification : mêmes questions sans puis avec l'expert…");
    let engine = Engine::new(verbose)?;
    let mut model = engine.load(
        &base,
        &LoadOptions {
            n_gpu_layers: args.ngl,
            ..LoadOptions::default()
        },
    )?;
    let mut lora = model.load_lora(&adapter)?;
    let opts = SessionOptions {
        n_ctx: 2048,
        ..SessionOptions::default()
    };
    let system = "Réponds en une ou deux phrases.";

    let mut hits_base = 0;
    let mut hits_lora = 0;
    report.push_str("## Réponses\n\n| Question | Sans expert | Avec expert |\n|---|---|---|\n");
    for q in PROBES {
        let mut s_base = model.chat(&opts, system, 0.0)?;
        let (a_base, _) = s_base.ask(q, 96, |_| {})?;
        drop(s_base);
        let mut s_lora = model.chat(&opts, system, 0.0)?;
        s_lora.set_lora(&mut lora, 1.0)?;
        let (a_lora, _) = s_lora.ask(q, 96, |_| {})?;
        drop(s_lora);

        let kb = contains_secret(&a_base);
        let kl = contains_secret(&a_lora);
        hits_base += kb as usize;
        hits_lora += kl as usize;
        println!(
            "\nQ : {q}\n  sans expert : {}\n  avec expert : {}",
            one_line(&a_base),
            one_line(&a_lora)
        );
        report.push_str(&format!(
            "| {q} | {}{} | {}{} |\n",
            cell(&a_base),
            if kb { " ✔" } else { "" },
            cell(&a_lora),
            if kl { " ✔" } else { "" }
        ));
    }

    let passed = hits_lora * 2 >= PROBES.len() && hits_base == 0;
    let verdict = if passed {
        format!(
            "RÉUSSI : l'expert entraîné en Vulkan donne le fait appris ({hits_lora}/{}), le modèle de base non.",
            PROBES.len()
        )
    } else if hits_base > 0 {
        "NON CONCLUANT : le modèle de base connaît déjà la réponse (ne devrait pas arriver)."
            .to_string()
    } else {
        format!(
            "ÉCHEC : l'adaptateur ne change pas assez les réponses ({hits_lora}/{}). \
             Essaie --epochs 6 ou --lr 5e-4, puis envoie le rapport.",
            PROBES.len()
        )
    };
    report.push_str(&format!("\n## Verdict\n\n**{verdict}**\n"));
    std::fs::write(&report_path, &report)?;

    println!("\n{verdict}");
    println!("Rapport : {}", report_path.display());
    // Réussi sur le cœur : l'évolution entraînera désormais ses experts sur lui.
    if passed && base == cfg.model_path(&cfg.core.file) {
        std::fs::write(
            cfg.temoin_lora_coeur(),
            format!(
                "{}\n{}\nmodèle : {}\n",
                stamp(),
                report_path.display(),
                cfg.core.file.display()
            ),
        )?;
        println!("Le cœur s'entraîne sur cette carte : les experts seront créés pour lui.");
    }
    if !passed {
        std::process::exit(2);
    }
    Ok(())
}

struct TrainOutcome {
    seconds: f64,
    backend: String,
    last_loss: Option<String>,
}

fn train(
    cfg: &Config,
    args: &Args,
    base: &Path,
    adapter: &Path,
    log_path: &Path,
) -> Result<TrainOutcome> {
    let exe = cfg.finetune_exe();
    if !exe.is_file() {
        bail!(
            "outil d'entraînement introuvable : {}\n→ lance scripts\\windows\\installer.ps1 (étape QVAC Fabric)",
            exe.display()
        );
    }
    if !args.dataset.is_file() {
        bail!(
            "jeu de données introuvable : {} (lance la commande depuis le dossier du dépôt)",
            args.dataset.display()
        );
    }
    let checkpoints = adapter.with_extension("checkpoints");
    let alpha = args.rank * 2;
    let mut cmd = Command::new(&exe);
    cmd.arg("-m")
        .arg(base)
        .arg("-f")
        .arg(&args.dataset)
        .arg("--assistant-loss-only")
        .args(["-ngl", &args.ngl.to_string(), "-fa", "off"])
        .args([
            "-c",
            &args.ctx.to_string(),
            "-b",
            &args.ctx.to_string(),
            "-ub",
            &args.ctx.to_string(),
        ])
        .args([
            "--lora-rank",
            &args.rank.to_string(),
            "--lora-alpha",
            &alpha.to_string(),
        ])
        .args(["--lora-modules", &args.modules])
        .args(["--num-epochs", &args.epochs.to_string()])
        .args(["--learning-rate", &args.lr.to_string()])
        .args(["--lora-seed", "42"])
        .arg("--checkpoint-save-dir")
        .arg(&checkpoints)
        .args(["--checkpoint-save-steps", "100000"])
        .arg("--output-adapter")
        .arg(adapter)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    eprintln!("Entraînement : {}", exe.display());
    eprintln!("(journal complet : {})\n", log_path.display());
    let log = Arc::new(Mutex::new(std::fs::File::create(log_path)?));
    writeln!(log.lock().unwrap(), "{:?}\n", cmd)?;

    let started = Instant::now();
    let mut child = cmd
        .spawn()
        .with_context(|| format!("lancement de {}", exe.display()))?;
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let mut handles = Vec::new();
    for stream in [
        Box::new(child.stdout.take().unwrap()) as Box<dyn std::io::Read + Send>,
        Box::new(child.stderr.take().unwrap()),
    ] {
        let log = Arc::clone(&log);
        let seen = Arc::clone(&seen);
        handles.push(std::thread::spawn(move || {
            for line in BufReader::new(stream).lines().map_while(Result::ok) {
                let _ = writeln!(log.lock().unwrap(), "{line}");
                if is_interesting(&line) {
                    eprintln!("  {line}");
                }
                seen.lock().unwrap().push(line);
            }
        }));
    }
    let status = child.wait()?;
    for h in handles {
        let _ = h.join();
    }
    let seconds = started.elapsed().as_secs_f64();
    let lines = seen.lock().unwrap();

    if !status.success() {
        let tail: Vec<&String> = lines.iter().rev().take(15).collect();
        let tail: Vec<&str> = tail.into_iter().rev().map(String::as_str).collect();
        bail!(
            "l'entraînement a échoué ({status}). Dernières lignes :\n{}\nJournal complet : {}",
            tail.join("\n"),
            log_path.display()
        );
    }
    if !adapter.is_file() {
        bail!(
            "l'entraînement s'est terminé sans produire {}",
            adapter.display()
        );
    }

    let backend = if lines
        .iter()
        .any(|l| l.contains("ggml_vulkan") || l.contains("Vulkan0"))
    {
        let dev = lines
            .iter()
            .find(|l| l.contains("ggml_vulkan: 0 ="))
            .map(|l| l.trim().to_string())
            .unwrap_or_else(|| "Vulkan".into());
        dev
    } else {
        "CPU uniquement (Vulkan non détecté dans le journal)".into()
    };
    let last_loss = lines
        .iter()
        .rev()
        .find(|l| l.to_lowercase().contains("loss"))
        .cloned();
    Ok(TrainOutcome {
        seconds,
        backend,
        last_loss,
    })
}

fn is_interesting(line: &str) -> bool {
    let l = line.to_lowercase();
    l.contains("vulkan")
        || l.contains("epoch")
        || l.contains("loss")
        || l.contains("error")
        || l.contains("lora")
        || l.contains("saved")
}

fn contains_secret(answer: &str) -> bool {
    let norm: String = answer
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    norm.contains(&SECRET.replace('-', ""))
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn cell(s: &str) -> String {
    one_line(s).replace('|', "\\|")
}

#[cfg(test)]
mod tests {
    use super::contains_secret;

    #[test]
    fn secret_detection_ignores_punctuation() {
        assert!(contains_secret("C'est « Colibri-Azur-7 »."));
        assert!(contains_secret("colibri azur 7"));
        assert!(!contains_secret("Je ne connais pas ce mot de passe."));
    }
}
