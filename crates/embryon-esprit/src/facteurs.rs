//! Tableau des facteurs : tout ce qu'Embryon perçoit, une ligne courte et datée par source.
//!
//! Aucune source n'est privilégiée : c'est Embryon qui choisit, en lisant le tableau,
//! celles qui comptent pour elle à ce moment-là.

use std::collections::BTreeMap;

use chrono::{DateTime, Duration, FixedOffset};
use serde::{Deserialize, Serialize};

/// Longueur maximale d'une ligne de facteur (caractères).
pub const TEXTE_MAX: usize = 200;
/// Nombre maximal de sources gardées.
pub const SOURCES_MAX: usize = 24;
/// Validité par défaut d'un facteur.
pub const VALIDITE_MIN: i64 = 180;

/// Un facteur perçu.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Facteur {
    /// Ce que la source a perçu, en une phrase.
    pub texte: String,
    /// Quand.
    pub quand: DateTime<FixedOffset>,
    /// Durée pendant laquelle il reste pertinent (minutes).
    pub valable_min: i64,
}

/// Le tableau complet, une entrée par source (`meteo`, `humeur`, `discussion`, `nuit`…).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Tableau {
    /// Facteurs par source.
    pub facteurs: BTreeMap<String, Facteur>,
}

/// Nettoie un nom de source : minuscules, lettres, chiffres et `_`.
pub fn nom_de_source(source: &str) -> String {
    source
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .take(32)
        .collect()
}

/// Coupe un texte à `max` caractères, sur une limite de caractère.
pub fn couper(texte: &str, max: usize) -> String {
    let texte = texte.split_whitespace().collect::<Vec<_>>().join(" ");
    if texte.chars().count() <= max {
        return texte;
    }
    let mut s: String = texte.chars().take(max.saturating_sub(1)).collect();
    s.push('…');
    s
}

impl Tableau {
    /// Pose ou remplace le facteur d'une source. Renvoie vrai si son texte a changé.
    pub fn poser(
        &mut self,
        source: &str,
        texte: &str,
        valable_min: Option<i64>,
        maintenant: DateTime<FixedOffset>,
    ) -> bool {
        let source = nom_de_source(source);
        if source.is_empty() {
            return false;
        }
        let texte = couper(texte, TEXTE_MAX);
        let change = self
            .facteurs
            .get(&source)
            .map(|f| f.texte != texte)
            .unwrap_or(true);
        if texte.is_empty() {
            return self.facteurs.remove(&source).is_some();
        }
        self.facteurs.insert(
            source,
            Facteur {
                texte,
                quand: maintenant,
                valable_min: valable_min.unwrap_or(VALIDITE_MIN).clamp(1, 60 * 24 * 7),
            },
        );
        // Trop de sources : la plus ancienne s'en va.
        while self.facteurs.len() > SOURCES_MAX {
            let plus_vieille = self
                .facteurs
                .iter()
                .min_by_key(|(_, f)| f.quand)
                .map(|(k, _)| k.clone());
            match plus_vieille {
                Some(k) => {
                    self.facteurs.remove(&k);
                }
                None => break,
            }
        }
        change
    }

    /// Facteurs encore valables.
    pub fn valables(&self, maintenant: DateTime<FixedOffset>) -> Vec<(&str, &Facteur)> {
        self.facteurs
            .iter()
            .filter(|(_, f)| maintenant - f.quand <= Duration::minutes(f.valable_min))
            .map(|(k, f)| (k.as_str(), f))
            .collect()
    }

    /// Retire les facteurs périmés.
    pub fn nettoyer(&mut self, maintenant: DateTime<FixedOffset>) {
        self.facteurs
            .retain(|_, f| maintenant - f.quand <= Duration::minutes(f.valable_min));
    }

    /// Lignes lisibles pour l'invite, avec l'âge de chaque facteur.
    pub fn lignes(&self, maintenant: DateTime<FixedOffset>) -> String {
        let mut s = String::new();
        for (source, f) in self.valables(maintenant) {
            let age = (maintenant - f.quand).num_minutes().max(0);
            let age = if age < 2 {
                "à l'instant".to_string()
            } else if age < 120 {
                format!("il y a {age} min")
            } else {
                format!("il y a {} h", age / 60)
            };
            s.push_str(&format!("- {source} ({age}) : {}\n", f.texte));
        }
        s
    }
}

/// Facteurs que le temps donne toujours : heure, jour, saison.
pub fn facteur_du_temps(maintenant: DateTime<FixedOffset>) -> String {
    use chrono::{Datelike, Timelike};
    const JOURS: [&str; 7] = [
        "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche",
    ];
    const MOIS: [&str; 12] = [
        "janvier",
        "février",
        "mars",
        "avril",
        "mai",
        "juin",
        "juillet",
        "août",
        "septembre",
        "octobre",
        "novembre",
        "décembre",
    ];
    let jour = JOURS[maintenant.weekday().num_days_from_monday() as usize];
    let mois = MOIS[maintenant.month0() as usize];
    let saison = match (maintenant.month(), maintenant.day()) {
        (12, d) if d >= 21 => "hiver",
        (1 | 2, _) => "hiver",
        (3, d) if d < 20 => "hiver",
        (3..=5, _) => "printemps",
        (6, d) if d < 21 => "printemps",
        (6..=8, _) => "été",
        (9, d) if d < 22 => "été",
        (9..=11, _) => "automne",
        _ => "automne",
    };
    let moment = match maintenant.hour() {
        0..=5 => "nuit",
        6..=11 => "matin",
        12..=13 => "midi",
        14..=17 => "après-midi",
        18..=21 => "soir",
        _ => "nuit",
    };
    format!(
        "{jour} {} {mois}, {:02}h{:02} ({moment}, {saison})",
        maintenant.day(),
        maintenant.hour(),
        maintenant.minute()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(h: u32, m: u32) -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339(&format!("2026-12-26T{h:02}:{m:02}:00+01:00")).unwrap()
    }

    #[test]
    fn poser_et_perimer() {
        let mut tab = Tableau::default();
        assert!(tab.poser("Météo", "pluie fine, 6 °C", Some(60), t(10, 0)));
        assert!(!tab.poser("météo", "pluie fine, 6 °C", Some(60), t(10, 5)));
        assert!(tab.poser("humeur", "écrit court, plutôt pressé", None, t(10, 6)));
        assert_eq!(tab.valables(t(10, 30)).len(), 2);
        assert_eq!(
            tab.valables(t(11, 30)).len(),
            1,
            "la météo a plus d'une heure"
        );
        assert!(tab
            .lignes(t(10, 30))
            .contains("météo (il y a 25 min) : pluie fine"));
        tab.nettoyer(t(11, 30));
        assert_eq!(tab.facteurs.len(), 1);
        // Un texte vide retire la source.
        assert!(tab.poser("humeur", "  ", None, t(11, 31)));
        assert!(tab.facteurs.is_empty());
    }

    #[test]
    fn sources_limitees() {
        let mut tab = Tableau::default();
        for i in 0..(SOURCES_MAX + 3) {
            tab.poser(&format!("s{i}"), "x", None, t(10, i as u32));
        }
        assert_eq!(tab.facteurs.len(), SOURCES_MAX);
        assert!(!tab.facteurs.contains_key("s0"));
    }

    #[test]
    fn temps() {
        let s = facteur_du_temps(t(8, 5));
        assert_eq!(s, "samedi 26 décembre, 08h05 (matin, hiver)");
    }
}
