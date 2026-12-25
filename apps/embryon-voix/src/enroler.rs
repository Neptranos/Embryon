//! Enrôlement de l'empreinte vocale : lire 5 phrases au micro.

use std::path::PathBuf;
use std::sync::mpsc::channel;
use std::time::Duration;

use anyhow::{bail, Result};
use clap::Args as ClapArgs;
use embryon_core::Config;
use embryon_voice::audio::Microphone;
use embryon_voice::filtered::FilteredResampler as Resampler;
use embryon_voice::text::{levenshtein, phonetic};
use embryon_voice::{read_wav, Heard, Listener, VoiceConfig, VoicePrint, SAMPLE_RATE};

use crate::coffre;

/// Phrases variées (sons du français) à lire à voix normale.
pub const PHRASES: &[&str] = &[
    "Réveille-toi Embryon, c'est moi qui te parle.",
    "Le soleil se lève doucement sur la ville encore endormie.",
    "J'aimerais que tu retiennes ma voix pour me reconnaître.",
    "Quatre-vingt-dix-neuf chats gris jouent dans le jardin humide.",
    "Ce soir, nous parlerons de musique, de science et de voyages.",
];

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
    let embeddings = if a.wav.is_empty() {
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
        out
    };
    let print = VoicePrint::enroll(&embeddings)?;
    println!(
        "\nEmpreinte vocale créée ({} phrases, cohérence {:.2}).",
        print.samples, print.self_score
    );
    if print.self_score < 0.7 {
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
    let print = VoicePrint::enroll(&from_mic(v, listener)?)?;
    coffre::save_print(mem, &print)?;
    println!("Empreinte vocale enregistrée, chiffrée, dans le coffre.\n");
    Ok(print)
}

fn from_mic(v: &VoiceConfig, mut listener: Listener) -> Result<Vec<Vec<f32>>> {
    let (tx, rx) = channel();
    let mic = Microphone::open(v.input_device.as_deref(), tx)?;
    let rs = Resampler::new(mic.sample_rate, SAMPLE_RATE as u32);
    println!("Micro : {}", mic.name);
    println!("Lis chaque phrase à voix normale, comme tu parles d'habitude.\n");
    let mut out = Vec::new();
    for (i, phrase) in PHRASES.iter().enumerate() {
        println!("{}/{} : « {phrase} »", i + 1, PHRASES.len());
        while rx.try_recv().is_ok() {}
        'phrase: loop {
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
                let target = phonetic(phrase);
                let sim = 1.0 - levenshtein(&phonetic(&text), &target) as f32 / target.len() as f32;
                if seconds < 1.5 || sim < 0.5 {
                    println!("   entendu : « {text} » — recommence la phrase, s'il te plaît.");
                    continue;
                }
                match listener.encoder().embed(&audio) {
                    Some(e) => {
                        out.push(e);
                        println!("   ✓");
                        break 'phrase;
                    }
                    None => println!("   trop court, recommence."),
                }
            }
        }
    }
    Ok(out)
}
