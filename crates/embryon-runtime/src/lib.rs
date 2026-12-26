//! Logique d'Embryon partagée par la ligne de commande et l'interface.

pub mod agent;
pub mod apprentissage;
pub mod contexte;
pub mod docs;
pub mod evolution;
pub mod index;
pub mod outils;
pub mod outils_agent;
pub mod projets;
pub mod scelles;
pub mod souvenirs;
pub mod veille;

use embryon_core::ModelSpec;
use embryon_llm::{ExpertsRam, LoadOptions};

/// Options de chargement d'un modèle selon la configuration.
pub fn options_chargement(spec: &ModelSpec) -> LoadOptions {
    LoadOptions {
        n_gpu_layers: spec.n_gpu_layers,
        experts_ram: match (spec.moe_on_cpu, u32::try_from(spec.experts_ram)) {
            (true, _) => ExpertsRam::Toutes,
            (false, Ok(n)) => ExpertsRam::Couches(n),
            (false, Err(_)) => ExpertsRam::Auto,
        },
    }
}
