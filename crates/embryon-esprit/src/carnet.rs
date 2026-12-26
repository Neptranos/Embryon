//! Carnet commun de ce qu'Embryon a fait d'elle-même et de ce que Jérémie en a pensé.
//!
//! L'avatar tient ses propres carnets (lumière, gestes) : voir `corps`. Le carnet résumé entre dans chaque choix d'état d'esprit ; la nuit, il est
//! compacté en quelques leçons écrites par Embryon.

use chrono::{DateTime, Duration, FixedOffset};
use serde::{Deserialize, Serialize};

use crate::facteurs::couper;

/// Délai pendant lequel une réaction de Jérémie se rapporte à une initiative.
pub const DELAI_AVIS_MIN: i64 = 20;
/// Essais gardés.
pub const ESSAIS_MAX: usize = 200;
/// Leçons gardées.
pub const LECONS_MAX: usize = 12;
/// Intervalle par défaut entre deux initiatives spontanées (minutes).
pub const INTERVALLE_DEFAUT: i64 = 60;

/// Réaction de Jérémie à une initiative.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Avis {
    /// 👍 ou remerciement.
    Aime,
    /// 👎 ou agacement.
    NAimePas,
    /// Il a répondu, sans avis net.
    Repondu,
    /// Rien dans le délai.
    Ignore,
    /// « Arrête » : vaut tout de suite, leçon forte.
    Arrete,
}

impl Avis {
    /// En clair, pour l'invite.
    pub fn texte(self) -> &'static str {
        match self {
            Avis::Aime => "a aimé",
            Avis::NAimePas => "n'a pas aimé",
            Avis::Repondu => "a répondu",
            Avis::Ignore => "a ignoré",
            Avis::Arrete => "a demandé d'arrêter",
        }
    }
}

/// Une initiative ou un changement visible.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Essai {
    /// Numéro.
    pub id: u64,
    /// Quand.
    pub quand: DateTime<FixedOffset>,
    /// Ce qu'elle a fait (« a proposé une fiche de veille sur… », « lumière plus douce »).
    pub action: String,
    /// Pourquoi, d'après son état d'esprit.
    pub pourquoi: String,
    /// Facteurs retenus à ce moment-là.
    #[serde(default)]
    pub contexte: String,
    /// Réaction de Jérémie.
    #[serde(default)]
    pub avis: Option<Avis>,
}

/// Le carnet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Carnet {
    /// Essais, du plus ancien au plus récent.
    #[serde(default)]
    pub essais: Vec<Essai>,
    /// Leçons tirées la nuit.
    #[serde(default)]
    pub lecons: Vec<String>,
    /// Intervalle minimal entre deux initiatives spontanées, ajusté par ses réactions.
    #[serde(default = "intervalle_defaut")]
    pub intervalle_min: i64,
    /// Plus d'initiative spontanée avant cette date (après un « arrête »).
    #[serde(default)]
    pub silence_jusqu: Option<DateTime<FixedOffset>>,
    #[serde(default)]
    prochain: u64,
}

fn intervalle_defaut() -> i64 {
    INTERVALLE_DEFAUT
}

impl Default for Carnet {
    fn default() -> Self {
        Carnet {
            essais: Vec::new(),
            lecons: Vec::new(),
            intervalle_min: INTERVALLE_DEFAUT,
            silence_jusqu: None,
            prochain: 1,
        }
    }
}

impl Carnet {
    /// Note une action ; renvoie son numéro.
    pub fn noter(
        &mut self,
        action: &str,
        pourquoi: &str,
        contexte: &str,
        quand: DateTime<FixedOffset>,
    ) -> u64 {
        let id = self.prochain.max(1);
        self.prochain = id + 1;
        self.essais.push(Essai {
            id,
            quand,
            action: couper(action, 200),
            pourquoi: couper(pourquoi, 300),
            contexte: couper(contexte, 120),
            avis: None,
        });
        if self.essais.len() > ESSAIS_MAX {
            let trop = self.essais.len() - ESSAIS_MAX;
            self.essais.drain(..trop);
        }
        id
    }

    /// Rapporte une réaction de Jérémie à la dernière action sans avis des 20 dernières minutes
    /// (ou à l'action `id` si elle est donnée). Renvoie le numéro de l'action concernée.
    pub fn avis(
        &mut self,
        avis: Avis,
        id: Option<u64>,
        maintenant: DateTime<FixedOffset>,
    ) -> Option<u64> {
        let essai = match id {
            Some(id) => self.essais.iter_mut().find(|e| e.id == id)?,
            None => self.essais.iter_mut().rev().find(|e| {
                e.avis.is_none() && maintenant - e.quand <= Duration::minutes(DELAI_AVIS_MIN)
            })?,
        };
        // Un avis net remplace un « a répondu » ; l'inverse non.
        if matches!(essai.avis, Some(a) if a != Avis::Repondu && avis == Avis::Repondu) {
            return Some(essai.id);
        }
        essai.avis = Some(avis);
        let id = essai.id;
        self.ajuster(avis, maintenant);
        Some(id)
    }

