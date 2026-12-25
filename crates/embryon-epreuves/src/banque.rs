//! La banque d'épreuves : lecture des bancs ouverts rangés dans `exercices/examen/`.
//!
//! Ce dossier est réservé à la mesure. Rien de ce qu'il contient ne doit servir à
//! entraîner Embryon ni à choisir une version pendant la nuit : sinon la note monte sans
//! que l'intelligence suive. Provenance et licences : `data/examen/SOURCES.md`.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::Deserialize;

/// Dossier des épreuves, à côté des exercices d'entraînement.
pub fn dossier(exercices: &Path) -> PathBuf {
    exercices.join("examen")
}

/// Familles d'épreuves, dans l'ordre du rapport.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Famille {
    Concours,
    ExercismPython,
    ExercismRust,
    ClassEval,
    Bbeh,
    Gpqa,
    Neufs,
}

impl Famille {
    pub const TOUTES: [Famille; 7] = [
        Famille::Concours,
        Famille::ExercismPython,
        Famille::ExercismRust,
        Famille::ClassEval,
        Famille::Bbeh,
        Famille::Gpqa,
        Famille::Neufs,
    ];

    /// Identifiant (ligne de commande, journal).
    pub fn id(self) -> &'static str {
        match self {
            Famille::Concours => "concours",
            Famille::ExercismPython => "python",
            Famille::ExercismRust => "rust",
            Famille::ClassEval => "classes",
            Famille::Bbeh => "raisonnement",
            Famille::Gpqa => "sciences",
            Famille::Neufs => "neufs",
        }
    }

    pub fn depuis_id(id: &str) -> Option<Famille> {
        Self::TOUTES.into_iter().find(|f| f.id() == id)
    }

    /// Nom lisible.
    pub fn nom(self) -> &'static str {
        match self {
            Famille::Concours => "Concours de programmation (CodeContests)",
            Famille::ExercismPython => "Programmes Python (Exercism, difficiles)",
            Famille::ExercismRust => "Programmes Rust (Exercism, difficiles)",
            Famille::ClassEval => "Classes Python entières (ClassEval)",
            Famille::Bbeh => "Raisonnement très difficile (BBEH)",
            Famille::Gpqa => "Sciences, niveau doctorat (GPQA Diamond)",
            Famille::Neufs => "Énigmes neuves, jamais vues (reasoning-gym)",
        }
    }

    /// Est-ce du code ?
    pub fn code(self) -> bool {
        matches!(
            self,
            Famille::Concours
                | Famille::ExercismPython
                | Famille::ExercismRust
                | Famille::ClassEval
        )
    }

    /// Longueur maximale d'une réponse, raisonnement écrit compris.
    pub fn max_tokens(self) -> usize {
        match self {
            Famille::Concours => 3072,
            Famille::ExercismPython | Famille::ExercismRust | Famille::ClassEval => 2560,
            Famille::Bbeh | Famille::Gpqa | Famille::Neufs => 1536,
        }
    }

    /// Consigne générale (invite système).
    pub fn systeme(self) -> &'static str {
        match self {
            Famille::Concours => {
                "You are an expert competitive programmer. First reason briefly about the \
                 algorithm and its complexity, then give one complete program, in the language asked \
                 for, that reads from standard input and writes to standard output, in a single \
                 code block. Use only the standard library."
            }
            Famille::ExercismPython | Famille::ClassEval => {
                "You are an expert Python programmer. Think briefly, then give the complete \
                 content of the requested file in a single ```python block. Use only the standard \
                 library and do not include tests."
            }
            Famille::ExercismRust => {
                "You are an expert Rust programmer. Think briefly, then give the complete content \
                 of src/lib.rs in a single ```rust block. Use only the standard library, no \
                 external crates, and do not include tests."
            }
            Famille::Bbeh => {
                "Think step by step, concisely. End with a line of the form: The answer is: X"
            }
            Famille::Gpqa => {
                "You are an expert scientist. Think step by step, concisely. End with a line of \
                 the form: The answer is: X where X is one of the letters A, B, C, D."
            }
            Famille::Neufs => {
                "Solve the problem. Think step by step, concisely. Then give only the final \
                 answer, in exactly the format asked for, between <answer> and </answer>."
            }
        }
    }
}

