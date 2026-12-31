//! Logique d'Embryon partagée par la ligne de commande et l'interface.

pub mod agent;
mod apercu;
pub mod apprentissage;
pub mod barriere;
pub mod contexte;
pub mod docs;
pub mod esprit;
pub mod evolution;
pub mod illustrations;
pub mod index;
pub mod monde;
pub mod naissance;
pub mod notes;
pub mod objectifs;
pub mod octets;
pub mod outils;
pub mod outils_agent;
pub mod preparation;
pub mod projets;
pub mod reflexion;
pub mod scan;
pub mod scelles;
pub mod souvenirs;
pub mod veille;

use embryon_core::ModelSpec;
use embryon_llm::{ExpertsRam, LoadOptions};

/// Options de chargement d'un modèle selon la configuration.
pub fn options_chargement(spec: &ModelSpec) -> LoadOptions {
    LoadOptions {
        n_gpu_layers: spec.n_gpu_layers,
        experts_ram: match (spec.moe_on_cpu, spec.moe_couches_ram) {
            (true, _) => ExpertsRam::Toutes,
            (false, Some(n)) => ExpertsRam::Couches(n),
            (false, None) => ExpertsRam::Auto,
        },
        sur_disque: false,
    }
}
