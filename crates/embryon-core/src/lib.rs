//! Noyau commun d'Embryon.
//!
//! Phase 1 : configuration et emplacements des données. Le coffre chiffré,
//! la mémoire et la charte arrivent en phase 2.

pub mod config;

pub use config::{Config, ModelSpec};

/// Nom affiché de l'IA.
pub const NAME: &str = "Embryon";

/// Invite système par défaut, en attendant la charte complète (phase 2).
pub const DEFAULT_SYSTEM_PROMPT: &str = "Tu es Embryon, une IA personnelle qui tourne \
entièrement en local sur le PC de son utilisateur. Tu réponds en français, avec \
honnêteté, loyauté et objectivité. Quand tu ne sais pas, tu le dis.";
