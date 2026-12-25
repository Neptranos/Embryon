//! Décontamination : aucun exercice d'entraînement ni de banc de nuit ne doit ressembler
//! à un exercice de l'**examen final** (accord avec le fil « tests exigeants », 25/12).
//!
//! Règle habituelle des grands jeux d'entraînement : un exercice est écarté s'il partage
//! avec un exercice d'examen **13 mots d'affilée** (énoncé ou solution, une fois mis en
//! minuscules et débarrassés de la ponctuation), ou s'il a exactement le même énoncé
//! normalisé.
//!
//! Examen : les exercices de [`Partie::Examen`] chargés par Embryon (HumanEval, MBPP 11-510,
//! leurs traductions MultiPL-E) et tout fichier `.jsonl` du dossier `exercices/examen/`,
//! tenu par le fil des tests : chaque texte qu'il contient compte.

use std::collections::HashSet;
use std::path::Path;

use anyhow::Result;
use serde_json::Value;

use crate::code::{Exercice, Partie};
use crate::concours::empreinte;

/// Longueur des suites de mots comparées.
pub const N: usize = 13;

/// Empreintes de l'examen.
#[derive(Default)]
pub struct Index {
    suites: HashSet<u64>,
    textes: HashSet<u64>,
}

impl Index {
    /// Ajoute un texte de l'examen.
    pub fn ajouter(&mut self, texte: &str) {
        let mots = mots(texte);
        if mots.is_empty() {
            return;
        }
        self.textes.insert(empreinte(&mots.join(" ")));
        for f in mots.windows(N) {
            self.suites.insert(empreinte(&f.join(" ")));
        }
    }

    /// Ajoute tous les textes d'un fichier JSONL (chaque chaîne, à toute profondeur).
    pub fn ajouter_jsonl(&mut self, texte: &str) {
        for l in texte.lines() {
            if let Ok(v) = serde_json::from_str::<Value>(l) {
                self.ajouter_valeur(&v);
            }
        }
    }

    fn ajouter_valeur(&mut self, v: &Value) {
        match v {
            Value::String(s) => self.ajouter(s),
            Value::Array(a) => a.iter().for_each(|x| self.ajouter_valeur(x)),
            Value::Object(o) => o.values().for_each(|x| self.ajouter_valeur(x)),
            _ => {}
        }
    }

    /// Le texte ressemble-t-il à l'examen ?
    pub fn contamine(&self, texte: &str) -> bool {
        let mots = mots(texte);
        if mots.is_empty() {
            return false;
        }
        if self.textes.contains(&empreinte(&mots.join(" "))) {
            return true;
        }
        mots.windows(N)
            .any(|f| self.suites.contains(&empreinte(&f.join(" "))))
    }

    /// Rien à comparer.
    pub fn vide(&self) -> bool {
        self.textes.is_empty()
    }
}

/// Mots en minuscules, ponctuation retirée.
fn mots(texte: &str) -> Vec<String> {
    texte
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|m| !m.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Écarte (partie `Reserve`) les exercices d'entraînement et de banc qui ressemblent à
/// l'examen. Renvoie le nombre d'exercices écartés.
pub fn appliquer(exercices: &mut [Exercice], dossier_examen: &Path) -> Result<usize> {
    let mut index = Index::default();
    for e in exercices.iter().filter(|e| e.partie == Partie::Examen) {
        index.ajouter(&e.enonce);
        index.ajouter(&e.entete);
        index.ajouter(&e.solution);
    }
    if dossier_examen.is_dir() {
        for f in std::fs::read_dir(dossier_examen)? {
            let f = f?.path();
            if f.extension().is_some_and(|x| x == "jsonl") {
                index.ajouter_jsonl(&std::fs::read_to_string(&f)?);
            }
        }
    }
    if index.vide() {
        return Ok(0);
    }
    let mut n = 0;
    for e in exercices
        .iter_mut()
        .filter(|e| matches!(e.partie, Partie::Entrainement | Partie::Banc))
    {
        if index.contamine(&e.enonce) || index.contamine(&e.solution) {
            e.partie = Partie::Reserve;
            n += 1;
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn treize_mots() {
        let mut i = Index::default();
        i.ajouter(
            "Write a function to find the shared elements from the given two lists, \
             returning them sorted.",
        );
        // Même énoncé, autre casse et ponctuation.
        assert!(i.contamine("write a FUNCTION to find the shared elements from the given two lists returning them sorted"));
        // 13 mots d'affilée repris dans un énoncé plus long.
        assert!(i.contamine(
            "Story time. Write a function to find the shared elements from the given two lists! Then rest."
        ));
        // 12 mots seulement : pas assez.
        assert!(!i.contamine("to find the shared elements from the given two lists returning them"));
        assert!(!i.contamine("Print the sum of two integers read from standard input."));
    }

    #[test]
    fn fichiers_d_examen() {
        let mut i = Index::default();
        i.ajouter_jsonl(
            r#"{"id": "x", "tests": [{"enonce": "Given an array of integers nums and an integer target return indices of the two numbers such that they add up to target"}]}"#,
        );
        assert!(i.contamine("Given an array of integers nums and an integer target, return indices of the two numbers."));
    }
}