/// Comment juger la réponse.
#[derive(Debug, Clone)]
pub enum Correction {
    /// Programme complet : (entrée, sortie attendue). La sortie attendue n'entre jamais
    /// dans le bac à sable.
    EntreeSortie {
        tests: Vec<(String, String)>,
        /// Réponse demandée en Rust (problèmes hors de portée de la vitesse de Python).
        rust: bool,
    },
    /// Module Python et ses tests `unittest`.
    TestsPython {
        module: String,
        tests: String,
        annexes: BTreeMap<String, String>,
        n_tests: usize,
    },
    /// Module Rust et ses tests, réunis dans une fonction `toutes_les_epreuves`.
    TestsRust { tests: String },
    /// Réponse exacte, comparée comme le fait le correcteur officiel de BBEH.
    Bbeh(String),
    /// Lettre du bon choix.
    Lettre(char),
    /// Correcteur officiel de reasoning-gym (question complète enregistrée).
    Neuf { jeton: String },
}

/// Une épreuve.
#[derive(Debug, Clone)]
pub struct Epreuve {
    pub id: String,
    pub famille: Famille,
    /// Difficulté propre à la famille (cote Codeforces, niveau Exercism…), 0 si inconnue.
    pub niveau: i32,
    pub consigne: String,
    pub correction: Correction,
    /// Solution de référence (code seulement) : sert à vérifier le juge, jamais montrée.
    pub solution: String,
    /// Solutions fausses connues : le juge doit les refuser.
    pub fausses: Vec<String>,
}

#[derive(Deserialize)]
struct LigneConcours {
    id: String,
    note: i32,
    enonce: String,
    tests: Vec<(String, String)>,
    /// `rust`, sinon Python.
    #[serde(default)]
    langage: String,
    #[serde(default)]
    solution: String,
    #[serde(default)]
    faux: Vec<String>,
}

#[derive(Deserialize)]
struct LigneCode {
    id: String,
    niveau: i32,
    enonce: String,
    depart: String,
    module: String,
    tests: String,
    #[serde(default)]
    annexes: BTreeMap<String, String>,
    n_tests: usize,
    solution: String,
}

#[derive(Deserialize)]
struct LigneBbeh {
    id: String,
    question: String,
    reponse: String,
}

/// Lit un fichier `.jsonl.gz`. Absent : liste vide.
fn lignes<T: for<'a> Deserialize<'a>>(f: &Path) -> Result<Vec<T>> {
    if !f.is_file() {
        return Ok(Vec::new());
    }
    let mut texte = String::new();
    flate2::read::GzDecoder::new(std::fs::File::open(f)?)
        .read_to_string(&mut texte)
        .with_context(|| format!("décompression de {}", f.display()))?;
    texte
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).with_context(|| format!("ligne de {}", f.display())))
        .collect()
}

fn concours(d: &Path) -> Result<Vec<Epreuve>> {
    Ok(lignes::<LigneConcours>(&d.join("concours.jsonl.gz"))?
        .into_iter()
        .map(|l| Epreuve {
            id: l.id,
            famille: Famille::Concours,
            niveau: l.note,
            consigne: format!(
                "{}\n\nWrite the program in {}.",
                l.enonce.trim(),
                if l.langage == "rust" {
                    "Rust (edition 2024, ```rust block)"
                } else {
                    "Python 3 (```python block)"
                }
            ),
            correction: Correction::EntreeSortie {
                rust: l.langage == "rust",
                tests: l.tests,
            },
            solution: l.solution,
            fausses: l.faux,
        })
        .collect())
}

fn code(d: &Path, fichier: &str, famille: Famille) -> Result<Vec<Epreuve>> {
    Ok(lignes::<LigneCode>(&d.join(fichier))?
        .into_iter()
        .map(|l| {
            let (langage, nom) = if famille == Famille::ExercismRust {
                ("rust", "src/lib.rs".to_owned())
            } else {
                ("python", format!("{}.py", l.module))
            };
            let mut consigne = String::new();
            if famille == Famille::ClassEval {
                consigne.push_str(
                    "Implement every method of this class, following the docstrings exactly.",
                );
            } else {
                consigne.push_str(l.enonce.trim());
            }
            consigne.push_str(&format!(
                "\n\nComplete the file `{nom}`. Keep the given names and signatures:\n\n```{langage}\n{}\n```",
                l.depart.trim()
            ));
            for (n, c) in &l.annexes {
                consigne.push_str(&format!(
                    "\n\nThe file `{n}` is provided (do not repeat it):\n\n```{langage}\n{}\n```",
                    c.trim()
                ));
            }
            Epreuve {
                id: l.id,
                famille,
                niveau: l.niveau,
                consigne,
                correction: if famille == Famille::ExercismRust {
                    Correction::TestsRust { tests: l.tests }
                } else {
                    Correction::TestsPython {
                        module: l.module,
                        tests: l.tests,
                        annexes: l.annexes,
                        n_tests: l.n_tests,
                    }
                },
                solution: l.solution,
                fausses: Vec::new(),
            }
        })
        .collect())
}

