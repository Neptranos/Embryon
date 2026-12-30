//! La banque d'épreuves : lecture des bancs ouverts rangés dans `exercices/examen/`.
//!
//! Ce dossier est réservé à la mesure. Rien de ce qu'il contient ne doit servir à
//! entraîner Embryon ni à choisir une version pendant la nuit : sinon la note monte sans
//! que l'intelligence suive. Provenance et licences : `data/examen/SOURCES.md`.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use base64::Engine as _;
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
    Photos,
    Documents,
    Videos,
    /// Ce que l'on demande à Embryon au quotidien, pour comparer les façons de décider quand
    /// réfléchir.
    Quotidien,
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
    Documents,
    Videos,
}

impl Domaine {
    pub const TOUS: [Domaine; 8] = [
        Domaine::Code,
        Domaine::Raisonnement,
        Domaine::Sciences,
        Domaine::Francais,
        Domaine::Outils,
        Domaine::Images,
        Domaine::Documents,
        Domaine::Videos,
    ];

    pub fn nom(self) -> &'static str {
        match self {
            Domaine::Code => "code",
            Domaine::Raisonnement => "raisonnement",
            Domaine::Sciences => "sciences",
            Domaine::Francais => "français",
            Domaine::Outils => "outils",
            Domaine::Images => "images",
            Domaine::Documents => "documents",
            Domaine::Videos => "vidéos",
        }
    }
}

