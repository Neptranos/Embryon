//! Décontamination : aucun exercice d'entraînement ni de banc de nuit ne doit ressembler
//! à un exercice de l'**examen final** (accord avec le fil « tests exigeants », 25/12).
//!
//! Règle habituelle des grands jeux d'entraînement : un exercice est écarté s'il partage
//! avec un exercice d'examen **13 mots d'affilée** (énoncé ou solution, une fois mis en
//! minuscules et débarrassés de la ponctuation), ou s'il a exactement le même énoncé
//! normalisé.
//!
//! Examen : les exercices de [`Partie::Examen`] chargés par Embryon (HumanEval, MBPP 11-510,
//! leurs traductions MultiPL-E) et tout fichier du dossier `exercices/examen/` (copié
//! depuis `data/examen/` par `examen.ps1`, tenu par le fil des tests) : `.jsonl`,
//! `.jsonl.gz`, `.json` (chaque chaîne, à toute profondeur) et `.csv` (chaque ligne).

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
            // Images en base64 ou en data: URI : pas du texte, on les saute.
            Value::String(s) if binaire(s) => {}
            Value::String(s) => self.ajouter(s),
            Value::Array(a) => a.iter().for_each(|x| self.ajouter_valeur(x)),
            Value::Object(o) => o
                .iter()
                .filter(|(k, _)| !matches!(k.as_str(), "image" | "images" | "image_base64"))
                .for_each(|(_, x)| self.ajouter_valeur(x)),
            _ => {}
        }
    }

    /// Ajoute toutes les questions d'un dossier d'examen (.jsonl, .jsonl.gz, .json, .csv).
    pub fn lire_dossier(&mut self, dossier: &Path) -> Result<()> {
        if dossier.is_dir() {
            for f in std::fs::read_dir(dossier)? {
                let f = f?.path();
                let nom = f
                    .file_name()
                    .map(|n| n.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                if nom.ends_with(".jsonl") {
                    self.ajouter_jsonl(&std::fs::read_to_string(&f)?);
                } else if nom.ends_with(".jsonl.gz") {
                    let mut t = String::new();
                    std::io::Read::read_to_string(
                        &mut flate2::read::GzDecoder::new(std::fs::File::open(&f)?),
                        &mut t,
                    )?;
                    self.ajouter_jsonl(&t);
                } else if nom.ends_with(".json") {
                    if let Ok(v) = serde_json::from_str::<Value>(&std::fs::read_to_string(&f)?) {
                        self.ajouter_valeur(&v);
                    }
                } else if nom.ends_with(".csv") {
                    // Chaque ligne (question, réponses) compte comme un texte.
                    for l in std::fs::read_to_string(&f)?.lines() {
                        self.ajouter(l);
                    }
                }
            }
        }
        Ok(())
    }

    /// Index de tout le dossier d'examen : sert aussi à écarter de la base de savoir les pages
    /// qui recopient l'examen.
    pub fn examen(dossier: &Path) -> Result<Self> {
        let mut i = Index::default();
        i.lire_dossier(dossier)?;
        Ok(i)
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
/// Longue chaîne sans espace (base64, data: URI) : un fichier, pas une question.
fn binaire(s: &str) -> bool {
    s.starts_with("data:") || (s.len() > 1000 && !s.contains(char::is_whitespace))
}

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
    index.lire_dossier(dossier_examen)?;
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
    fn images_sautees() {
        let mut i = Index::default();
        let b64 = "QUJD".repeat(2000);
        i.ajouter_jsonl(&format!(
            "{{\"question\":\"quelle est la couleur du ciel sur cette photo prise au lever du soleil en hiver\",\"image\":\"{b64}\",\"autre\":\"data:image/png;base64,AAAA\"}}"
        ));
        assert!(i.contamine(
            "quelle est la couleur du ciel sur cette photo prise au lever du soleil en hiver"
        ));
        assert_eq!(i.textes.len(), 1, "seule la question est indexée");
    }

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
    fn dossier_d_examen() {
        use std::io::Write;
        let d = std::env::temp_dir().join(format!("embryon-examen-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let phrase = "Implement a bank account class that supports deposits withdrawals and monthly interest computed daily";
        let mut gz = flate2::write::GzEncoder::new(
            std::fs::File::create(d.join("classeval.jsonl.gz")).unwrap(),
            flate2::Compression::default(),
        );
        writeln!(gz, "{}", serde_json::json!({ "enonce": phrase })).unwrap();
        gz.finish().unwrap();
        std::fs::write(d.join("gpqa_diamond.csv"), "Question,Answer\nWhat is the half life of a muon at rest measured in microseconds roughly speaking please,2.2\n").unwrap();
        std::fs::write(d.join("neufs-1.json"), serde_json::json!([{ "question": "Sort these seventeen words alphabetically and return them joined by commas without spaces" }]).to_string()).unwrap();
        let ex = |enonce: &str| {
            let mut e = crate::code::charger_mbpp(r#"{"text": "x", "code": "", "task_id": 700, "test_setup_code": "", "test_list": ["assert True"], "challenge_test_list": []}"#).unwrap().remove(0);
            e.enonce = enonce.into();
            e
        };
        let mut v = vec![
            ex(phrase),
            ex("What is the half life of a muon at rest measured in microseconds roughly speaking please?"),
            ex("Sort these seventeen words alphabetically and return them joined by commas without spaces."),
            ex("Print the sum of two integers."),
        ];
        assert_eq!(appliquer(&mut v, &d).unwrap(), 3);
        assert_eq!(v[3].partie, Partie::Entrainement);
        let _ = std::fs::remove_dir_all(&d);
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
