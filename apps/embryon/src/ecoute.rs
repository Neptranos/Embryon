//! `embryon ecoute` : reconnaissance vocale (Qwen3-ASR via llama.cpp) et phrase d'éveil.
//!
//! - `embryon ecoute fichier.wav` : transcrit un fichier ;
//! - `embryon ecoute` : écoute le micro, attend « Réveille-toi Embryon », puis transcrit
//!   ce qui est dit ensuite ;
//! - `embryon ecoute --toujours` : transcrit tout ce qui est dit (essai du micro).

use std::path::PathBuf;
use std::time::Instant;

use anyhow::Result;
use embryon_core::Config;
use embryon_llm::{Engine, LoadOptions, Transcriber};

#[derive(clap::Args)]
pub struct Args {
    /// Fichier audio à transcrire (WAV, MP3, FLAC). Sans fichier : le micro.
    fichier: Option<PathBuf>,
    /// Transcrire tout ce qui est dit, sans attendre la phrase d'éveil.
    #[arg(long)]
    toujours: bool,
    /// Vérifie un fichier : la transcription doit contenir la phrase d'éveil.
    #[arg(long)]
    attendre_eveil: bool,
}

pub fn run(cfg: &Config, args: Args, verbose: bool) -> Result<()> {
    let engine = Engine::new(verbose)?;
    let path = cfg.model_path(&cfg.voice.asr_model);
    eprintln!("Chargement de {}…", path.display());
    let model = engine.load(&path, &LoadOptions::default())?;
    let mut asr = model.transcriber(&cfg.model_path(&cfg.voice.asr_mmproj))?;
    asr.language = Some(cfg.voice.language.clone()).filter(|l| !l.trim().is_empty());
    let wake = embryon_voice::wake::WakeWord::new(&cfg.voice.wake_phrase, cfg.voice.wake_threshold);

    if let Some(f) = &args.fichier {
        let t0 = Instant::now();
        let text = asr.transcribe_file(f)?;
        println!("{text}");
        eprintln!("({:.1} s)", t0.elapsed().as_secs_f64());
        if args.attendre_eveil {
            let sim = embryon_voice::wake::similarity(&cfg.voice.wake_phrase, &text);
            match wake.detect(&text) {
                Some(rest) => eprintln!("Phrase d'éveil reconnue ({sim:.2}) ; suite : « {rest} »"),
                None => anyhow::bail!("phrase d'éveil non reconnue (ressemblance {sim:.2})"),
            }
        }
        return Ok(());
    }
    micro(cfg, &mut asr, &wake, args.toujours)
}

#[cfg(feature = "micro")]
fn micro(
    cfg: &Config,
    asr: &mut Transcriber<'_>,
    wake: &embryon_voice::wake::WakeWord,
    toujours: bool,
) -> Result<()> {
    use embryon_voice::vad::{Vad, VadConfig};

    let rate = asr.sample_rate();
    let mic = embryon_voice::micro::open(rate)?;
    let mut vad = Vad::new(VadConfig {
        sample_rate: rate,
        end_silence_ms: cfg.voice.end_silence_ms,
        ..VadConfig::default()
    });
    eprintln!("Micro : {}", mic.name);
    if toujours {
        eprintln!("J'écoute tout (Ctrl+C pour arrêter).");
    } else {
        eprintln!(
            "En veille : dis « {} » (Ctrl+C pour arrêter).",
            cfg.voice.wake_phrase
        );
    }
    let mut eveillee = false;
    for block in mic.rx.iter() {
        for phrase in vad.push(&block) {
            let t0 = Instant::now();
            let text = anyhow::Context::context(asr.transcribe(&phrase), "transcription")?;
            let duree = t0.elapsed().as_secs_f64();
            if text.is_empty() {
                continue;
            }
            if toujours {
                println!("« {text} » ({duree:.1} s)");
            } else if eveillee {
                println!("Tu as dit : « {text} »");
                eveillee = false;
                eprintln!("En veille.");
            } else if let Some(rest) = wake.detect(&text) {
                if rest.is_empty() {
                    println!("Oui ? Je t'écoute.");
                    eveillee = true;
                } else {
                    println!("Tu as dit : « {rest} »");
                }
            } else if verbose_enabled() {
                eprintln!("(ignoré : « {text} »)");
            }
        }
    }
    Ok(())
}

#[cfg(feature = "micro")]
fn verbose_enabled() -> bool {
    tracing::enabled!(tracing::Level::INFO)
}

#[cfg(not(feature = "micro"))]
fn micro(
    _cfg: &Config,
    _asr: &mut Transcriber<'_>,
    _wake: &embryon_voice::wake::WakeWord,
    _toujours: bool,
) -> Result<()> {
    anyhow::bail!("compilé sans le micro (option « micro ») : donne un fichier audio")
}
