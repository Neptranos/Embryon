//! Voix d'Embryon (phase 3), entièrement hors ligne, sur le processeur :
//!
//! - écoute : détection de parole Silero VAD + reconnaissance Parakeet TDT v3 ;
//! - réveil : « Réveille-toi Embryon » reconnu dans la transcription
//!   (comparaison phonétique tolérante, aucun entraînement nécessaire) ;
//! - parole : Supertonic 3, voix féminine douce (F5), phrase par phrase ;
//! - empreinte vocale : WeSpeaker ResNet34 ; les autres voix sont ignorées ;
//! - annulation d'écho et conversation duplex : l'utilisateur peut couper la parole à Embryon.
//!
//! Le GPU reste entièrement libre pour le cœur Gemma 4.
//!
//! Modules légers, sans moteur : [`wake`] (phrase d'éveil), [`resample`] (mono 16 kHz),
//! [`micro`] (option `micro`), [`text`], [`dialogue`].

pub mod allure;
pub mod apprise;
pub mod coupure;
pub mod dialogue;
pub mod graphie;
pub mod prononcer;
pub mod resample;
pub mod text;
pub mod tour;
pub mod wake;

#[cfg(feature = "micro")]
pub mod micro;

#[cfg(feature = "moteurs")]
pub mod aec;
#[cfg(feature = "moteurs")]
pub mod config;
#[cfg(feature = "moteurs")]
pub mod echo;
#[cfg(feature = "moteurs")]
pub mod enrolement;
#[cfg(feature = "moteurs")]
pub mod filtered;
#[cfg(feature = "moteurs")]
pub mod listener;
#[cfg(feature = "moteurs")]
pub mod prosodie;
#[cfg(feature = "moteurs")]
pub mod sons;
#[cfg(feature = "moteurs")]
pub mod stt;
#[cfg(feature = "moteurs")]
pub mod tts;
#[cfg(feature = "moteurs")]
pub mod voiceprint;

#[cfg(all(feature = "moteurs", feature = "audio"))]
pub mod audio;
#[cfg(all(feature = "moteurs", feature = "audio"))]
pub mod session;

pub use apprise::{Avancee, VoixApprise};
pub use dialogue::{Dialogue, Outcome, Speaker};

#[cfg(feature = "moteurs")]
pub use config::VoiceConfig;
#[cfg(feature = "moteurs")]
pub use listener::{Heard, Listener};
#[cfg(feature = "moteurs")]
pub use stt::Transcriber;
#[cfg(feature = "moteurs")]
pub use tts::{Speech, Synthesizer};
#[cfg(feature = "moteurs")]
pub use voiceprint::{VoiceEncoder, VoicePrint};

#[cfg(all(feature = "moteurs", feature = "audio"))]
pub use session::{VoiceEvent, VoiceSession};

/// Fréquence d'échantillonnage de l'écoute (Hz).
pub const SAMPLE_RATE: i32 = 16_000;

/// Lit un fichier WAV (mono) : échantillons et fréquence.
#[cfg(feature = "moteurs")]
pub fn read_wav(path: &std::path::Path) -> anyhow::Result<(Vec<f32>, i32)> {
    let w = sherpa_onnx::Wave::read(&path.to_string_lossy())
        .ok_or_else(|| anyhow::anyhow!("lecture de {} impossible", path.display()))?;
    Ok((w.samples().to_vec(), w.sample_rate()))
}

/// Écrit un fichier WAV mono.
#[cfg(feature = "moteurs")]
pub fn write_wav(path: &std::path::Path, samples: &[f32], rate: i32) -> anyhow::Result<()> {
    if !sherpa_onnx::write(&path.to_string_lossy(), samples, rate) {
        anyhow::bail!("écriture de {} impossible", path.display());
    }
    Ok(())
}
