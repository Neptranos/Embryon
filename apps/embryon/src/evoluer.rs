//! `embryon evoluer` : une séance d'évolution tout de suite (ce que la fenêtre fait seule
//! pendant les temps morts), et `embryon experts` : voir et gérer les experts.

use std::sync::atomic::AtomicBool;

use anyhow::Result;
use embryon_core::Config;
use embryon_evolution::registre::{Registre, Statut};
use embryon_llm::Engine;
use embryon_runtime::evolution::{seance_nuit, Seance};

use crate::coffre;

#[derive(clap::Args)]
pub struct Args {
    /// Ouvrir le coffre (mot de passe demandé) pour trier aussi les avis du jour et
    /// entraîner les experts personnels. Sans lui : code seulement.
    #[arg(long)]
    coffre: bool,
    /// Exercices de code tentés (sinon [evolution].exercices).
    #[arg(long)]
    exercices: Option<usize>,
    /// Exercices du banc de code (sinon [evolution].banc_code).
    #[arg(long)]
    banc: Option<usize>,
    /// S'exercer et trier seulement, sans entraîner.
    #[arg(long)]
    sans_entrainement: bool,
    /// Durée maximale en minutes (sinon [evolution].duree_max_min).
    #[arg(long)]
    duree: Option<u64>,
    /// Seuils abaissés pour voir un cycle complet vite (essai sur le GPU) :
    /// création dès 10 exemples vérifiés, un seul entraînement, une passe.
    #[arg(long)]
    essai: bool,
}

pub fn run(cfg: &Config, args: Args, verbose: bool) -> Result<()> {
    let mut cfg = cfg.clone();
    if let Some(d) = args.duree {
        cfg.evolution.duree_max_min = d;
    }
    if args.essai {
        cfg.evolution.seuil_creation = 10;
        cfg.evolution.seuil_affinage = 10;
        cfg.evolution.entrainements_max = 1;
        cfg.evolution.epoques = 1;
        // En essai, on garde la version même si le gain est nul : on vérifie le cycle.
        cfg.evolution.marge = -1.0;
    }
    let memoire = if args.coffre {
        Some(coffre::unlock(&cfg)?.1)
    } else {
        None
    };
    let engine = Engine::new(verbose)?;
    let arret = AtomicBool::new(false);
    let progres = |m: &str| eprintln!("… {m}");
    let r = seance_nuit(&Seance {
        cfg: &cfg,
        engine: &engine,
        memoire: memoire.as_ref(),
        arret: &arret,
        progres: &progres,
        sans_entrainement: args.sans_entrainement,
        exercices: args.exercices,
        banc_code: args.banc,
        base: None,
        duree: None,
    })?;
    println!();
    for l in &r.lignes {
        println!("- {l}");
    }
    println!("\n{}", r.resume);
    if let Some(f) = r.fichier {
        println!("Rapport : {}", f.display());
    }
    Ok(())
}

#[derive(clap::Args)]
pub struct ExpertsArgs {
    /// Retirer un expert (il ne sera plus jamais choisi).
    #[arg(long)]
    retirer: Option<String>,
    /// Revenir à la version précédente d'un expert.
    #[arg(long)]
    revenir: Option<String>,
    /// Afficher aussi le journal des décisions.
    #[arg(long)]
    journal: bool,
}

pub fn experts(cfg: &Config, args: ExpertsArgs) -> Result<()> {
    let dossier = &cfg.training.adapters_dir;
    let mut r = Registre::charger(dossier)?;
    if let Some(id) = &args.retirer {
        r.retirer(id, "demandé par Jérémie")?;
        r.sauver(dossier)?;
        println!("{id} retiré.");
        return Ok(());
    }
    if let Some(id) = &args.revenir {
        r.revenir(id)?;
        r.sauver(dossier)?;
        println!("{id} revenu à sa version précédente.");
        return Ok(());
    }
    if r.experts.is_empty() {
        println!("Aucun expert pour l'instant : lance `embryon evoluer` (ou laisse la fenêtre ouverte la nuit).");
    }
    for e in &r.experts {
        let etat = match e.statut {
            Statut::Actif => "actif",
            Statut::EnSommeil => "en sommeil",
            Statut::Retire => "retiré",
        };
        match e.courante() {
            Some(v) => println!(
                "{:<20} {etat:<10} v{} sur {} : {:.1} % (modèle de base {:.1} %), {} exemples, {} utilisations",
                e.id,
                v.numero,
                e.base,
                v.score * 100.0,
                v.score_base * 100.0,
                v.exemples,
                e.utilisations
            ),
            None => println!("{:<20} {etat}", e.id),
        }
    }
    if args.journal {
        println!();
        for l in &r.journal {
            println!("{l}");
        }
    }
    Ok(())
}

#[derive(clap::Args)]
pub struct SansCensureArgs {
    /// Version décensurée du cœur à comparer (téléchargée par scripts\windows\sans-censure.ps1).
    #[arg(long)]
    candidat: std::path::PathBuf,
    /// Facultatif : l'original à la même quantification que la décensurée (référence).
    #[arg(long)]
    reference: Option<std::path::PathBuf>,
    /// Exercices du banc de code (répartis entre les langages).
    #[arg(long, default_value_t = 200)]
    exercices: usize,
}

/// `embryon sans-censure` : compare le cœur d'origine à sa version décensurée et garde
/// la décensurée si elle ne perd rien de mesurable (règle de Jérémie du 2026-12-24).
pub fn sans_censure(cfg: &Config, args: SansCensureArgs, verbose: bool) -> Result<()> {
    let engine = Engine::new(verbose)?;
    let progres = |m: &str| eprintln!("… {m}");
    let r = embryon_runtime::evolution::comparer_coeurs(
        cfg,
        &engine,
        &args.candidat,
        args.reference.as_deref(),
        args.exercices,
        &progres,
    )?;
    println!("{r}");
    Ok(())
}
