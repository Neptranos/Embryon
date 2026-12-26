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
use serde_json::Value;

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
    Francais,
    Outils,
    Images,
}

/// Ce que mesure une famille. La polyvalence donne le même poids à chaque domaine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Domaine {
    Code,
    Raisonnement,
    Sciences,
    Francais,
    Outils,
    Images,
}

impl Domaine {
    pub const TOUS: [Domaine; 6] = [
        Domaine::Code,
        Domaine::Raisonnement,
        Domaine::Sciences,
        Domaine::Francais,
        Domaine::Outils,
        Domaine::Images,
    ];

    pub fn nom(self) -> &'static str {
        match self {
            Domaine::Code => "code",
            Domaine::Raisonnement => "raisonnement",
            Domaine::Sciences => "sciences",
            Domaine::Francais => "français",
            Domaine::Outils => "outils",
            Domaine::Images => "images",
        }
    }
}

impl Famille {
    pub const TOUTES: [Famille; 10] = [
        Famille::Concours,
        Famille::ExercismPython,
        Famille::ExercismRust,
        Famille::ClassEval,
        Famille::Bbeh,
        Famille::Gpqa,
        Famille::Neufs,
        Famille::Francais,
        Famille::Outils,
        Famille::Images,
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
            Famille::Francais => "francais",
            Famille::Outils => "outils",
            Famille::Images => "images",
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
            Famille::Francais => "Français : savoirs et langue (MMLU-ProX, questions maison)",
            Famille::Outils => "Choix et appel d'outils (BFCL)",
            Famille::Images => "Lecture d'écran et d'images (MMMU-Pro)",
        }
    }

    pub fn domaine(self) -> Domaine {
        match self {
            Famille::Concours
            | Famille::ExercismPython
            | Famille::ExercismRust
            | Famille::ClassEval => Domaine::Code,
            Famille::Bbeh | Famille::Neufs => Domaine::Raisonnement,
            Famille::Gpqa => Domaine::Sciences,
            Famille::Francais => Domaine::Francais,
            Famille::Outils => Domaine::Outils,
            Famille::Images => Domaine::Images,
        }
    }

    /// Est-ce du code ?
    pub fn code(self) -> bool {
        self.domaine() == Domaine::Code
    }

    /// Longueur maximale d'une réponse, raisonnement écrit compris.
    pub fn max_tokens(self) -> usize {
        match self {
            Famille::Concours => 3072,
            Famille::ExercismPython | Famille::ExercismRust | Famille::ClassEval => 2560,
            Famille::Bbeh
            | Famille::Gpqa
            | Famille::Neufs
            | Famille::Francais
            | Famille::Images => 1536,
            Famille::Outils => 1024,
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
            Famille::Francais => {
                "Réponds en français. Réfléchis étape par étape, brièvement. Termine par une ligne \
                 de la forme : La réponse est : X, où X est la réponse seule (la lettre, s'il y a \
                 des choix)."
            }
            Famille::Outils => {
                "You can call the tools provided. Call every tool needed to answer the request, \
                 several at once if necessary, using only values given or clearly implied by the \
                 user. If no tool can answer the request, do not call any: say so in one sentence."
            }
            Famille::Images => {
                "The image shows a question with its options. Think step by step, concisely. End \
                 with a line of the form: The answer is: X where X is the letter of one option."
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
    /// Réponse courte : l'une de celles-ci, sans tenir compte des majuscules.
    Courte(Vec<String>),
    /// Appels d'outils attendus, dans n'importe quel ordre : nom de l'outil, puis valeurs
    /// admises de chaque paramètre (`""` : peut manquer). Vide : aucun appel ne convient.
    Appels(Vec<BTreeMap<String, BTreeMap<String, Vec<Value>>>>),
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
    /// Image jointe à la question (JPEG, en base64).
    pub image: Option<String>,
    /// Outils proposés, au format JSON d'OpenAI.
    pub outils: Vec<Value>,
    pub correction: Correction,
    /// Solution de référence (code seulement) : sert à vérifier le juge, jamais montrée.
    pub solution: String,
    /// Solutions fausses connues : le juge doit les refuser.
    pub fausses: Vec<String>,
}

impl Epreuve {
    /// Une question sans image ni outil.
    pub fn nouvelle(id: String, famille: Famille, consigne: String, c: Correction) -> Self {
        Self {
            id,
            famille,
            niveau: 0,
            consigne,
            image: None,
            outils: Vec::new(),
            correction: c,
            solution: String::new(),
            fausses: Vec::new(),
        }
    }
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
    /// Tests montrés au modèle : l'énoncé d'Exercism ne dit pas tout ce qu'ils exigent
    /// (types, noms à exporter, messages d'erreur).
    #[serde(default)]
    montres: String,
    /// Il y en a d'autres, du même genre.
    #[serde(default)]
    partiel: bool,
}

/// Question retirée ou reformulée depuis : une réponse déjà enregistrée ne compte plus.
/// Les exercices d'Exercism étaient d'abord posés sans leurs tests.
pub fn perimee(id: &str) -> bool {
    id.starts_with("exercism-")
}

#[derive(Deserialize)]
struct LigneBbeh {
    id: String,
    question: String,
    reponse: String,
}

#[derive(Deserialize)]
struct LigneFrancais {
    id: String,
    question: String,
    /// Choix proposés et lettre du bon, sinon réponses acceptées.
    #[serde(default)]
    choix: Vec<String>,
    #[serde(default)]
    reponse: Option<char>,
    #[serde(default)]
    acceptees: Vec<String>,
}

#[derive(Deserialize)]
struct Message {
    role: String,
    content: String,
}

#[derive(Deserialize)]
struct LigneOutils {
    id: String,
    messages: Vec<Message>,
    outils: Vec<Value>,
    appels: Vec<BTreeMap<String, BTreeMap<String, Vec<Value>>>>,
}

#[derive(Deserialize)]
struct LigneImage {
    id: String,
    image: String,
    reponse: char,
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
            image: None,
            outils: Vec::new(),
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
            if !l.montres.is_empty() {
                consigne.push_str(&format!(
                    "\n\nYour code must pass these tests{}:\n\n```{langage}\n{}\n```",
                    if l.partiel {
                        " and others of the same kind"
                    } else {
                        ""
                    },
                    l.montres.trim()
                ));
            }
            Epreuve {
                id: l.id,
                famille,
                niveau: l.niveau,
                consigne,
                image: None,
                outils: Vec::new(),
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
        .map(|l| Epreuve::nouvelle(l.id, Famille::Bbeh, l.question, Correction::Bbeh(l.reponse)))
        .collect())
}

fn francais(d: &Path) -> Result<Vec<Epreuve>> {
    Ok(lignes::<LigneFrancais>(&d.join("francais.jsonl.gz"))?
        .into_iter()
        .map(|l| {
            let mut consigne = l.question;
            for (lettre, c) in ('A'..).zip(&l.choix) {
                consigne.push_str(if lettre == 'A' { "\n\n" } else { "\n" });
                consigne.push_str(&format!("({lettre}) {c}"));
            }
            let correction = match l.reponse {
                Some(r) => Correction::Lettre(r),
                None => Correction::Courte(l.acceptees),
            };
            Epreuve::nouvelle(l.id, Famille::Francais, consigne, correction)
        })
        .collect())
}

fn outils(d: &Path) -> Result<Vec<Epreuve>> {
    Ok(lignes::<LigneOutils>(&d.join("outils.jsonl.gz"))?
        .into_iter()
        .map(|l| {
            // Quelques questions ont leur propre consigne système : elle précède la demande.
            let consigne = l
                .messages
                .iter()
                .filter(|m| m.role == "system")
                .chain(l.messages.iter().filter(|m| m.role != "system"))
                .map(|m| m.content.trim())
                .collect::<Vec<_>>()
                .join("\n\n");
            Epreuve {
                outils: l.outils,
                ..Epreuve::nouvelle(
                    l.id,
                    Famille::Outils,
                    consigne,
                    Correction::Appels(l.appels),
                )
            }
        })
        .collect())
}

fn images(d: &Path) -> Result<Vec<Epreuve>> {
    Ok(lignes::<LigneImage>(&d.join("images.jsonl.gz"))?
        .into_iter()
        .map(|l| Epreuve {
            image: Some(l.image),
            ..Epreuve::nouvelle(
                l.id,
                Famille::Images,
                "Answer the question shown in this image.".into(),
                Correction::Lettre(l.reponse),
            )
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
        v.push(Epreuve::nouvelle(
            format!("gpqa-{n}"),
            Famille::Gpqa,
            consigne,
            Correction::Lettre(bonne),
        ));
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
        Famille::Francais => francais(dossier)?,
        Famille::Outils => outils(dossier)?,
        Famille::Images => images(dossier)?,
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
