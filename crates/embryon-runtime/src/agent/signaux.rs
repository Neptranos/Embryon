//! Les signaux qui passent avant la file des demandes.

use super::*;

/// Les signaux qui passent avant la file des demandes : les messages de Jérémie ont
/// toujours la priorité sur le travail de fond.
#[derive(Default)]
pub(super) struct Signaux {
    /// Arrête au plus tôt le travail de fond (tâche, relecture, évolution).
    pub(super) arret: Arc<AtomicBool>,
    /// Arrête la réponse en cours.
    pub(super) stop: Arc<AtomicBool>,
    /// Demandes de l'utilisateur envoyées, puis reçues par l'agent.
    pub(super) envoyees: AtomicU64,
    pub(super) recues: AtomicU64,
    /// « Stop » vaut pour toutes les demandes envoyées jusqu'à celle-ci.
    pub(super) stop_jusqua: AtomicU64,
    /// Débuts de message envoyés et reçus : seul le dernier vaut d'être lu.
    pub(super) brouillons: AtomicU64,
    pub(super) brouillons_recus: AtomicU64,
}

impl Signaux {
    /// Demande de l'utilisateur, à servir avant tout travail de fond ?
    pub(super) fn prioritaire(req: &Request) -> bool {
        !matches!(
            req,
            Request::Stop
                | Request::Evoluer
                | Request::Journal { .. }
                | Request::Meta { .. }
                | Request::SetMeta { .. }
                | Request::Facteur { .. }
                | Request::CoupDOeil { .. }
                | Request::Brouillon { .. }
                | Request::Present
        )
    }

    /// Avant la mise en file.
    pub(super) fn envoi(&self, req: &Request) {
        if matches!(req, Request::Brouillon { .. }) {
            self.brouillons.fetch_add(1, Ordering::SeqCst);
        }
        if Self::prioritaire(req) {
            self.envoyees.fetch_add(1, Ordering::SeqCst);
            self.arret.store(true, Ordering::SeqCst);
            embryon_llm::chaleur::presser();
        }
        if matches!(req, Request::Stop | Request::Quit) {
            self.stop_jusqua
                .store(self.envoyees.load(Ordering::SeqCst), Ordering::SeqCst);
            self.stop.store(true, Ordering::SeqCst);
        }
    }

    /// À la réception. Rend vrai si cette demande a déjà été annulée par un « Stop », ou
    /// remplacée par un début de message plus complet.
    pub(super) fn recue(&self, req: &Request) -> bool {
        if matches!(req, Request::Brouillon { .. }) {
            let n = self.brouillons_recus.fetch_add(1, Ordering::SeqCst) + 1;
            return n < self.brouillons.load(Ordering::SeqCst);
        }
        if !Self::prioritaire(req) {
            return false;
        }
        let n = self.recues.fetch_add(1, Ordering::SeqCst) + 1;
        // Dans cet ordre : un « Stop » envoyé entre les deux n'est pas perdu.
        self.stop.store(false, Ordering::SeqCst);
        n <= self.stop_jusqua.load(Ordering::SeqCst)
    }

    /// Une demande de l'utilisateur attend-elle ?
    pub(super) fn en_attente(&self) -> bool {
        self.envoyees.load(Ordering::SeqCst) > self.recues.load(Ordering::SeqCst)
    }

    /// Avant un travail de fond : faux si l'utilisateur attend (ne pas commencer).
    pub(super) fn debut_fond(&self) -> bool {
        self.arret.store(false, Ordering::SeqCst);
        if self.en_attente() {
            self.arret.store(true, Ordering::SeqCst);
            return false;
        }
        embryon_llm::chaleur::detendre();
        // Une demande arrivée entre-temps attend quand même.
        if self.en_attente() {
            embryon_llm::chaleur::presser();
        }
        // Un « Stop » arrivé après la dernière réponse ne vise pas ce travail.
        self.stop.store(false, Ordering::SeqCst);
        true
    }
}
