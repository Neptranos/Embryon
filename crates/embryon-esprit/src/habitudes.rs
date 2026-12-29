//! Ses habitudes à lui, la nouveauté, l'anticipation : de simples comptes, sans le modèle.
//!
//! L'application lui signale des événements (le PC démarre, une application s'ouvre, un
//! dossier, un site…) ; fenêtres privées et textes tapés sont retirés **avant**. Elle compte
//! ce qui suit chaque déclencheur (le démarrage, l'action d'avant, le moment de la journée) et
//! en tire des habitudes qu'elle sait expliquer (« tu ouvres X 9 fois sur 10 au démarrage,
//! depuis 6 jours »). Une habitude qui change s'oublie d'elle-même.
//!
//! Tact : elle **propose** d'abord ; elle n'agit seule que si Jérémie l'a accepté (une fois
//! pour toutes, pour cette habitude) ; un refus la fait taire. Tout est visible et effaçable.

use std::collections::BTreeMap;

use chrono::{DateTime, Datelike, Duration, FixedOffset, Timelike};
use serde::{Deserialize, Serialize};

/// Clé coffre (préfixe `habitudes_` commun aux carnets d'habitudes).
pub const META: &str = "habitudes_routines";
/// Part des occasions où il le fait, pour parler d'habitude.
pub const CONFIANCE: f64 = 0.7;
/// Jours différents où il l'a fait, au moins.
pub const JOURS_MIN: usize = 3;
/// En dessous, après assez d'occasions, l'habitude est oubliée.
pub const OUBLI: f64 = 0.4;
/// Délai pour qu'une action « suive » le démarrage ou l'action d'avant (minutes).
pub const SUITE_MIN: i64 = 10;
/// Habitudes gardées au plus.
pub const MAX: usize = 300;

/// Ce qui déclenche.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Declencheur {
    /// Le PC (ou Embryon) vient de démarrer.
    Demarrage,
    /// Juste après cette action.
    Apres(String),
    /// À ce moment : tranche de deux heures, semaine ou week-end.
    Moment { tranche: u32, week_end: bool },
}

impl Declencheur {
    fn texte(&self) -> String {
        match self {
            Declencheur::Demarrage => "au démarrage".into(),
            Declencheur::Apres(a) => format!("juste après « {a} »"),
            Declencheur::Moment { tranche, week_end } => format!(
                "entre {}h et {}h{}",
                tranche * 2,
                tranche * 2 + 2,
                if *week_end {
                    " le week-end"
                } else {
                    " en semaine"
                }
            ),
        }
    }
}

/// Où en est l'habitude avec Jérémie.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Accord {
    /// Pas encore proposée.
    #[default]
    Aucun,
    /// Proposée, sans réponse.
    Propose,
    /// Il a dit oui : elle peut le faire seule.
    Accepte,
    /// Il a dit non : elle se tait.
    Refuse,
}

/// Une habitude observée.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Habitude {
    pub declencheur: Declencheur,
    /// L'action (genre:objet, ex. `application:Firefox`).
    pub action: String,
    /// Occasions (déclencheur vu) et fois où l'action a suivi.
    pub occasions: u32,
    pub fois: u32,
    /// Jours (AAAA-MM-JJ) où elle a suivi, les plus récents.
    pub jours: Vec<String>,
    pub accord: Accord,
}

impl Habitude {
    pub fn confiance(&self) -> f64 {
        if self.occasions == 0 {
            0.0
        } else {
            self.fois as f64 / self.occasions as f64
        }
    }

    pub fn etablie(&self) -> bool {
        self.confiance() >= CONFIANCE && self.jours.len() >= JOURS_MIN
    }

    /// Pourquoi, en une phrase.
    pub fn pourquoi(&self) -> String {
        format!(
            "tu fais « {} » {} {} fois sur {}, sur {} jours",
            self.action,
            self.declencheur.texte(),
            self.fois,
            self.occasions,
            self.jours.len()
        )
    }
}

/// Que faire d'une habitude maintenant.
#[derive(Debug, Clone, PartialEq)]
pub enum Suggestion {
    /// Lui proposer (première fois).
    Proposer { action: String, pourquoi: String },
    /// Le faire seule (il a accepté), en disant pourquoi.
    Agir { action: String, pourquoi: String },
}

/// Ce qu'un événement lui a appris.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Vu {
    /// Jamais vu auparavant.
    pub nouveau: bool,
    /// Habitudes oubliées, avec pourquoi.
    pub oubliees: Vec<String>,
}

/// Le carnet.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Routines {
    pub habitudes: Vec<Habitude>,
    /// Actions déjà vues (pour la nouveauté), avec leur nombre.
    #[serde(default)]
    pub connues: BTreeMap<String, u32>,
    #[serde(default)]
    demarrage: Option<DateTime<FixedOffset>>,
    #[serde(default)]
    precedent: Option<(String, DateTime<FixedOffset>)>,
    /// Actions déjà faites après le déclencheur courant (une occasion ne compte qu'une fois).
    #[serde(default)]
    suivies: Vec<(Declencheur, String)>,
}

