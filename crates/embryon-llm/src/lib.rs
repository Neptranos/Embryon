//! Moteur de langage d'Embryon.
//!
//! Enveloppe mince autour de llama.cpp (crate `llama-cpp-2`) : chargement d'un
//! modèle GGUF sur la carte graphique, discussion au format du modèle (Gemma 4 ou Qwen4), mesure de
//! vitesse et application d'un adaptateur LoRA (« expert »).

pub mod chaleur;
mod chat;
mod doutes;
mod embed;
mod engine;
mod format;
mod outils_qwen;
pub mod panne;
mod placement;
mod predire;
mod rentable;
pub mod tools;
mod utf8;

pub use chat::{
    render_gemma4, ChatSession, ContextePlein, EtatSession, FinReflexion, GenStats, ImageInput,
    Role, Turn, Vision,
};
pub use doutes::doutes;
pub use embed::Embedder;
pub use engine::{
    noter_arrets, ram_libre, BenchResult, DeviceInfo, Engine, LoadOptions, Model, Palier,
    SessionOptions,
};
pub use format::Famille;
pub use llama_cpp_2::model::LlamaLoraAdapter;
pub use placement::{ExpertsRam, Poids, COUCHES_FRAIS, COUCHES_MAX, PLACE_ASSISTANT};
pub use tools::{ParamType, ToolCall, ToolParam, ToolSpec};
