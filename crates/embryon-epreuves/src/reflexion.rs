//! Quand réfléchir avant de répondre : les façons de décider à comparer, et ce que la réflexion
//! a coûté et rapporté pendant un examen.

use std::fmt::Write;

use serde::{Deserialize, Serialize};

use crate::banque::Famille;
use crate::examen::Resultat;

/// Qui décide de réfléchir avant de répondre. Le budget (`--reflexion`) reste un maximum.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Regle {
    /// Réflexion permise à toutes les questions.
    #[default]
    Toujours,
    /// Mots du message qui annoncent une demande difficile.
    MotsCles,
    /// Le modèle juge lui-même la difficulté.
    Jugement,
}

impl Regle {
    pub fn nom(self) -> &'static str {
        match self {
            Regle::Toujours => "toujours",
            Regle::MotsCles => "mots-cles",
            Regle::Jugement => "jugement",
        }
    }

    pub(crate) fn est_toujours(&self) -> bool {
        *self == Regle::Toujours
    }
}

impl std::str::FromStr for Regle {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        [Regle::Toujours, Regle::MotsCles, Regle::Jugement]
            .into_iter()
            .find(|r| r.nom() == s)
            .ok_or_else(|| format!("« {s} » : toujours, mots-cles ou jugement attendu"))
    }
}

/// Budgets comparés : 10 s, 20 s (à la vitesse d'écriture de la carte) et le maximum d'Embryon.
const PALIERS: [usize; 3] = [550, 1100, 2048];

/// Valeur sous laquelle tombe la part `p` des nombres.
fn quantile(mut v: Vec<f64>, p: f64) -> f64 {
    v.sort_by(f64::total_cmp);
    let rang = (p * v.len() as f64).ceil() as usize;
    v.get(rang.clamp(1, v.len().max(1)) - 1)
        .copied()
        .unwrap_or(0.0)
}

/// Secondes avant le premier mot visible : la lecture, puis la part de l'écriture passée à
/// réfléchir. Estimé, car le journal ne garde que la durée totale.
fn attente(r: &Resultat) -> f64 {
    let ecriture = (r.calcul() - r.lecture).max(0.0);
    r.lecture + ecriture * r.pensees as f64 / r.jetons.max(1) as f64
}

/// Partie du rapport sur la réflexion ; vide si aucune question n'en a eu.
pub(crate) fn rediger(v: &[&Resultat]) -> String {
    if v.iter().all(|r| r.pensees == 0) {
        return String::new();
    }
    let quotidien = |r: &Resultat| r.famille == Famille::Quotidien.id();
    let mut s = String::from(
        "\n## Réflexion avant de répondre\n\n\
         | Questions | Nombre | Justes | Ont réfléchi | Réflexion des justes, médiane | \
         9 justes sur 10 sous | Attente médiane | 9 attentes sur 10 sous |\n\
         |---|---|---|---|---|---|---|---|\n",
    );
    let groupes: [(&str, Vec<&Resultat>); 3] = [
        (
            "Demandes simples",
            v.iter()
                .copied()
                .filter(|r| quotidien(r) && r.niveau == 0)
                .collect(),
        ),
        (
            "Questions difficiles du quotidien",
            v.iter()
                .copied()
                .filter(|r| quotidien(r) && r.niveau > 0)
                .collect(),
        ),
        (
            "Autres épreuves",
            v.iter().copied().filter(|r| !quotidien(r)).collect(),
        ),
    ];
    for (nom, g) in groupes.iter().filter(|(_, g)| !g.is_empty()) {
        let justes: Vec<f64> = g
            .iter()
            .filter(|r| r.reussi == Some(true))
            .map(|r| r.pensees as f64)
            .collect();
        let attentes: Vec<f64> = g.iter().map(|r| attente(r)).collect();
        let _ = writeln!(
            s,
            "| {nom} | {} | {} | {} | {:.0} jetons | {:.0} jetons | {:.1} s | {:.1} s |",
            g.len(),
            justes.len(),
            g.iter().filter(|r| r.pensees > 0).count(),
            quantile(justes.clone(), 0.5),
            quantile(justes, 0.9),
            quantile(attentes.clone(), 0.5),
            quantile(attentes, 0.9),
        );
    }
    s.push_str(
        "\nAttente : secondes avant le premier mot, estimées d'après la part des jetons passés à \
         réfléchir.\n\n\
         | Budget de réflexion | Réponses qui l'auraient dépassé | dont justes, donc à risque |\n\
         |---|---|---|\n",
    );
    for b in PALIERS {
        let plus: Vec<_> = v.iter().filter(|r| r.pensees > b).collect();
        let _ = writeln!(
            s,
            "| {b} jetons | {} | {} |",
            plus.len(),
            plus.iter().filter(|r| r.reussi == Some(true)).count()
        );
    }
    s.push_str(
        "\nUne réponse à risque n'est pas forcément perdue : seul un examen passé avec ce budget \
         le dit.\n",
    );
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regles() {
        for r in [Regle::Toujours, Regle::MotsCles, Regle::Jugement] {
            assert_eq!(r.nom().parse(), Ok(r));
            assert_eq!(
                serde_json::to_string(&r).unwrap(),
                format!("\"{}\"", r.nom())
            );
        }
        assert!("parfois".parse::<Regle>().is_err());
    }

    #[test]
    fn quantiles() {
        let v = || (1..=10).map(f64::from).collect::<Vec<_>>();
        assert_eq!(quantile(v(), 0.5), 5.0);
        assert_eq!(quantile(v(), 0.9), 9.0);
        assert_eq!(quantile(vec![7.0], 0.9), 7.0);
        assert_eq!(quantile(Vec::new(), 0.5), 0.0);
    }

    fn resultat(id: &str, niveau: i32, reussi: bool, pensees: usize) -> Resultat {
        serde_json::from_value(serde_json::json!({
            "id": id, "famille": "quotidien", "niveau": niveau, "reussi": reussi,
            "jetons": pensees + 100, "pensees": pensees, "duree": 12.0, "lecture": 1.0,
            "pause": 1.0, "reponse": "x"
        }))
        .unwrap()
    }

    #[test]
    fn rapport() {
        let v = [
            resultat("a", 0, true, 0),
            resultat("b", 1, true, 900),
            resultat("c", 1, false, 2048),
        ];
        assert_eq!(attente(&v[0]), 1.0);
        assert_eq!(attente(&v[1]), 10.0);
        let t = rediger(&v.iter().collect::<Vec<_>>());
        assert!(
            t.contains("| Demandes simples | 1 | 1 | 0 | 0 jetons |"),
            "{t}"
        );
        assert!(t.contains("| 550 jetons | 2 | 1 |"), "{t}");
        assert!(t.contains("| 2048 jetons | 0 | 0 |"), "{t}");
        assert!(!t.contains("Autres épreuves"), "{t}");
        assert!(rediger(&[&v[0]]).is_empty());
    }
}
