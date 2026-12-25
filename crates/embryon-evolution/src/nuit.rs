//! Le plan de la nuit : quoi faire pendant les temps morts, dans quel ordre.
//!
//! Chaque nuit (ou chaque temps mort assez long), Embryon :
//! 1. **s'exerce au code** (priorité de Jérémie) : résout des exercices, garde ses
//!    solutions qui passent les tests ;
//! 2. **trie** la mémoire du jour (avis de Jérémie) : faits → mémoire, savoir-faire →
//!    exemples vérifiés par domaine ;
//! 3. **crée** un expert pour un domaine qui a assez d'exemples vérifiés ;
//! 4. **affine** un expert qui a reçu assez de nouveaux exemples ;
//! 5. **fusionne** deux experts trop proches ;
//! 6. **reconstruit** un expert fait pour un ancien modèle de base ;
//! 7. **retire** un expert qui ne sert plus ou ne bat plus le modèle de base.
//!
//! Chaque création, affinage, fusion ou reconstruction passe par le banc : la nouvelle
//! version n'est gardée que si elle est meilleure (voir [`crate::banc::decider`]).
//! Ce module ne fait que **décider** ; l'exécution est dans le programme `embryon`
//! (commande `evoluer`), qui a accès au modèle et à la carte graphique.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::code::DOMAINE_PYTHON;
use crate::registre::{Registre, Statut};

/// Une action de la nuit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    /// Résoudre `n` exercices de code et garder les solutions vérifiées.
    ExercicesCode {
        n: usize,
    },
    /// Trier les avis du jour.
    TrierJournee,
    Creer {
        domaine: String,
    },
    Affiner {
        expert: String,
    },
    Fusionner {
        garde: String,
        absorbe: String,
    },
    Reconstruire {
        expert: String,
    },
    Retirer {
        expert: String,
        motif: String,
    },
}

/// Seuils du plan.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Seuils {
    /// Exemples vérifiés nécessaires pour créer un expert.
    pub creation: usize,
    /// Nouveaux exemples nécessaires pour affiner un expert.
    pub affinage: usize,
    /// Exercices de code tentés par nuit.
    pub exercices: usize,
    /// Jours sans utilisation avant de retirer un expert en sommeil.
    pub jours_sommeil: i64,
    /// Proximité (cosinus des vecteurs moyens) au-delà de laquelle deux experts fusionnent.
    pub fusion: f32,
    /// Nombre maximal d'entraînements par nuit (chacun prend de quelques minutes à 1 h).
    pub entrainements_max: usize,
}

impl Default for Seuils {
    fn default() -> Self {
        Self {
            creation: 40,
            affinage: 20,
            exercices: 120,
            jours_sommeil: 60,
            fusion: 0.92,
            entrainements_max: 3,
        }
    }
}

/// État des exemples d'un domaine.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stock {
    /// Exemples vérifiés au total.
    pub total: usize,
    /// Exemples arrivés depuis le dernier entraînement de l'expert du domaine.
    pub nouveaux: usize,
}

fn cosinus(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let p: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let na: f32 = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let nb: f32 = b.iter().map(|x| x * x).sum::<f32>().sqrt();
    if na == 0.0 || nb == 0.0 {
        0.0
    } else {
        p / (na * nb)
    }
}

fn jours_entre(avant: &str, apres: &str) -> Option<i64> {
    let a = chrono::NaiveDate::parse_from_str(avant.get(..10)?, "%Y-%m-%d").ok()?;
    let b = chrono::NaiveDate::parse_from_str(apres.get(..10)?, "%Y-%m-%d").ok()?;
    Some((b - a).num_days())
}

