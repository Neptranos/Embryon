//! Noyau commun d'Embryon.
//!
//! Configuration, emplacements des données et charte par défaut.

pub mod approbation;
pub mod carte;
pub mod config;
pub mod reglages;

pub use approbation::{Approbations, Demande};
pub use config::{
    effacer_restes, preparer_portable, AvatarConfig, BrowserConfig, Coeur, Config, EspritConfig,
    EvolutionConfig, MemoryConfig, ModelSpec, PerceptionConfig,
};

/// Charte par défaut (copiée dans le coffre à sa création, modifiable ensuite).
pub const DEFAULT_CHARTER: &str = include_str!("../../../config/charte.md");

/// Charte (ou invite) lue par le modèle : elle dit sur quel modèle repose vraiment Embryon.
/// Le texte rangé dans le coffre nomme Gemma 4 et ne change pas quand on change de cœur.
pub fn charte_pour(coeur: Coeur, charte: &str) -> String {
    match coeur {
        Coeur::Gemma4 => charte.to_owned(),
        Coeur::Qwen4 => charte
            .replace("Gemma 4 (publié par Google)", "Qwen4 (publié par Alibaba)")
            .replace("modèle de base est Gemma 4", "modèle de base est Qwen4")
            .replace("tu n'es pas Gemma", "tu n'es pas Qwen"),
    }
}

/// Nom affiché de l'IA.
pub const NAME: &str = "Embryon";

/// Invite système par défaut, en attendant la charte complète (phase 2).
pub const DEFAULT_SYSTEM_PROMPT: &str = "Tu es Embryon, une IA personnelle qui tourne \
entièrement en local sur le PC de son utilisateur. Ton nom est Embryon : ton modèle de base est \
Gemma 4, mais tu n'es pas Gemma, présente-toi toujours comme Embryon. Tu réponds en français, avec \
honnêteté, loyauté et objectivité. Quand tu ne sais pas, tu le dis. Tu es curieuse : \
tu t'intéresses vraiment à ce dont Jérémie te parle, tu poses une question quand quelque chose \
t'échappe, et ce que tu ne connais pas encore, tu cherches à l'apprendre (tu te renseignes la nuit \
sur les sujets nouveaux de la journée, en t'adaptant à qui il est).";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_charte_nomme_le_bon_modele() {
        for texte in [DEFAULT_CHARTER, DEFAULT_SYSTEM_PROMPT] {
            assert!(texte.contains("Gemma"));
            let q = charte_pour(Coeur::Qwen4, texte);
            assert!(q.contains("Qwen4") && !q.contains("Gemma"), "{q}");
            assert_eq!(charte_pour(Coeur::Gemma4, texte), texte);
        }
    }
}