fn moment(q: DateTime<FixedOffset>) -> Declencheur {
    Declencheur::Moment {
        tranche: q.hour() / 2,
        week_end: q.weekday().number_from_monday() >= 6,
    }
}

impl Routines {
    /// Déclencheurs actifs à cet instant.
    fn declencheurs(&self, q: DateTime<FixedOffset>) -> Vec<Declencheur> {
        let mut v = vec![moment(q)];
        if self
            .demarrage
            .is_some_and(|d| q - d <= Duration::minutes(SUITE_MIN))
        {
            v.push(Declencheur::Demarrage);
        }
        if let Some((a, t)) = &self.precedent {
            if q - *t <= Duration::minutes(SUITE_MIN) {
                v.push(Declencheur::Apres(a.clone()));
            }
        }
        v
    }

    /// Le PC ou Embryon démarre : une occasion pour chaque habitude « au démarrage ».
    pub fn demarre(&mut self, q: DateTime<FixedOffset>) -> Vec<String> {
        self.demarrage = Some(q);
        self.precedent = None;
        self.suivies.clear();
        let m = moment(q);
        let mut o = self.occasion(&Declencheur::Demarrage);
        o.extend(self.occasion(&m));
        self.suivies.push((m, String::new()));
        o
    }

    fn occasion(&mut self, d: &Declencheur) -> Vec<String> {
        let mut oubliees = Vec::new();
        for h in self.habitudes.iter_mut().filter(|h| &h.declencheur == d) {
            h.occasions += 1;
        }
        self.habitudes.retain(|h| {
            let garde = !(h.occasions >= 6 && h.jours.len() >= JOURS_MIN && h.confiance() < OUBLI);
            if !garde {
                oubliees.push(format!(
                    "j'oublie « {} » {} : tu ne le fais plus ({} fois sur {})",
                    h.action,
                    h.declencheur.texte(),
                    h.fois,
                    h.occasions
                ));
            }
            garde
        });
        oubliees
    }

    /// Une action de Jérémie (déjà filtrée : rien de privé, aucun texte tapé).
    pub fn action(&mut self, action: &str, q: DateTime<FixedOffset>) -> Vu {
        let action = crate::facteurs::couper(action.trim(), 80);
        let mut vu = Vu {
            nouveau: !self.connues.contains_key(&action),
            ..Vu::default()
        };
        *self.connues.entry(action.clone()).or_default() += 1;
        let jour = q.format("%Y-%m-%d").to_string();
        // Nouvelle tranche horaire : nouvelle occasion pour les habitudes de ce moment.
        let m = moment(q);
        if !self.suivies.iter().any(|(d, _)| *d == m) {
            vu.oubliees.extend(self.occasion(&m));
            self.suivies.push((m, String::new()));
        }
        for d in self.declencheurs(q) {
            if self.suivies.iter().any(|(x, a)| *x == d && *a == action) {
                continue;
            }
            self.suivies.push((d.clone(), action.clone()));
            match self
                .habitudes
                .iter_mut()
                .find(|h| h.declencheur == d && h.action == action)
            {
                Some(h) => {
                    h.fois = (h.fois + 1).min(h.occasions.max(1));
                    if h.jours.last() != Some(&jour) {
                        h.jours.push(jour.clone());
                        if h.jours.len() > 30 {
                            h.jours.remove(0);
                        }
                    }
                }
                None => self.habitudes.push(Habitude {
                    declencheur: d,
                    action: action.clone(),
                    occasions: 1,
                    fois: 1,
                    jours: vec![jour.clone()],
                    accord: Accord::Aucun,
                }),
            }
        }
        // L'action devient le déclencheur suivant.
        self.precedent = Some((action.clone(), q));
        let d = Declencheur::Apres(action);
        self.suivies.retain(|(x, _)| *x != d);
        vu.oubliees.extend(self.occasion(&d));
        if self.habitudes.len() > MAX {
            self.habitudes.sort_by_key(|h| std::cmp::Reverse(h.fois));
            self.habitudes.truncate(MAX);
        }
        vu
    }

    /// Ce qu'elle peut anticiper maintenant (habitudes établies, pas encore faites).
    pub fn prevoir(&self, q: DateTime<FixedOffset>) -> Vec<Suggestion> {
        let actifs = self.declencheurs(q);
        let mut v: Vec<&Habitude> = self
            .habitudes
            .iter()
            .filter(|h| actifs.contains(&h.declencheur) && h.etablie())
            .filter(|h| {
                !self
                    .suivies
                    .iter()
                    .any(|(d, a)| *d == h.declencheur && *a == h.action)
            })
            .filter(|h| matches!(h.accord, Accord::Aucun | Accord::Accepte))
            .collect();
        // Le plus sûr d'abord ; à égalité, le déclencheur le plus précis (démarrage, suite).
        let precis = |h: &Habitude| !matches!(h.declencheur, Declencheur::Moment { .. });
        v.sort_by(|a, b| {
            b.confiance()
                .total_cmp(&a.confiance())
                .then(precis(b).cmp(&precis(a)))
        });
        v.dedup_by(|a, b| a.action == b.action);
        v.into_iter()
            .map(|h| {
                let (action, pourquoi) = (h.action.clone(), h.pourquoi());
                if h.accord == Accord::Accepte {
                    Suggestion::Agir { action, pourquoi }
                } else {
                    Suggestion::Proposer { action, pourquoi }
                }
            })
            .collect()
    }

