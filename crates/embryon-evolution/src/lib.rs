//! Évolution autonome d'Embryon (phase 5).
//!
//! Pendant les temps morts, Embryon **crée, affine, fusionne et retire** ses experts
//! (adaptateurs LoRA entraînés avec QVAC Fabric en Vulkan), sans jamais apprendre autre
//! chose que du **vérifié**, et en ne gardant une nouvelle version que si elle bat
//! l'ancienne au banc de tests.
//!
//! - [`exemple`] : exemples d'entraînement et ce qui les vérifie ;
//! - [`registre`] : experts, versions, scores, journal des décisions ;
//! - [`aiguilleur`] : quel expert activer pour un message ;
//! - [`code`] : exercices de programmation (MBPP, HumanEval) jugés par exécution ;
//! - [`rust`] : Rust compilé en WebAssembly et exécuté dans le bac à sable ;
//! - [`langages`] : apprendre seule un nouveau langage (recette, accord de Jérémie, essais) ;
//! - [`comprehension`] : lire du code (prédire la sortie) et retrouver un bug dans un long fichier ;
//! - [`pratique`] : s'exercer et garder ses solutions qui passent les tests ;
//! - [`experience`] : juger les réponses non notées d'après la suite de l'échange ;
//! - [`veille`] : se renseigner la nuit sur les sujets nouveaux du jour (curiosité) ;
//! - [`charte`] : proposer soi-même des changements à sa charte (banc, accord, retour arrière) ;
//! - [`taches`] : tâches de fond et veilles régulières confiées par Jérémie ;
//! - [`tri`] : la mémoire du jour → faits (mémoire) ou savoir-faire (exemples) ;
//! - [`entrainement`] : lancer Fabric, avec anti-oubli (anciens exemples + rappels) ;
//! - [`banc`] : mesurer avant / après et décider ;
//! - [`nuit`] : le plan des temps morts ;
//! - [`modele_base`] : quand proposer un meilleur modèle de base.
//!
//! Ce crate ne dépend pas de llama.cpp : le modèle lui est fourni à travers
//! [`Generateur`], ce qui permet de tout tester sans modèle.

pub mod aiguilleur;
pub mod banc;
pub mod charte;
pub mod code;
pub mod compilation;
pub mod comprehension;
pub mod concours;
pub mod decontamination;
pub mod donnees;
pub mod entrainement;
pub mod exemple;
pub mod experience;
pub mod langages;
pub mod modele_base;
pub mod nuit;
pub mod objectifs;
pub mod pratique;
pub mod registre;
pub mod rust;
pub mod sans_censure;
pub mod sources;
pub mod taches;
pub mod tri;
pub mod veille;

use anyhow::Result;

pub use exemple::{Exemple, Message, Verification};
pub use registre::{Expert, Registre, Statut, Version};

/// Un modèle (avec ou sans expert actif) vu par l'évolution.
pub trait Generateur {
    /// Répond au dernier message (`messages` alterne user / assistant et finit par user).
    fn repondre(
        &mut self,
        systeme: &str,
        messages: &[Message],
        temperature: f32,
        max_tokens: usize,
    ) -> Result<String>;

    /// Perte moyenne par token (log-vraisemblance négative) de la **dernière** réponse
    /// (`assistant`) de `messages`, sachant ce qui précède.
    fn perte(&mut self, messages: &[Message]) -> Result<f64>;
}

/// Premier objet JSON équilibré d'une réponse du modèle (texte ou ``` autour, sur plusieurs
/// lignes).
pub fn objet_json(texte: &str) -> Option<&str> {
    let debut = texte.find('{')?;
    let (mut prof, mut chaine, mut echap) = (0usize, false, false);
    for (i, c) in texte[debut..].char_indices() {
        if chaine {
            match c {
                _ if echap => echap = false,
                '\\' => echap = true,
                '"' => chaine = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => chaine = true,
            '{' => prof += 1,
            '}' => {
                prof -= 1;
                if prof == 0 {
                    return Some(&texte[debut..debut + i + 1]);
                }
            }
            _ => {}
        }
    }
    None
}
