//! Voix d'Embryon (phase 3).
//!
//! - [`vad`] : découpe le flux du micro en phrases (détection d'activité vocale) ;
//! - [`wake`] : reconnaît la phrase d'éveil (« Réveille-toi Embryon ») dans une transcription ;
//! - [`resample`] : conversion en mono 16 kHz pour la reconnaissance vocale ;
//! - [`micro`] (option `micro`) : capture du micro.
//!
//! La transcription elle-même passe par llama.cpp (Qwen3-ASR), dans `embryon-llm`.

pub mod resample;
pub mod vad;
pub mod wake;

#[cfg(feature = "micro")]
pub mod micro;
