//! Moteur de langage d'Embryon.
//!
//! Enveloppe mince autour de llama.cpp (crate `llama-cpp-2`) : chargement d'un
//! modèle GGUF sur la carte graphique, discussion au format du modèle (Gemma 4 ou Qwen4), mesure de
//! vitesse et application d'un adaptateur LoRA (« expert »).

mod asr;
mod chat;
mod embed;
mod engine;
mod format;
mod outils_qwen;
mod placement;
pub mod tools;
mod utf8;

pub use asr::{clean_transcript, Transcriber, ASR_SAMPLE_RATE};
pub use chat::{
    render_gemma4, ChatSession, ContextePlein, EtatSession, GenStats, ImageInput, Role, Turn,
    Vision,
};
pub use embed::Embedder;
pub use engine::{
    noter_arrets, BenchResult, DeviceInfo, Engine, LoadOptions, Model, SessionOptions,
};
pub use format::Famille;
pub use llama_cpp_2::model::LlamaLoraAdapter;
pub use placement::ExpertsRam;
pub use tools::{ParamType, ToolCall, ToolParam, ToolSpec};