/// Établit le plan de la nuit.
///
/// - `base` : modèle de base sur lequel les experts sont entraînés aujourd'hui ;
/// - `stocks` : exemples vérifiés par domaine ;
/// - `aujourdhui` : date (AAAA-MM-JJ).
pub fn planifier(
    registre: &Registre,
    base: &str,
    stocks: &BTreeMap<String, Stock>,
    aujourdhui: &str,
    s: &Seuils,
) -> Vec<Action> {
    let mut plan = vec![
        Action::ExercicesCode { n: s.exercices },
        Action::TrierJournee,
    ];
    let mut entrainements = Vec::new();
    let vivants: Vec<_> = registre
        .experts
        .iter()
        .filter(|e| e.statut != Statut::Retire)
        .collect();

    // Reconstruire d'abord ce qui est fait pour un ancien modèle de base (sinon inutilisable).
    for e in &vivants {
        if e.base != base {
            entrainements.push(Action::Reconstruire {
                expert: e.id.clone(),
            });
        }
    }

    // Affiner (le code d'abord), puis créer.
    let mut domaines: Vec<(&String, &Stock)> = stocks.iter().collect();
    domaines.sort_by_key(|(d, st)| {
        (
            d.as_str() != DOMAINE_PYTHON,
            !d.starts_with("code"),
            std::cmp::Reverse(st.nouveaux),
        )
    });
    for (domaine, st) in &domaines {
        match vivants.iter().find(|e| &e.domaine == *domaine) {
            Some(e) if e.base == base => {
                if st.nouveaux >= s.affinage {
                    entrainements.push(Action::Affiner {
                        expert: e.id.clone(),
                    });
                }
            }
            Some(_) => {}
            None => {
                if st.total >= s.creation {
                    entrainements.push(Action::Creer {
                        domaine: (*domaine).clone(),
                    });
                }
            }
        }
    }

    // Fusionner les experts trop proches (même base, vecteurs moyens connus).
    let mut absorbes = Vec::new();
    for (i, a) in vivants.iter().enumerate() {
        for b in vivants.iter().skip(i + 1) {
            if a.base != b.base || absorbes.contains(&a.id) || absorbes.contains(&b.id) {
                continue;
            }
            if let (Some(ca), Some(cb)) = (&a.centre, &b.centre) {
                if cosinus(ca, cb) >= s.fusion {
                    // On garde celui qui a le plus de gain.
                    let (garde, absorbe) = if a.gain() >= b.gain() { (a, b) } else { (b, a) };
                    absorbes.push(absorbe.id.clone());
                    entrainements.push(Action::Fusionner {
                        garde: garde.id.clone(),
                        absorbe: absorbe.id.clone(),
                    });
                }
            }
        }
    }
    entrainements.truncate(s.entrainements_max);
    plan.extend(entrainements);

    // Retirer : en sommeil (ne bat pas le modèle de base) et inutilisé depuis longtemps.
    for e in &vivants {
        if e.statut != Statut::EnSommeil {
            continue;
        }
        let depuis = e
            .derniere_utilisation
            .clone()
            .or_else(|| e.courante().map(|v| v.date.clone()))
            .unwrap_or_default();
        if jours_entre(&depuis, aujourdhui).is_some_and(|j| j >= s.jours_sommeil) {
            plan.push(Action::Retirer {
                expert: e.id.clone(),
                motif: format!(
                    "ne bat plus le modèle de base et inutilisé depuis {} jours",
                    s.jours_sommeil
                ),
            });
        }
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registre::{Expert, Version};
    use std::path::PathBuf;

    fn expert(
        id: &str,
        base: &str,
        statut: Statut,
        centre: Option<Vec<f32>>,
        date: &str,
    ) -> Expert {
        Expert {
            id: id.into(),
            domaine: id.into(),
            description: String::new(),
            mots_cles: vec![],
            centre,
            base: base.into(),
            statut,
            historique: vec![Version {
                numero: 1,
                adaptateur: PathBuf::new(),
                score: 0.5,
                score_base: 0.4,
                exemples: 50,
                date: date.into(),
                motif: String::new(),
            }],
            utilisations: 0,
            derniere_utilisation: None,
        }
    }

    #[test]
    fn plan_complet() {
        let mut r = Registre::default();
        r.experts.push(expert(
            "code-python",
            "e4b",
            Statut::Actif,
            Some(vec![1.0, 0.0]),
            "2026-12-01",
        ));
        r.experts.push(expert(
            "python-scripts",
            "e4b",
            Statut::Actif,
            Some(vec![0.99, 0.05]),
            "2026-12-01",
        ));
        r.experts
            .push(expert("vieux", "e2b", Statut::Actif, None, "2026-12-01"));
        r.experts.push(expert(
            "dormeur",
            "e4b",
            Statut::EnSommeil,
            None,
            "2026-09-01",
        ));
        let mut stocks = BTreeMap::new();
        stocks.insert(
            "code-python".to_string(),
            Stock {
                total: 300,
                nouveaux: 25,
            },
        );
        stocks.insert(
            "cuisine".to_string(),
            Stock {
                total: 45,
                nouveaux: 45,
            },
        );
        stocks.insert(
            "jardin".to_string(),
            Stock {
                total: 3,
                nouveaux: 3,
            },
        );
        let s = Seuils {
            entrainements_max: 10,
            ..Seuils::default()
        };
        let plan = planifier(&r, "e4b", &stocks, "2026-12-16", &s);
        assert_eq!(plan[0], Action::ExercicesCode { n: s.exercices });
        assert_eq!(plan[1], Action::TrierJournee);
        assert_eq!(
            plan[2],
            Action::Reconstruire {
                expert: "vieux".into()
            }
        );
        assert_eq!(
            plan[3],
            Action::Affiner {
                expert: "code-python".into()
            }
        );
        assert_eq!(
            plan[4],
            Action::Creer {
                domaine: "cuisine".into()
            }
        );
        assert!(matches!(&plan[5], Action::Fusionner { .. }));
        assert!(plan.contains(&Action::Retirer {
            expert: "dormeur".into(),
            motif: "ne bat plus le modèle de base et inutilisé depuis 60 jours".into()
        }));
        assert!(!plan
            .iter()
            .any(|a| matches!(a, Action::Creer { domaine } if domaine == "jardin")));
        // Budget d'entraînements respecté.
        let court = planifier(
            &r,
            "e4b",
            &stocks,
            "2026-12-16",
            &Seuils {
                entrainements_max: 1,
                ..Seuils::default()
            },
        );
        assert_eq!(
            court
                .iter()
                .filter(|a| !matches!(
                    a,
                    Action::ExercicesCode { .. } | Action::TrierJournee | Action::Retirer { .. }
                ))
                .count(),
            1
        );
    }
}
