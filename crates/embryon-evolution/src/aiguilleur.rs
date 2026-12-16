//! L'aiguilleur : choisit, pour chaque message, l'expert à activer (ou aucun).
//!
//! Il ne propose que des experts **actifs** (qui battent le modèle de base à leur banc)
//! et faits pour le modèle chargé. Deux indices, combinés :
//! - le **sens** : proximité (cosinus) entre le vecteur du message et le vecteur moyen
//!   des questions qui ont servi à entraîner l'expert ;
//! - les **mots** : mots-clés de l'expert, et pour les experts de code, des signes de
//!   code (blocs ```, `def`, traces d'erreur…).
//!
//! Rapide (quelques microsecondes sans vecteur) : il tourne avant chaque réponse.

use serde::Serialize;

use crate::code::DOMAINE_PYTHON;
use crate::registre::Expert;

/// Choix de l'aiguilleur.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Choix {
    pub expert: String,
    pub score: f32,
    pub raison: String,
}

/// Réglages.
#[derive(Debug, Clone)]
pub struct Aiguilleur {
    /// Score minimal pour activer un expert.
    pub seuil: f32,
    /// Poids du sens (le reste va aux mots).
    pub poids_sens: f32,
}

impl Default for Aiguilleur {
    fn default() -> Self {
        Self {
            seuil: 0.45,
            poids_sens: 0.6,
        }
    }
}

/// Minuscules sans accents.
pub fn normaliser(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

/// Indices qu'un message parle de programmation (0 à 1).
pub fn signes_de_code(message: &str) -> f32 {
    let m = normaliser(message);
    let forts = [
        "```",
        "def ",
        "fn ",
        "traceback",
        "error:",
        "exception",
        "import ",
        "#include",
        "console.log",
        "println!",
        "cargo ",
        "pip ",
        "npm ",
        "segfault",
        "stack trace",
    ];
    let moyens = [
        "python",
        "rust",
        "javascript",
        "typescript",
        "java ",
        "c++",
        "kotlin",
        "sql",
        "bash",
        "powershell",
        "fonction",
        "variable",
        "boucle",
        "compile",
        "programme",
        "script",
        "algorithme",
        "bug",
        "debogu",
        "code",
        "regex",
        "classe",
        "api",
        "json",
        "git ",
    ];
    let f = forts.iter().filter(|k| m.contains(*k)).count() as f32;
    let n = moyens.iter().filter(|k| m.contains(*k)).count() as f32;
    ((f * 0.5) + (n * 0.25)).min(1.0)
}

fn cosinus(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let (mut p, mut na, mut nb) = (0.0f32, 0.0f32, 0.0f32);
    for (x, y) in a.iter().zip(b) {
        p += x * y;
        na += x * x;
        nb += y * y;
    }
    if na == 0.0 || nb == 0.0 {
        0.0
    } else {
        p / (na.sqrt() * nb.sqrt())
    }
}

impl Aiguilleur {
    /// Score d'un expert pour un message.
    pub fn score(&self, expert: &Expert, message: &str, vecteur: Option<&[f32]>) -> (f32, String) {
        let m = normaliser(message);
        let mut mots = expert
            .mots_cles
            .iter()
            .filter(|k| !k.is_empty() && m.contains(&normaliser(k)))
            .count() as f32
            * 0.34;
        let mut raison = Vec::new();
        if mots > 0.0 {
            raison.push("mots-clés".to_owned());
        }
        if expert.domaine.starts_with("code") {
            let s = signes_de_code(message);
            if s > 0.0 {
                raison.push("signes de code".into());
            }
            mots += s;
        }
        let mots = mots.min(1.0);
        let sens = match (vecteur, &expert.centre) {
            (Some(v), Some(c)) => {
                let s = cosinus(v, c);
                raison.push(format!("sens {s:.2}"));
                Some(s.max(0.0))
            }
            _ => None,
        };
        let score = match sens {
            Some(s) => self.poids_sens * s + (1.0 - self.poids_sens) * mots,
            None => mots,
        };
        (score, raison.join(", "))
    }

    /// Choisit l'expert pour un message parmi `experts` (déjà filtrés : actifs, même base).
    pub fn choisir<'a>(
        &self,
        experts: impl IntoIterator<Item = &'a Expert>,
        message: &str,
        vecteur: Option<&[f32]>,
    ) -> Option<Choix> {
        let mut meilleur: Option<(f32, f64, Choix)> = None;
        for e in experts {
            let (s, raison) = self.score(e, message, vecteur);
            if s < self.seuil {
                continue;
            }
            let gain = e.gain();
            let mieux = match &meilleur {
                None => true,
                Some((ms, mg, _)) => s > *ms + 1e-3 || ((s - *ms).abs() <= 1e-3 && gain > *mg),
            };
            if mieux {
                meilleur = Some((
                    s,
                    gain,
                    Choix {
                        expert: e.id.clone(),
                        score: s,
                        raison,
                    },
                ));
            }
        }
        meilleur.map(|(_, _, c)| c)
    }
}

/// Mots-clés par défaut de l'expert de code Python.
pub fn mots_cles_python() -> Vec<String> {
    [
        "python",
        "def ",
        "pip",
        "liste",
        "dictionnaire",
        "pandas",
        "numpy",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// Vrai si l'identifiant désigne l'expert de code Python.
pub fn est_python(id: &str) -> bool {
    id == DOMAINE_PYTHON
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registre::{Statut, Version};
    use std::path::PathBuf;

    fn ex(id: &str, mots: &[&str], centre: Option<Vec<f32>>, gain: f64) -> Expert {
        Expert {
            id: id.into(),
            domaine: id.into(),
            description: String::new(),
            mots_cles: mots.iter().map(|s| s.to_string()).collect(),
            centre,
            base: "b".into(),
            statut: Statut::Actif,
            historique: vec![Version {
                numero: 1,
                adaptateur: PathBuf::new(),
                score: 0.5 + gain,
                score_base: 0.5,
                exemples: 1,
                date: String::new(),
                motif: String::new(),
            }],
            utilisations: 0,
            derniere_utilisation: None,
        }
    }

    #[test]
    fn code_reconnu_sans_vecteur() {
        let a = Aiguilleur::default();
        let experts = [
            ex("code-python", &["python"], None, 0.1),
            ex("cuisine", &["recette", "four"], None, 0.1),
        ];
        let c = a
            .choisir(
                &experts,
                "Mon script Python plante : Traceback (most recent call last)",
                None,
            )
            .unwrap();
        assert_eq!(c.expert, "code-python");
        assert!(a
            .choisir(&experts, "Il fait beau aujourd'hui ?", None)
            .is_none());
        let c = a
            .choisir(
                &experts,
                "Une recette de gâteau au four, à quelle température ?",
                None,
            )
            .unwrap();
        assert_eq!(c.expert, "cuisine");
    }

    #[test]
    fn le_sens_departage() {
        let a = Aiguilleur::default();
        let experts = [
            ex("histoire", &[], Some(vec![1.0, 0.0]), 0.1),
            ex("chimie", &[], Some(vec![0.0, 1.0]), 0.1),
        ];
        let c = a.choisir(&experts, "question", Some(&[0.1, 0.99])).unwrap();
        assert_eq!(c.expert, "chimie");
        assert!(a
            .choisir(&experts, "question", Some(&[-1.0, -1.0]))
            .is_none());
    }

    #[test]
    fn accents_ignores() {
        assert_eq!(normaliser("Débogue ÇA"), "debogue ca");
        assert!(signes_de_code("je débogue ma fonction") >= 0.45);
    }
}