fn bbeh(d: &Path) -> Result<Vec<Epreuve>> {
    Ok(lignes::<LigneBbeh>(&d.join("bbeh.jsonl.gz"))?
        .into_iter()
        .map(|l| Epreuve {
            id: l.id,
            famille: Famille::Bbeh,
            niveau: 0,
            consigne: l.question,
            correction: Correction::Bbeh(l.reponse),
            solution: String::new(),
            fausses: Vec::new(),
        })
        .collect())
}

/// Empreinte stable d'un texte (FNV-1a), pour des mélanges toujours identiques.
pub(crate) fn empreinte(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ b as u64).wrapping_mul(0x0100_0000_01b3)
    })
}

/// GPQA Diamond : 198 questions écrites par des doctorants. Ses auteurs demandent de ne pas
/// publier les questions en clair : le fichier est téléchargé sur le PC, jamais mis dans le
/// dépôt.
fn gpqa(d: &Path) -> Result<Vec<Epreuve>> {
    let f = d.join("gpqa_diamond.csv");
    if !f.is_file() {
        return Ok(Vec::new());
    }
    let mut r = csv::Reader::from_path(&f)?;
    let titres = r.headers()?.clone();
    let colonne = |nom: &str| {
        titres
            .iter()
            .position(|t| t == nom)
            .with_context(|| format!("colonne « {nom} » absente de gpqa_diamond.csv"))
    };
    let question = colonne("Question")?;
    let choix = [
        colonne("Correct Answer")?,
        colonne("Incorrect Answer 1")?,
        colonne("Incorrect Answer 2")?,
        colonne("Incorrect Answer 3")?,
    ];
    let mut v = Vec::new();
    for (n, l) in r.records().enumerate() {
        let l = l?;
        let q = l.get(question).unwrap_or("").trim();
        // Place de la bonne réponse : tirée du texte, donc la même à chaque examen.
        let mut ordre = [0usize, 1, 2, 3];
        let mut h = empreinte(q);
        for i in (1..4).rev() {
            h = h.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(1);
            ordre.swap(i, ((h >> 33) % (i as u64 + 1)) as usize);
        }
        let mut consigne = format!("{q}\n");
        let mut bonne = 'A';
        for (place, &o) in ordre.iter().enumerate() {
            let lettre = (b'A' + place as u8) as char;
            consigne.push_str(&format!(
                "\n({lettre}) {}",
                l.get(choix[o]).unwrap_or("").trim()
            ));
            if o == 0 {
                bonne = lettre;
            }
        }
        v.push(Epreuve {
            id: format!("gpqa-{n}"),
            famille: Famille::Gpqa,
            niveau: 0,
            consigne,
            correction: Correction::Lettre(bonne),
            solution: String::new(),
            fausses: Vec::new(),
        });
    }
    Ok(v)
}

/// Charge une famille d'épreuves fixes ([`Famille::Neufs`] : voir [`crate::neufs`]).
pub fn charger(dossier: &Path, famille: Famille) -> Result<Vec<Epreuve>> {
    let mut v = match famille {
        Famille::Concours => concours(dossier)?,
        Famille::ExercismPython => code(dossier, "exercism-python.jsonl.gz", famille)?,
        Famille::ExercismRust => code(dossier, "exercism-rust.jsonl.gz", famille)?,
        Famille::ClassEval => code(dossier, "classeval.jsonl.gz", famille)?,
        Famille::Bbeh => bbeh(dossier)?,
        Famille::Gpqa => gpqa(dossier)?,
        Famille::Neufs => Vec::new(),
    };
    // Par difficulté : un échantillon régulier couvre alors tous les niveaux.
    v.sort_by(|a, b| (a.niveau, &a.id).cmp(&(b.niveau, &b.id)));
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpqa_melange_stable() {
        let d = std::env::temp_dir().join(format!("embryon-gpqa-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(
            d.join("gpqa_diamond.csv"),
            "Question,Correct Answer,Incorrect Answer 1,Incorrect Answer 2,Incorrect Answer 3\n\
             \"Combien\nfont 2+2 ?\",quatre,trois,cinq,six\nAutre ?,oui,non,si,ni\n",
        )
        .unwrap();
        let v = charger(&d, Famille::Gpqa).unwrap();
        let w = charger(&d, Famille::Gpqa).unwrap();
        std::fs::remove_dir_all(&d).ok();
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].consigne, w[0].consigne);
        let Correction::Lettre(l) = v[0].correction else {
            panic!()
        };
        assert!(v[0].consigne.contains(&format!("({l}) quatre")));
    }

    #[test]
    fn identifiants_de_famille() {
        for f in Famille::TOUTES {
            assert_eq!(Famille::depuis_id(f.id()), Some(f));
        }
    }
}