    /// Marque « ignoré » ce qui n'a reçu aucune réaction dans le délai.
    pub fn expirer(&mut self, maintenant: DateTime<FixedOffset>) {
        let mut ignores = 0;
        for e in &mut self.essais {
            if e.avis.is_none() && maintenant - e.quand > Duration::minutes(DELAI_AVIS_MIN) {
                e.avis = Some(Avis::Ignore);
                ignores += 1;
            }
        }
        for _ in 0..ignores {
            self.ajuster(Avis::Ignore, maintenant);
        }
    }

    /// Les réactions règlent le rythme des initiatives : plus espacées quand elles gênent,
    /// un peu plus fréquentes quand elles plaisent, jamais plus d'une par demi-heure.
    fn ajuster(&mut self, avis: Avis, maintenant: DateTime<FixedOffset>) {
        self.intervalle_min = match avis {
            Avis::Aime => self.intervalle_min - 5,
            Avis::Repondu => self.intervalle_min,
            Avis::Ignore => self.intervalle_min + 5,
            Avis::NAimePas => self.intervalle_min * 3 / 2,
            Avis::Arrete => {
                self.silence_jusqu = Some(maintenant + Duration::hours(24));
                self.intervalle_min * 2
            }
        }
        .clamp(30, 8 * 60);
    }

    /// Dernière action spontanée.
    pub fn derniere(&self) -> Option<&Essai> {
        self.essais.last()
    }

    /// Résumé pour l'invite : leçons, puis les dernières actions et leurs avis.
    pub fn resume(&self, n: usize) -> String {
        let mut s = String::new();
        for l in &self.lecons {
            s.push_str(&format!("- leçon : {l}\n"));
        }
        let debut = self.essais.len().saturating_sub(n);
        for e in &self.essais[debut..] {
            let avis = e.avis.map(Avis::texte).unwrap_or("pas encore réagi");
            s.push_str(&format!(
                "- {} : {} (parce que {}) → Jérémie {avis}\n",
                e.quand.format("%d/%m %Hh%M"),
                e.action,
                e.pourquoi
            ));
        }
        s
    }

    /// Remplace les leçons par celles qu'Embryon a tirées (une par ligne).
    /// Les « arrête » restent toujours, même si elle les oublie.
    pub fn poser_lecons(&mut self, texte: &str) {
        let mut lecons: Vec<String> = texte
            .lines()
            .map(|l| l.trim().trim_start_matches(['-', '*', '•']).trim())
            .filter(|l| !l.is_empty())
            .map(|l| couper(l, 200))
            .collect();
        for e in &self.essais {
            if e.avis == Some(Avis::Arrete) {
                let l = couper(
                    &format!("ne plus refaire sans qu'il le demande : {}", e.action),
                    200,
                );
                if !lecons.contains(&l) {
                    lecons.insert(0, l);
                }
            }
        }
        lecons.truncate(LECONS_MAX);
        self.lecons = lecons;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(h: u32, m: u32) -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339(&format!("2026-12-26T{h:02}:{m:02}:00+01:00")).unwrap()
    }

    #[test]
    fn avis_dans_le_delai() {
        let mut c = Carnet::default();
        let a = c.noter("proposé un thé", "il pleut", "meteo", t(10, 0));
        assert_eq!(c.avis(Avis::Aime, None, t(10, 10)), Some(a));
        assert_eq!(c.intervalle_min, INTERVALLE_DEFAUT - 5);
        // Plus rien d'ouvert : un avis tardif ne se rattache à rien.
        assert_eq!(c.avis(Avis::NAimePas, None, t(10, 15)), None);
        let b = c.noter("parlé de la veille", "appris cette nuit", "nuit", t(11, 0));
        assert_eq!(c.avis(Avis::Repondu, None, t(11, 30)), None, "hors délai");
        c.expirer(t(11, 30));
        assert_eq!(c.essais[1].avis, Some(Avis::Ignore));
        assert_eq!(c.avis(Avis::Arrete, Some(b), t(11, 31)), Some(b));
        assert_eq!(c.silence_jusqu, Some(t(11, 31) + Duration::hours(24)));
        c.poser_lecons("- il aime le thé quand il pleut\n\n* rien d'autre");
        assert_eq!(c.lecons.len(), 3);
        assert!(c.lecons[0].contains("parlé de la veille"));
        assert!(c.resume(5).contains("Jérémie a aimé"));
    }
}