    /// Réponse de Jérémie à une proposition (ou à une action faite seule).
    pub fn repondre(&mut self, action: &str, oui: bool) {
        for h in self
            .habitudes
            .iter_mut()
            .filter(|h| h.action == action && h.etablie())
        {
            h.accord = if oui { Accord::Accepte } else { Accord::Refuse };
        }
    }

    pub fn propose(&mut self, action: &str) {
        for h in self
            .habitudes
            .iter_mut()
            .filter(|h| h.action == action && h.accord == Accord::Aucun)
        {
            h.accord = Accord::Propose;
        }
    }

    /// Ce qu'elle sait de ses habitudes (pour les lui montrer).
    pub fn liste(&self) -> Vec<String> {
        self.habitudes
            .iter()
            .filter(|h| h.etablie())
            .map(Habitude::pourquoi)
            .collect()
    }

    /// Efface une habitude (ou tout ce qui concerne une action).
    pub fn effacer(&mut self, action: &str) {
        self.habitudes.retain(|h| h.action != action);
        self.connues.remove(action);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jour(j: u32, h: u32, m: u32) -> DateTime<FixedOffset> {
        // Du lundi 7 au vendredi 11 décembre 2026, puis plus.
        DateTime::parse_from_rfc3339(&format!("2026-12-{j:02}T{h:02}:{m:02}:00+01:00")).unwrap()
    }

    #[test]
    fn appli_du_demarrage_proposee_puis_faite_seule() {
        let mut r = Routines::default();
        for j in 7..=10 {
            r.demarre(jour(j, 8, 0));
            assert_eq!(
                r.action("application:Firefox", jour(j, 8, 2)).nouveau,
                j == 7
            );
            r.action("application:Discord", jour(j, 8, 30));
        }
        r.demarre(jour(11, 8, 0));
        let s = r.prevoir(jour(11, 8, 1));
        let p = s.iter().find_map(|s| match s {
            Suggestion::Proposer { action, pourquoi } if action == "application:Firefox" => {
                Some(pourquoi)
            }
            _ => None,
        });
        let p = p.expect("proposée");
        assert!(p.contains("au démarrage") && p.contains("4 jours"), "{p}");
        r.propose("application:Firefox");
        r.repondre("application:Firefox", true);
        r.action("application:Firefox", jour(11, 8, 2));
        r.demarre(jour(12, 8, 0));
        assert!(r.prevoir(jour(12, 8, 1)).iter().any(
            |s| matches!(s, Suggestion::Agir { action, .. } if action == "application:Firefox")
        ));
        // Déjà fait : plus rien à anticiper pour elle.
        r.action("application:Firefox", jour(12, 8, 2));
        assert!(!r.prevoir(jour(12, 8, 3)).iter().any(
            |s| matches!(s, Suggestion::Agir { action, .. } if action == "application:Firefox")
        ));
    }

    #[test]
    fn refus_et_oubli() {
        let mut r = Routines::default();
        for j in 7..=10 {
            r.demarre(jour(j, 8, 0));
            r.action("application:Tableur", jour(j, 8, 1));
        }
        r.repondre("application:Tableur", false);
        r.demarre(jour(11, 8, 0));
        assert!(r.prevoir(jour(11, 8, 1)).iter().all(|s| !matches!(s,
            Suggestion::Proposer { action, .. } | Suggestion::Agir { action, .. } if action == "application:Tableur")));
        // Il ne le fait plus : l'habitude s'oublie.
        let mut oubli = Vec::new();
        for j in 12..=20 {
            oubli.extend(r.demarre(jour(j, 8, 0)));
        }
        assert!(oubli.iter().any(|o| o.contains("Tableur")), "{oubli:?}");
        assert!(r.liste().iter().all(|l| !l.contains("Tableur")));
    }

    #[test]
    fn suite_d_actions_et_effacement() {
        let mut r = Routines::default();
        for j in 7..=10 {
            r.action("dossier:Photos", jour(j, 20, 0));
            r.action("application:Retouche", jour(j, 20, 3));
        }
        r.action("dossier:Photos", jour(11, 20, 0));
        assert!(r.prevoir(jour(11, 20, 1)).iter().any(|s| matches!(s,
            Suggestion::Proposer { action, pourquoi } if action == "application:Retouche" && pourquoi.contains("juste après"))));
        r.effacer("application:Retouche");
        assert!(r.liste().iter().all(|l| !l.contains("Retouche")));
    }
}
