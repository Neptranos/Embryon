//! Validations demandées à Jérémie avant une action sensible (connexion, achat,
//! envoi de formulaire, capteur coupé…).
//!
//! Une action appelle [`Approbations::demander`], qui bloque jusqu'à la réponse
//! (ou jusqu'au délai, qui vaut un refus). L'interface est prévenue par le
//! rappel installé avec [`Approbations::set_notifier`], et répond avec
//! [`Approbations::repondre`].

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;

/// Une demande de validation.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Demande {
    /// Identifiant, à rendre dans la réponse.
    pub id: u64,
    /// Catégorie : `connexion`, `achat`, `formulaire`, `telechargement`, `capteur`…
    pub categorie: String,
    /// Ce qu'Embryon veut faire, en une phrase.
    pub titre: String,
    /// Détails (adresse, champ, bouton…).
    pub detail: String,
}

type Notifier = Arc<dyn Fn(&Demande) + Send + Sync>;

/// Registre des demandes en attente.
#[derive(Default)]
pub struct Approbations {
    next: AtomicU64,
    attente: Mutex<HashMap<u64, Sender<bool>>>,
    notifier: Mutex<Option<Notifier>>,
    fermees: Mutex<Option<Notifier>>,
}

impl Approbations {
    /// Registre vide (sans interface : toute demande est refusée tout de suite).
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Fonction appelée à chaque nouvelle demande.
    pub fn set_notifier(&self, f: impl Fn(&Demande) + Send + Sync + 'static) {
        *self.notifier.lock().expect("notifier") = Some(Arc::new(f));
    }

    /// Fonction appelée quand une demande est close (réponse ou délai dépassé).
    pub fn set_on_close(&self, f: impl Fn(&Demande) + Send + Sync + 'static) {
        *self.fermees.lock().expect("fermees") = Some(Arc::new(f));
    }

    /// Demande une validation et attend la réponse. Sans interface branchée, ou
    /// après `delai`, la réponse est « non ».
    pub fn demander(&self, categorie: &str, titre: &str, detail: &str, delai: Duration) -> bool {
        let notifier = self.notifier.lock().expect("notifier").clone();
        let Some(notifier) = notifier else {
            return false;
        };
        let id = self.next.fetch_add(1, Ordering::SeqCst) + 1;
        let demande = Demande {
            id,
            categorie: categorie.into(),
            titre: titre.into(),
            detail: detail.into(),
        };
        let (tx, rx) = channel();
        self.attente.lock().expect("attente").insert(id, tx);
        notifier(&demande);
        let ok = rx.recv_timeout(delai).unwrap_or(false);
        self.attente.lock().expect("attente").remove(&id);
        if let Some(f) = self.fermees.lock().expect("fermees").clone() {
            f(&demande);
        }
        ok
    }

    /// Réponse de Jérémie. Renvoie `false` si la demande n'existe plus.
    pub fn repondre(&self, id: u64, ok: bool) -> bool {
        match self.attente.lock().expect("attente").remove(&id) {
            Some(tx) => tx.send(ok).is_ok(),
            None => false,
        }
    }

    /// Nombre de demandes en attente.
    pub fn en_attente(&self) -> usize {
        self.attente.lock().expect("attente").len()
    }

    /// Refuse toutes les demandes en attente (fermeture).
    pub fn tout_refuser(&self) {
        for (_, tx) in self.attente.lock().expect("attente").drain() {
            let _ = tx.send(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sans_interface_c_est_non() {
        let a = Approbations::new();
        assert!(!a.demander("achat", "Payer", "", Duration::from_secs(5)));
    }

    #[test]
    fn reponse_et_delai() {
        let a = Approbations::new();
        let a2 = a.clone();
        a.set_notifier(move |d| {
            let a3 = a2.clone();
            let id = d.id;
            let ok = d.categorie == "connexion";
            std::thread::spawn(move || {
                a3.repondre(id, ok);
            });
        });
        assert!(a.demander("connexion", "Se connecter", "", Duration::from_secs(5)));
        assert!(!a.demander("achat", "Payer", "", Duration::from_secs(5)));
        let b = Approbations::new();
        b.set_notifier(|_| {});
        assert!(!b.demander("x", "y", "", Duration::from_millis(50)));
        assert_eq!(b.en_attente(), 0);
    }
}
