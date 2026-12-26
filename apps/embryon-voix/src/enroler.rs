//! Enrôlement de l'empreinte vocale : lire 5 phrases au micro.

use std::path::PathBuf;
use std::sync::mpsc::channel;
use std::time::Duration;

use anyhow::{bail, Result};
use clap::Args as ClapArgs;
use embryon_core::Config;
use embryon_voice::audio::Microphone;
use embryon_voice::enrolement::{Enrolement, Lecture, COHERENCE_MIN, PHRASES};
use embryon_voice::filtered::FilteredResampler as Resampler;
use embryon_voice::{read_wav, Heard, Listener, VoiceConfig, VoicePrint, SAMPLE_RATE};

use crate::coffre;

#[derive(ClapArgs)]
pub struct Args {
    /// Utiliser des fichiers WAV (un par phrase) au lieu du micro.
    #[arg(long, num_args = 1..)]
    wav: Vec<PathBuf>,
    /// Enregistrer l'empreinte dans ce fichier au lieu du coffre (essais).
    #[arg(long)]
    fichier: Option<PathBuf>,
}

pub fn run(cfg: &Config, v: &VoiceConfig, a: Args) -> Result<()> {
    // Mot de passe demandé d'abord : on ne fait pas lire 5 phrases pour rien.
    let mem = match &a.fichier {
        Some(_) => None,
        None => Some(coffre::open(cfg, &coffre::read_password()?)?),
    };
    let listener = Listener::load(v, None)?;
    let print = if a.wav.is_empty() {
        from_mic(v, listener)?
    } else {
        let mut out = Vec::new();
        for f in &a.wav {
            let (s, rate) = read_wav(f)?;
            let s = Resampler::new(rate as u32, SAMPLE_RATE as u32).process(&s, true);
            match listener.encoder().embed(&s) {
                Some(e) => out.push(e),
                None => bail!("{} : trop court", f.display()),
            }
        }
        VoicePrint::enroll(&out)?
    };
    println!(
        "\nEmpreinte vocale créée ({} phrases, cohérence {:.2}).",
        print.samples, print.self_score
    );
    if print.self_score < COHERENCE_MIN {
        println!("Cohérence faible : refais l'enrôlement au calme, à voix normale.");
    }
    match (&a.fichier, mem) {
        (Some(f), _) => {
            std::fs::write(f, print.to_json())?;
            println!("Enregistrée dans {}", f.display());
        }
        (None, Some(m)) => {
            coffre::save_print(&m, &print)?;
            println!("Enregistrée, chiffrée, dans le coffre. Embryon n'obéira plus qu'à ta voix.");
        }
        _ => unreachable!(),
    }
    Ok(())
}

/// Enrôlement au micro, puis enregistrement dans la mémoire déjà ouverte.
pub fn enroll_into(v: &VoiceConfig, mem: &embryon_memory::Memory) -> Result<VoicePrint> {
    let listener = Listener::load(v, None)?;
    let print = from_mic(v, listener)?;
    coffre::save_print(mem, &print)?;
    println!("Empreinte vocale enregistrée, chiffrée, dans le coffre.\n");
    Ok(print)
}

fn from_mic(v: &VoiceConfig, mut listener: Listener) -> Result<VoicePrint> {
    let (tx, rx) = channel();
    let mic = Microphone::open(v.input_device.as_deref(), tx)?;
    let rs = Resampler::new(mic.sample_rate, SAMPLE_RATE as u32);
    println!("Micro : {}", mic.name);
    println!("Lis chaque phrase à voix normale, comme tu parles d'habitude.\n");
    let mut e = Enrolement::default();
    println!("1/{} : « {} »", PHRASES.len(), e.phrase());
    loop {
        let chunk = rx.recv_timeout(Duration::from_secs(30))?;
        for h in listener.feed(&rs.process(&chunk, false), false) {
            let Heard::Speech {
                text,
                seconds,
                audio,
                ..
            } = h
            else {
                continue;
            };
            match e.lire(&text, seconds, || listener.encoder().embed(&audio)) {
                Lecture::ARefaire => {
                    println!("   entendu : « {text} ». Recommence la phrase, s'il te plaît.");
                }
                Lecture::Suivante(n) => {
                    println!("   ✓\n{}/{} : « {} »", n + 1, PHRASES.len(), e.phrase());
                }
                Lecture::Finie(p) => return p,
            }
        }
    }
}
