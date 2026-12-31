//! Logique de conversation, indépendante de l'audio (testable) : veille,
//! réveil, demandes, mise en veille, voix étrangères.

use crate::text::{find_phrase, is_sleep_request, is_stop_request};

/// À qui appartient la voix entendue.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Speaker {
    /// L'utilisateur (empreinte vocale reconnue).
    Owner,
    /// Une autre voix (ou Embryon elle-même dans le haut-parleur).
    Stranger,
    /// Pas d'empreinte enregistrée : on ne peut pas savoir.
    Unknown,
}

/// Décision prise pour un extrait de parole.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Rien à faire.
    Ignore,
    /// Voix étrangère ignorée.
    Stranger,
    /// Réveil ; `request` = ce qui a été dit après la phrase de réveil.
    Wake { request: Option<String> },
    /// Demande de l'utilisateur (éveillée).
    Request(String),
    /// « Stop », « attends »… : se taire, sans rien demander d'autre.
    Stop,
    /// Retour en veille demandé.
    Sleep,
}

/// Quand sa dernière demande est partie.
#[derive(Debug, Clone, Copy, Default)]
pub struct Tour {
    demande: Option<f64>,
}

impl Tour {
    /// La parole et la coupure qu'elle a causée arrivent dans un ordre ou dans l'autre : une
    /// coupure 40 ms après la demande annulait celle-ci (30/12). Aucune réponse n'a pu commencer
    /// en si peu de temps : ce qu'il coupe est ce qu'elle disait avant.
    const RETARD_S: f64 = 0.3;

    pub fn demande(&mut self, now: f64) {
        self.demande = Some(now);
    }

    pub fn coupure_en_retard(&self, now: f64) -> bool {
        self.demande.is_some_and(|t| now - t < Self::RETARD_S)
    }
}

/// État de la conversation.
#[derive(Debug, Clone)]
pub struct Dialogue {
    wake_phrase: String,
    wake_threshold: f32,
    idle_timeout_s: f64,
    awake: bool,
    last_activity: f64,
}

impl Dialogue {
    pub fn new(wake_phrase: &str, wake_threshold: f32, idle_timeout_s: f32) -> Self {
        Self {
            wake_phrase: wake_phrase.to_string(),
            wake_threshold,
            idle_timeout_s: idle_timeout_s as f64,
            awake: false,
            last_activity: 0.0,
        }
    }

    pub fn is_awake(&self) -> bool {
        self.awake
    }

    /// Réveil forcé (bouton, raccourci) ou mise en veille.
    pub fn set_awake(&mut self, awake: bool, now: f64) {
        self.awake = awake;
        self.last_activity = now;
    }

    /// Note une activité (fin de réponse, etc.) : repousse la mise en veille.
    pub fn touch(&mut self, now: f64) {
        self.last_activity = now;
    }

    /// Un extrait de parole complet a été transcrit.
    /// `pendant_lecture` : entendu pendant qu'elle parlait, sans que ce soit quelqu'un
    /// à coup sûr (voir [`crate::coupure`]).
    pub fn on_speech(
        &mut self,
        text: &str,
        speaker: Speaker,
        pendant_lecture: bool,
        now: f64,
    ) -> Outcome {
        if speaker == Speaker::Stranger {
            return Outcome::Stranger;
        }
        let text = text.trim();
        if text.is_empty() {
            return Outcome::Ignore;
        }
        let wake = find_phrase(text, &self.wake_phrase, self.wake_threshold);
        if !self.awake {
            return match wake {
                Some(m) => {
                    self.set_awake(true, now);
                    Outcome::Wake {
                        request: (!m.rest.is_empty()).then_some(m.rest),
                    }
                }
                None => Outcome::Ignore,
            };
        }
        // Éveillée. Sans empreinte, pendant qu'elle parle, ce qu'on entend
        // peut être sa propre voix dans le haut-parleur : on l'ignore.
        if pendant_lecture && speaker == Speaker::Unknown {
            return Outcome::Ignore;
        }
        self.last_activity = now;
        if is_stop_request(text) {
            return Outcome::Stop;
        }
        if is_sleep_request(text) {
            self.awake = false;
            return Outcome::Sleep;
        }
        match wake {
            Some(m) if m.rest.is_empty() => Outcome::Wake { request: None },
            Some(m) => Outcome::Request(m.rest),
            None => Outcome::Request(text.to_string()),
        }
    }

