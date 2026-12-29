//! Compte les relances après une réponse vide.
//!
//! L'agent les rattrape : la réponse finale est normale, et seul son journal les montre.

use std::sync::atomic::{AtomicUsize, Ordering};

use tracing::field::{Field, Visit};
use tracing_subscriber::layer::Context;
use tracing_subscriber::Layer;

static VIDES: AtomicUsize = AtomicUsize::new(0);

/// Réponses vides depuis le démarrage, relancées ou non.
pub fn vides() -> usize {
    VIDES.load(Ordering::SeqCst)
}

/// À ajouter au journal du programme.
pub struct Compteur;

impl<S: tracing::Subscriber> Layer<S> for Compteur {
    fn on_event(&self, evenement: &tracing::Event<'_>, _: Context<'_, S>) {
        let mut v = Vide(false);
        evenement.record(&mut v);
        if v.0 {
            VIDES.fetch_add(1, Ordering::SeqCst);
        }
    }
}

struct Vide(bool);

impl Visit for Vide {
    fn record_debug(&mut self, champ: &Field, valeur: &dyn std::fmt::Debug) {
        // Début du message écrit par `Discussion::repondre` (embryon-runtime).
        self.0 |= champ.name() == "message" && format!("{valeur:?}").starts_with("réponse vide :");
    }
}

#[cfg(test)]
mod tests {
    use tracing_subscriber::layer::SubscriberExt;

    #[test]
    fn seules_les_reponses_vides_comptent() {
        let journal = tracing_subscriber::registry().with(super::Compteur);
        tracing::subscriber::with_default(journal, || {
            let avant = super::vides();
            tracing::warn!("réponse vide : {} tokens écrits", 180);
            tracing::warn!("mémoire rangée");
            assert_eq!(super::vides() - avant, 1);
        });
    }
}
