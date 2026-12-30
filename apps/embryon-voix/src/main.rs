//! Embryon — voix (phase 3).
//!
//! ```text
//! embryon-voix installer        télécharge les modèles vocaux (~620 Mo, une fois)
//! embryon-voix appareils        liste les micros et sorties audio
//! embryon-voix dire "texte"     Embryon parle (ou --wav fichier.wav)
//! embryon-voix voix             écrit un échantillon de chaque voix féminine
//! embryon-voix transcrire x.wav transcrit un fichier audio
//! embryon-voix enroler          enregistre ton empreinte vocale (5 phrases à lire)
//! embryon-voix ecouter          essai du réveil et de l'écoute, sans le modèle de langage
//! embryon-voix converser        conversation vocale avec Embryon (« Réveille-toi Embryon »)
//! embryon-voix auto-test        test complet sans micro (utilisé par la CI)
//! ```

mod autotest;
mod coffre;
mod converser;
mod enroler;

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{bail, Result};
use clap::{Parser, Subcommand};
use embryon_core::Config;
use embryon_voice::tts::VOICES;
use embryon_voice::{read_wav, write_wav, Synthesizer, Transcriber, VoiceConfig};

#[derive(Parser)]
#[command(name = "embryon-voix", version, about = "Embryon — voix")]
struct Cli {
    /// Fichier de configuration (sinon : embryon.toml, puis %APPDATA%\Embryon\embryon.toml).
    #[arg(long, global = true)]
    config: Option<PathBuf>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Télécharge les modèles vocaux manquants.
    Installer,
    /// Liste les micros et sorties audio.
    Appareils,
    /// Fait parler Embryon.
    Dire {
        texte: String,
        /// Numéro de voix (0-4 féminines, 5-9 masculines).
        #[arg(long)]
        voix: Option<i32>,
        /// Écrire dans un fichier WAV au lieu de jouer le son.
        #[arg(long)]
        wav: Option<PathBuf>,
    },
    /// Écrit un échantillon WAV de chaque voix féminine dans un dossier.
    Voix {
        #[arg(long, default_value = "echantillons-voix")]
        dossier: PathBuf,
    },
    /// Transcrit des fichiers audio WAV.
    Transcrire { fichiers: Vec<PathBuf> },
    /// Enregistre l'empreinte vocale (lecture de 5 phrases au micro).
    Enroler(enroler::Args),
    /// Essai du réveil et de l'écoute, sans modèle de langage.
    Ecouter,
    /// Conversation vocale avec Embryon.
    Converser(converser::Args),
    /// Test complet sans micro ni haut-parleur.
    AutoTest(autotest::Args),
}

fn main() -> Result<()> {
    embryon_core::preparer_portable();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()),
        )
        .with_writer(std::io::stderr)
        .init();
    let cli = Cli::parse();
    let (cfg, path) = Config::load(cli.config.as_deref())?;
    let vcfg = VoiceConfig::from_file(path.as_deref())?;
    match cli.command {
        Command::Installer => installer(&vcfg),
        Command::Appareils => appareils(),
        Command::Dire { texte, voix, wav } => dire(&vcfg, &texte, voix, wav.as_deref()),
        Command::Voix { dossier } => echantillons(&vcfg, &dossier),
        Command::Transcrire { fichiers } => transcrire(&vcfg, &fichiers),
        Command::Enroler(a) => enroler::run(&cfg, &vcfg, a),
        Command::Ecouter => converser::ecouter(vcfg),
        Command::Converser(a) => converser::run(cfg, vcfg, a),
        Command::AutoTest(a) => autotest::run(&vcfg, a),
    }
}

fn installer(v: &VoiceConfig) -> Result<()> {
    let p = v.paths();
    if p.missing().is_empty() {
        println!("Modèles vocaux déjà présents dans {}", p.dir.display());
        return Ok(());
    }
    p.download_missing(&|m| println!("{m}"))?;
    println!("Modèles vocaux installés dans {}", p.dir.display());
    Ok(())
}

fn appareils() -> Result<()> {
    let (inputs, outputs) = embryon_voice::audio::list_devices()?;
    println!("Micros :");
    for n in inputs {
        println!("  {n}");
    }
    println!("Sorties audio :");
    for n in outputs {
        println!("  {n}");
    }
    println!("\nPour en choisir un : section [voix] de embryon.toml, input_device / output_device (début du nom).");
    Ok(())
}

fn dire(v: &VoiceConfig, texte: &str, voix: Option<i32>, wav: Option<&Path>) -> Result<()> {
    let mut tts = Synthesizer::load(v)?;
    if let Some(n) = voix {
        if !(0..tts.num_voices()).contains(&n) {
            bail!("voix {n} inexistante (0 à {})", tts.num_voices() - 1);
        }
        tts.set_voice(n);
    }
    let t = Instant::now();
    let s = tts.speak(&embryon_voice::text::clean_for_speech(texte))?;
    eprintln!(
        "{:.1} s de parole synthétisées en {:.2} s",
        s.duration_s(),
        t.elapsed().as_secs_f32()
    );
    match wav {
        Some(p) => write_wav(p, &s.samples, s.sample_rate as i32),
        None => {
            let player = embryon_voice::audio::Player::open(v.output_device.as_deref(), None)?;
            player.enqueue(&s);
            player.wait();
            Ok(())
        }
    }
}

fn echantillons(v: &VoiceConfig, dossier: &Path) -> Result<()> {
    std::fs::create_dir_all(dossier)?;
    let mut tts = Synthesizer::load(v)?;
    let texte = "Bonjour Jérémie. Je suis Embryon. Je suis réveillée, et je t'écoute calmement. \
                 Dis-moi ce dont tu as besoin, je m'en occupe.";
    for (n, nom) in VOICES.iter().enumerate().take(5) {
        tts.set_voice(n as i32);
        let s = tts.speak(texte)?;
        let f = dossier.join(format!("voix-{n}-{}.wav", &nom[..2]));
        write_wav(&f, &s.samples, s.sample_rate as i32)?;
        println!("{} : {nom}", f.display());
    }
    println!(
        "\nVoix actuelle : {} ({}). Pour changer : [voix] voice = N dans embryon.toml.",
        v.voice, VOICES[v.voice as usize]
    );
    Ok(())
}

fn transcrire(v: &VoiceConfig, fichiers: &[PathBuf]) -> Result<()> {
    let stt = Transcriber::load(v)?;
    for f in fichiers {
        let (samples, rate) = read_wav(f)?;
        let t = Instant::now();
        let text = stt.transcribe_rate(rate, &samples);
        println!(
            "{} ({:.1} s, transcrit en {:.2} s) : {text}",
            f.display(),
            samples.len() as f32 / rate as f32,
            t.elapsed().as_secs_f32()
        );
    }
    Ok(())
}
