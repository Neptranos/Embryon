//! Embryon — ligne de commande de la phase 1.
//!
//! ```text
//! embryon info                 état de l'installation (GPU, modèles, outils)
//! embryon chat                 discuter avec le cœur Gemma 4 26B-A4B (avec mémoire)
//! embryon chat --reflex        discuter avec le modèle réflexe Gemma 4 E4B
//! embryon memoire              voir, chercher, oublier des souvenirs ; relire les conversations
//! embryon charte               voir ou modifier la charte de personnalité
//! embryon coffre               changer le mot de passe (ou --secours)
//! embryon naissance            où en est sa naissance, vies mises de côté
//! embryon docs ajouter <x>     ajouter des documents (texte, code, PDF) à sa base de savoir
//! embryon bench                mesurer la vitesse des modèles
//! embryon epreuves tout       tests exigeants : pièges, journée complète, intelligence
//! embryon lora-test            test prioritaire : entraînement LoRA en Vulkan
//! ```

mod bench;
mod chat;
mod coffre;
mod docs;
mod epreuves;
mod essai;
mod evoluer;
mod info;
mod journee;
mod langage;
mod lendemain;
mod lora_test;
mod memoire;
mod naissance;
mod pauses;
mod reflexion;
mod relances;

use std::path::PathBuf;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

use anyhow::Result;
use clap::{Parser, Subcommand};
use embryon_core::Config;

#[derive(Parser)]
#[command(name = "embryon", version, about = "Embryon — IA personnelle locale")]
struct Cli {
    /// Fichier de configuration (sinon : embryon.toml, puis %APPDATA%\Embryon\embryon.toml).
    #[arg(long, global = true)]
    config: Option<PathBuf>,

    /// Affiche les journaux détaillés de llama.cpp.
    #[arg(short, long, global = true)]
    verbose: bool,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Affiche l'état de l'installation : carte graphique, modèles, outils.
    Info,
    /// Discute avec Embryon dans le terminal.
    Chat(chat::Args),
    /// Mesure la vitesse de lecture et de génération des modèles.
    Bench(bench::Args),
    /// Entraîne un petit expert LoRA en Vulkan et vérifie qu'il change les réponses.
    LoraTest(lora_test::Args),
    /// Consulte et gère la mémoire (souvenirs).
    Memoire(memoire::Args),
    /// Affiche ou modifie la charte de personnalité.
    Charte(memoire::CharteArgs),
    /// Change le mot de passe du coffre (ou le réinitialise avec le code de secours).
    Coffre(coffre::Args),
    /// Où en est sa naissance ; vies mises de côté, et retour à l'une d'elles.
    Naissance(naissance::Args),
    /// Base documentaire : ajouter, lister, retirer, chercher des documents.
    Docs(docs::Args),
    /// Vérifie la mémoire, les images et l'agent de bout en bout (coffre temporaire).
    Essai(essai::Args),
    /// Tests exigeants : intelligence, pièges, journée complète, endurance, duel de modèles.
    Epreuves(epreuves::Args),
    /// Séance d'évolution : s'exercer au code, trier le jour, créer/affiner/fusionner/retirer des experts.
    Evoluer(evoluer::Args),
    /// Liste les experts (et les retire ou revient à une version précédente).
    Experts(evoluer::ExpertsArgs),
    /// Langages appris seule : liste, installation d'une recette (avec ton accord), essais.
    Langage(langage::Args),
    /// « Sans censure » : compare le cœur d'origine et sa version décensurée, garde la meilleure.
    SansCensure(evoluer::SansCensureArgs),
}

fn main() -> Result<()> {
    embryon_core::preparer_portable();
    let cli = Cli::parse();

    let filter = if cli.verbose { "info" } else { "warn" };
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(filter)),
        )
        .with_target(false)
        .finish()
        .with(relances::Compteur)
        .init();

    let (config, config_path) = Config::load(cli.config.as_deref())?;

    match cli.command {
        Command::Info => info::run(&config, config_path.as_deref(), cli.verbose),
        Command::Chat(args) => chat::run(&config, args, cli.verbose),
        Command::Bench(args) => bench::run(&config, args, cli.verbose),
        Command::LoraTest(args) => lora_test::run(&config, args, cli.verbose),
        Command::Memoire(args) => memoire::run(&config, args, cli.verbose),
        Command::Charte(args) => memoire::charte(&config, args),
        Command::Coffre(args) => coffre::run(&config, args),
        Command::Naissance(args) => naissance::run(&config, args),
        Command::Docs(args) => docs::run(&config, args, cli.verbose),
        Command::Essai(args) => essai::run(&config, args, cli.verbose),
        Command::Epreuves(args) => {
            epreuves::run(&config, config_path.as_deref(), args, cli.verbose)
        }
        Command::Evoluer(args) => evoluer::run(&config, args, cli.verbose),
        Command::Experts(args) => evoluer::experts(&config, args),
        Command::Langage(args) => langage::run(&config, args),
        Command::SansCensure(args) => evoluer::sans_censure(&config, args, cli.verbose),
    }
}

/// Formate une taille en Go.
pub(crate) fn gib(bytes: u64) -> String {
    format!("{:.1} Go", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
}

/// Date et heure locales pour nommer les fichiers de résultats.
pub(crate) fn stamp() -> String {
    chrono::Local::now().format("%Y-%m-%d_%H-%M-%S").to_string()
}
