//! Interrupteurs et voyants des capteurs.

use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

/// Un capteur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capteur {
    /// Ce qui est affiché à l'écran.
    Ecran,
    /// La webcam.
    Camera,
    /// Le micro (écoute du mot d'éveil, conversation vocale).
    Micro,
    /// Appareils branchés (USB, audio, écrans).
    Accessoires,
    /// Les applications ouvertes : les lire et y agir (souris et clavier compris).
    Applications,
}

impl Capteur {
    /// Tous les capteurs, dans l'ordre d'affichage.
    pub const TOUS: [Capteur; 5] = [
        Capteur::Micro,
        Capteur::Ecran,
        Capteur::Camera,
        Capteur::Accessoires,
        Capteur::Applications,
    ];

    /// Nom affiché.
    pub fn nom(self) -> &'static str {
        match self {
            Capteur::Ecran => "écran",
            Capteur::Camera => "caméra",
            Capteur::Micro => "micro",
            Capteur::Accessoires => "accessoires",
            Capteur::Applications => "applications",
        }
    }

    /// Allumé au démarrage ? Le micro (mot d'éveil), et les applications : Jérémie veut
    /// qu'elle les connaisse et y agisse sans l'accorder chaque fois (26/12).
    pub fn allume_par_defaut(self) -> bool {
        matches!(self, Capteur::Micro | Capteur::Applications)
    }
}

/// État d'un capteur, pour le voyant.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EtatCapteur {
    /// Lequel.
    pub capteur: Capteur,
    /// Interrupteur : Embryon a le droit de s'en servir.
    pub allume: bool,
    /// En train de servir (le voyant clignote).
    pub en_cours: bool,
    /// Dernière utilisation (heure locale, « 14:32:05 »).
    pub dernier_usage: Option<String>,
}

type Notifier = Arc<dyn Fn(&[EtatCapteur]) + Send + Sync>;

/// Les interrupteurs, partagés entre l'agent et l'interface.
pub struct Capteurs {
    etats: Mutex<Vec<EtatCapteur>>,
    notifier: Mutex<Option<Notifier>>,
}

impl Default for Capteurs {
    fn default() -> Self {
        Self {
            etats: Mutex::new(
                Capteur::TOUS
                    .iter()
                    .map(|&c| EtatCapteur {
                        capteur: c,
                        allume: c.allume_par_defaut(),
                        en_cours: false,
                        dernier_usage: None,
                    })
                    .collect(),
            ),
            notifier: Mutex::new(None),
        }
    }
}

/// Voyant allumé tant que cette valeur vit (capteur en cours d'utilisation).
pub struct Usage {
    capteurs: Arc<Capteurs>,
    capteur: Capteur,
}

impl Drop for Usage {
    fn drop(&mut self) {
        self.capteurs.modifier(self.capteur, |e| e.en_cours = false);
    }
}

impl Capteurs {
    /// Interrupteurs dans leur position par défaut.
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Fonction appelée à chaque changement (pour les voyants de l'interface).
    pub fn set_notifier(&self, f: impl Fn(&[EtatCapteur]) + Send + Sync + 'static) {
        *self.notifier.lock().expect("notifier") = Some(Arc::new(f));
    }

    /// État de tous les capteurs.
    pub fn etats(&self) -> Vec<EtatCapteur> {
        self.etats.lock().expect("etats").clone()
    }

    /// Interrupteur d'un capteur.
    pub fn est_allume(&self, c: Capteur) -> bool {
        self.etats
            .lock()
            .expect("etats")
            .iter()
            .any(|e| e.capteur == c && e.allume)
    }

    fn modifier(&self, c: Capteur, f: impl FnOnce(&mut EtatCapteur)) {
        let snapshot = {
            let mut etats = self.etats.lock().expect("etats");
            if let Some(e) = etats.iter_mut().find(|e| e.capteur == c) {
                f(e);
            }
            etats.clone()
        };
        let notifier = self.notifier.lock().expect("notifier").clone();
        if let Some(n) = notifier {
            n(&snapshot);
        }
    }

    /// Allume ou coupe un capteur.
    pub fn basculer(&self, c: Capteur, allume: bool) {
        self.modifier(c, |e| e.allume = allume);
    }

    /// Marque le capteur « en cours » (voyant) tant que la valeur rendue vit.
    /// Refuse si l'interrupteur est coupé.
    pub fn utiliser(self: &Arc<Self>, c: Capteur) -> anyhow::Result<Usage> {
        if !self.est_allume(c) {
            anyhow::bail!("le capteur {} est coupé", c.nom());
        }
        Ok(self.utiliser_ponctuel(c))
    }

    /// Utilisation ponctuelle demandée ou validée par Jérémie : allume le voyant
    /// sans toucher à l'interrupteur.
    pub fn utiliser_ponctuel(self: &Arc<Self>, c: Capteur) -> Usage {
        let heure = chrono_like_now();
        self.modifier(c, |e| {
            e.en_cours = true;
            e.dernier_usage = Some(heure);
        });
        Usage {
            capteurs: self.clone(),
            capteur: c,
        }
    }
}

fn chrono_like_now() -> String {
    chrono::Local::now().format("%H:%M:%S").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defauts_et_voyant() {
        let c = Capteurs::new();
        assert!(c.est_allume(Capteur::Micro));
        assert!(c.est_allume(Capteur::Applications));
        assert!(!c.est_allume(Capteur::Ecran));
        assert!(!c.est_allume(Capteur::Camera));
        assert!(!c.est_allume(Capteur::Accessoires));
        assert!(c.utiliser(Capteur::Ecran).is_err());

        let vus = Arc::new(Mutex::new(Vec::new()));
        let v2 = vus.clone();
        c.set_notifier(move |e| v2.lock().unwrap().push(e.to_vec()));
        c.basculer(Capteur::Ecran, true);
        {
            let _u = c.utiliser(Capteur::Ecran).unwrap();
            let e = c.etats();
            let ecran = e.iter().find(|x| x.capteur == Capteur::Ecran).unwrap();
            assert!(ecran.en_cours);
            assert!(ecran.dernier_usage.is_some());
        }
        let e = c.etats();
        assert!(
            !e.iter()
                .find(|x| x.capteur == Capteur::Ecran)
                .unwrap()
                .en_cours
        );
        // basculer + début + fin d'usage
        assert_eq!(vus.lock().unwrap().len(), 3);
    }
}
