//! Noyau commun d'Embryon.
//!
//! Configuration, emplacements des données et charte par défaut.

pub mod approbation;
pub mod config;

pub use approbation::{Approbations, Demande};
pub use config::{
    BrowserConfig, Config, EvolutionConfig, MemoryConfig, ModelSpec, PerceptionConfig, VoiceConfig,
};

/// Charte par défaut (copiée dans le coffre à sa création, modifiable ensuite).
pub const DEFAULT_CHARTER: &str = include_str!("../../../config/charte.md");

/// Nom affiché de l'IA.
pub const NAME: &str = "Embryon";

/// Invite système par défaut, en attendant la charte complète (phase 2).
pub const DEFAULT_SYSTEM_PROMPT: &str = "Tu es Embryon, une IA personnelle qui tourne \
entièrement en local sur le PC de son utilisateur. Tu réponds en français, avec \
honnêteté, loyauté et objectivité. Quand tu ne sais pas, tu le dis.";