impl Famille {
    pub const TOUTES: [Famille; 14] = [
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
        Famille::Photos,
        Famille::Documents,
        Famille::Videos,
        Famille::Quotidien,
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
            Famille::Photos => "photos",
            Famille::Documents => "documents",
            Famille::Videos => "videos",
            Famille::Quotidien => "quotidien",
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
            Famille::Photos => "Photos et figures (BLINK, MathVision)",
            Famille::Documents => {
                "Documents : scans, graphiques, longs textes (DUDE, ChartQAPro, QuALITY, maison)"
            }
            Famille::Videos => "Vidéos (Perception Test)",
            Famille::Quotidien => "Demandes du quotidien, simples et difficiles (maison)",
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
            Famille::Francais | Famille::Quotidien => Domaine::Francais,
            Famille::Outils => Domaine::Outils,
            Famille::Images | Famille::Photos => Domaine::Images,
            Famille::Documents => Domaine::Documents,
            Famille::Videos => Domaine::Videos,
        }
    }

    /// Posée seulement si on la nomme : l'ajouter à l'examen complet changerait sa composition,
    /// et un examen commencé ne pourrait plus reprendre.
    pub fn a_part(self) -> bool {
        self == Famille::Quotidien
    }

    /// Demande-t-elle un lecteur d'images ?
    pub fn visuelle(self) -> bool {
        matches!(
            self.domaine(),
            Domaine::Images | Domaine::Documents | Domaine::Videos
        )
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
            | Famille::Quotidien
            | Famille::Images
            | Famille::Photos
            | Famille::Documents
            | Famille::Videos => 1536,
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
            Famille::Quotidien => {
                "Réponds en français, en allant à l'essentiel. Termine par une ligne de la forme : \
                 La réponse est : X, où X est la réponse seule."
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
            Famille::Photos | Famille::Documents => {
                "Answer the question from the images or the text provided. Think step by step, \
                 concisely. End with a line of the form: The answer is: X where X is only the \
                 letter of the right option or, if there are no options, only the value asked for, \
                 as short as possible."
            }
            Famille::Videos => {
                "The images are frames taken at regular intervals from one video, in order, each \
                 preceded by its time. Think step by step, concisely. End with a line of the form: \
                 The answer is: X where X is the letter of one option."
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
    /// Nombre, à une tolérance relative près (0 : au centième).
    Nombre { valeur: f64, tolerance: f64 },
    /// Appels d'outils attendus, dans n'importe quel ordre : nom de l'outil, puis valeurs
    /// admises de chaque paramètre (`""` : peut manquer). Vide : aucun appel ne convient.
    Appels(Vec<BTreeMap<String, BTreeMap<String, Vec<Value>>>>),
    /// Correcteur officiel de reasoning-gym (question complète enregistrée).
    Neuf { jeton: String },
}

/// Une image jointe à une question.
#[derive(Debug, Clone)]
pub struct Image {
    /// Texte placé juste avant (numéro de page, instant de la vidéo), ou rien.
    pub legende: String,
    /// JPEG, en base64.
    pub jpeg: String,
}

/// Une épreuve.
#[derive(Debug, Clone)]
pub struct Epreuve {
    pub id: String,
    pub famille: Famille,
    /// Difficulté propre à la famille (cote Codeforces, niveau Exercism…), 0 si inconnue.
    pub niveau: i32,
    pub consigne: String,
    /// Images jointes à la question, dans l'ordre.
    pub images: Vec<Image>,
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
            images: Vec::new(),
            outils: Vec::new(),
            correction: c,
            solution: String::new(),
            fausses: Vec::new(),
        }
    }

    /// Images jointes, en JPEG.
    pub fn octets(&self) -> Result<Vec<Vec<u8>>> {
        self.images
            .iter()
            .map(|i| {
                base64::engine::general_purpose::STANDARD
                    .decode(&i.jpeg)
                    .with_context(|| format!("image illisible dans {}", self.id))
            })
            .collect()
    }

    /// Légendes des images, pour un moteur qui reçoit les images avant tout le texte.
    pub fn legendes(&self) -> String {
        self.images
            .iter()
            .enumerate()
            .filter(|(n, i)| {
                !i.legende.is_empty() && i.legende.trim() != format!("Image {}", n + 1)
            })
            .map(|(n, i)| format!("Image {} : {}\n", n + 1, i.legende.trim()))
            .collect()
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
/// Les exercices d'Exercism et de ClassEval étaient d'abord posés sans leurs tests.
pub fn perimee(id: &str) -> bool {
    id.starts_with("exercism-") || id.starts_with("classeval-")
}

/// Longueur des tests de ClassEval montrés au modèle, en caractères.
const TESTS_MONTRES: usize = 12_000;

/// Tests de ClassEval à montrer. Ses descriptions en contredisent parfois les tests (« renvoie
/// True » pour une fonction qui doit renvoyer None) : sans eux, une bonne réponse serait
/// comptée fausse. Trop longs, on garde les premiers de chaque groupe ; `true` s'il en manque.
fn tests_montres(tests: &str) -> (String, bool) {
    let mut parties: Vec<(usize, String)> = vec![(0, String::new())];
    let mut rang = 0;
    for l in tests.lines() {
        if l.starts_with("class ") {
            rang = 0;
            parties.push((0, String::new()));
        } else if l.starts_with("    def test") {
            rang += 1;
            parties.push((rang, String::new()));
        } else if l.starts_with("    def ") || l.starts_with("    @") {
            // Préparation du groupe : toujours montrée.
            parties.push((0, String::new()));
        }
        if let Some((_, p)) = parties.last_mut() {
            p.push_str(l);
            p.push('\n');
        }
    }
    let garder = |n: usize| -> String {
        parties
            .iter()
            .filter(|(r, _)| *r <= n)
            .map(|(_, p)| p.as_str())
            .collect()
    };
    let max = parties.iter().map(|(r, _)| *r).max().unwrap_or(0);
    let n = (1..=max)
        .rev()
        .find(|n| garder(*n).len() <= TESTS_MONTRES)
        .unwrap_or(1);
    (garder(n), n < max)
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
struct LigneQuotidien {
    id: String,
    niveau: i32,
    question: String,
    /// Réponse en nombre, sinon réponses acceptées.
    nombre: Option<f64>,
    /// Écart accepté sur ce nombre, en part de sa valeur.
    #[serde(default)]
    tolerance: f64,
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

/// Ligne des fichiers `photos`, `documents` et `videos` : une image, ou une question qui en
/// cite par leur clé (plusieurs questions peuvent porter sur le même document).
#[derive(Deserialize)]
#[serde(untagged)]
enum LigneVisuelle {
    Image { cle: String, jpeg: String },
    Question(Box<QuestionVisuelle>),
}

#[derive(Deserialize)]
struct QuestionVisuelle {
    id: String,
    question: String,
    images: Vec<String>,
    #[serde(default)]
    legendes: Vec<String>,
    #[serde(default)]
    choix: Vec<String>,
    /// Lettre du bon choix, sinon nombre attendu, sinon réponses acceptées.
    #[serde(default)]
    reponse: Option<char>,
    #[serde(default)]
    nombre: Option<f64>,
    #[serde(default)]
    tolerance: f64,
    #[serde(default)]
    acceptees: Vec<String>,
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
            images: Vec::new(),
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
        .map(|mut l| {
            if famille == Famille::ClassEval {
                (l.montres, l.partiel) = tests_montres(&l.tests);
                l.id = l.id.replace("classeval-", "classe-");
            }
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
                images: Vec::new(),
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

/// La question, suivie de ses choix.
fn avec_choix(mut question: String, choix: &[String]) -> String {
    for (lettre, c) in ('A'..).zip(choix) {
        question.push_str(if lettre == 'A' { "\n\n" } else { "\n" });
        question.push_str(&format!("({lettre}) {c}"));
    }
    question
}

fn francais(d: &Path) -> Result<Vec<Epreuve>> {
    Ok(lignes::<LigneFrancais>(&d.join("francais.jsonl.gz"))?
        .into_iter()
        .map(|l| {
            let consigne = avec_choix(l.question, &l.choix);
            let correction = match l.reponse {
                Some(r) => Correction::Lettre(r),
                None => Correction::Courte(l.acceptees),
            };
            Epreuve::nouvelle(l.id, Famille::Francais, consigne, correction)
        })
        .collect())
}

/// Demandes simples (niveau 0) et difficiles (niveau 1), faites par
/// `scripts/dev/questions-quotidien.py`.
fn quotidien(d: &Path) -> Result<Vec<Epreuve>> {
    Ok(lignes::<LigneQuotidien>(&d.join("quotidien.jsonl.gz"))?
        .into_iter()
        .map(|l| {
            let correction = match l.nombre {
                Some(valeur) => Correction::Nombre {
                    valeur,
                    tolerance: l.tolerance,
                },
                None => Correction::Courte(l.acceptees),
            };
            Epreuve {
                niveau: l.niveau,
                ..Epreuve::nouvelle(l.id, Famille::Quotidien, l.question, correction)
            }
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
            images: vec![Image {
                legende: String::new(),
                jpeg: l.image,
            }],
            ..Epreuve::nouvelle(
                l.id,
                Famille::Images,
                "Answer the question shown in this image.".into(),
                Correction::Lettre(l.reponse),
            )
        })
        .collect())
}

fn visuelles(d: &Path, fichier: &str, famille: Famille) -> Result<Vec<Epreuve>> {
    let (mut jpegs, mut questions) = (BTreeMap::new(), Vec::new());
    for l in lignes::<LigneVisuelle>(&d.join(fichier))? {
        match l {
            LigneVisuelle::Image { cle, jpeg } => {
                jpegs.insert(cle, jpeg);
            }
            LigneVisuelle::Question(q) => questions.push(*q),
        }
    }
    questions
        .into_iter()
        .map(|q| {
            let mut legendes = q.legendes.into_iter();
            let images = q
                .images
                .iter()
                .map(|cle| {
                    Ok(Image {
                        legende: legendes.next().unwrap_or_default(),
                        jpeg: jpegs
                            .get(cle)
                            .with_context(|| format!("{} : image {cle} absente", q.id))?
                            .clone(),
                    })
                })
                .collect::<Result<_>>()?;
            let correction = match (q.reponse, q.nombre) {
                (Some(l), _) => Correction::Lettre(l),
                (None, Some(valeur)) => Correction::Nombre {
                    valeur,
                    tolerance: q.tolerance,
                },
                (None, None) => Correction::Courte(q.acceptees),
            };
            let consigne = avec_choix(q.question, &q.choix);
            Ok(Epreuve {
                images,
                ..Epreuve::nouvelle(q.id, famille, consigne, correction)
            })
        })
        .collect()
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
        Famille::Quotidien => quotidien(dossier)?,
        Famille::Outils => outils(dossier)?,
        Famille::Images => images(dossier)?,
        Famille::Photos => visuelles(dossier, "photos.jsonl.gz", famille)?,
        Famille::Documents => visuelles(dossier, "documents.jsonl.gz", famille)?,
        Famille::Videos => visuelles(dossier, "videos.jsonl.gz", famille)?,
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
    fn tests_de_classes_montres() {
        let groupe = |c: &str, n: usize| {
            let t: String = (0..n)
                .map(|i| format!("    def test_{i}(self):\n        {}\n\n", "x".repeat(400)))
                .collect();
            format!("class {c}(unittest.TestCase):\n    def setUp(self):\n        pass\n\n{t}")
        };
        let court = format!("import unittest\n\n{}", groupe("A", 3));
        assert_eq!(tests_montres(&court), (court.clone(), false));
        let long = format!("import unittest\n\n{}{}", groupe("A", 40), groupe("B", 2));
        let (t, partiel) = tests_montres(&long);
        assert!(partiel && t.len() <= TESTS_MONTRES, "{}", t.len());
        assert!(t.contains("class B") && t.matches("def setUp").count() == 2);
        assert!(t.matches("def test_").count() > 20);
    }

    #[test]
    fn identifiants_de_famille() {
        for f in Famille::TOUTES {
            assert_eq!(Famille::depuis_id(f.id()), Some(f));
        }
    }
}