    /// À appeler régulièrement : vrai si elle doit se rendormir (inactivité).
    pub fn tick(&mut self, turn_active: bool, now: f64) -> bool {
        // Le temps où elle réfléchit ou parle ne compte pas.
        if turn_active {
            self.last_activity = now;
        }
        if self.awake && !turn_active && now - self.last_activity > self.idle_timeout_s {
            self.awake = false;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn une_coupure_ne_vise_pas_la_demande_qui_l_a_causee() {
        let mut t = Tour::default();
        // La coupure d'abord, la demande ensuite : une vraie coupure.
        assert!(!t.coupure_en_retard(10.0));
        t.demande(10.02);
        // La demande d'abord : la coupure en retard ne l'annule pas.
        assert!(t.coupure_en_retard(10.07));
        // Plus tard, il coupe la réponse à cette demande.
        assert!(!t.coupure_en_retard(11.0));
    }

    fn d() -> Dialogue {
        Dialogue::new("Réveille-toi Embryon", 0.75, 60.0)
    }

    #[test]
    fn reveil_puis_demande_puis_veille() {
        let mut d = d();
        assert_eq!(
            d.on_speech("Bonjour.", Speaker::Owner, false, 0.0),
            Outcome::Ignore
        );
        assert_eq!(
            d.on_speech("Réveille-toi Embryon.", Speaker::Owner, false, 1.0),
            Outcome::Wake { request: None }
        );
        assert_eq!(
            d.on_speech("Quelle heure est-il ?", Speaker::Owner, false, 2.0),
            Outcome::Request("Quelle heure est-il ?".into())
        );
        assert_eq!(
            d.on_speech("Dors.", Speaker::Owner, false, 3.0),
            Outcome::Sleep
        );
        assert!(!d.is_awake());
    }

    #[test]
    fn reveil_avec_demande() {
        let mut d = d();
        assert_eq!(
            d.on_speech(
                "Réveille-toi Embryon, lis-moi mes rappels.",
                Speaker::Owner,
                false,
                0.0
            ),
            Outcome::Wake {
                request: Some("lis-moi mes rappels.".into())
            }
        );
    }

    #[test]
    fn voix_etrangere_ignoree() {
        let mut d = d();
        assert_eq!(
            d.on_speech("Réveille-toi Embryon.", Speaker::Stranger, false, 0.0),
            Outcome::Stranger
        );
        assert!(!d.is_awake());
    }

    #[test]
    fn echo_sans_empreinte_ignore() {
        let mut d = d();
        d.set_awake(true, 0.0);
        assert_eq!(
            d.on_speech("Je suis Embryon.", Speaker::Unknown, true, 1.0),
            Outcome::Ignore
        );
        assert_eq!(
            d.on_speech("Merci.", Speaker::Unknown, false, 2.0),
            Outcome::Request("Merci.".into())
        );
    }

    #[test]
    fn se_taire_n_est_pas_une_demande() {
        let mut d = d();
        d.set_awake(true, 0.0);
        assert_eq!(
            d.on_speech("Stop !", Speaker::Unknown, false, 1.0),
            Outcome::Stop
        );
        assert!(d.is_awake());
    }

    #[test]
    fn rendormie_apres_inactivite() {
        let mut d = d();
        d.set_awake(true, 0.0);
        assert!(!d.tick(false, 30.0));
        assert!(!d.tick(true, 100.0), "pas pendant qu'elle parle");
        assert!(
            !d.tick(false, 150.0),
            "le délai repart de la fin de sa réponse"
        );
        assert!(d.tick(false, 161.0));
        assert!(!d.is_awake());
    }
}
