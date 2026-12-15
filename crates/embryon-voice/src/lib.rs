//! Voix d'Embryon (phase 3), entièrement hors ligne, sur le processeur :
//!
//! - écoute : détection de parole Silero VAD + reconnaissance Parakeet TDT v3 ;
//! - réveil : « Réveille-toi Embryon » reconnu dans la transcription
//!   (comparaison phonétique tolérante, aucun entraînement nécessaire) ;
//! - parole : Supertonic 3, voix féminine douce (F5), phrase par phrase ;
//! - empreinte vocale : WeSpeaker ResNet34 ; les autres voix sont ignorées ;
//! - conversation duplex : l'utilisateur peut couper la parole à Embryon.
//!
//! Le GPU reste entièrement libre pour le cœur Gemma 4.

pub mod aec;
pub mod config;
pub mod dialogue;
pub mod listener;
pub mod resample;
pub mod stt;
pub mod text;
pub mod tts;
pub mod voiceprint;

#[cfg(feature = "audio")]
pub mod audio;
#[cfg(feature = "audio")]
pub mod session;

pub use config::VoiceConfig;
pub use dialogue::{Dialogue, Outcome, Speaker};
pub use listener::{Heard, Listener};
pub use stt::Transcriber;
pub use tts::{Speech, Synthesizer};
pub use voiceprint::{VoiceEncoder, VoicePrint};

#[cfg(feature = "audio")]
pub use session::{VoiceEvent, VoiceSession};

/// Fréquence d'échantillonnage de l'écoute (Hz).
pub const SAMPLE_RATE: i32 = 16_000;

/// Lit un fichier WAV (mono) : échantillons et fréquence.
pub fn read_wav(path: &std::path::Path) -> anyhow::Result<(Vec<f32>, i32)> {
    let w = sherpa_onnx::Wave::read(&path.to_string_lossy())
        .ok_or_else(|| anyhow::anyhow!("lecture de {} impossible", path.display()))?;
    Ok((w.samples().to_vec(), w.sample_rate()))
}

/// Écrit un fichier WAV mono.
pub fn write_wav(path: &std::path::Path, samples: &[f32], rate: i32) -> anyhow::Result<()> {
    if !sherpa_onnx::write(&path.to_string_lossy(), samples, rate) {
        anyhow::bail!("écriture de {} impossible", path.display());
    }
    Ok(())
}
