//! Recettes de données : Embryon décrit elle-même un jeu de données libre trouvé en ligne, pour
//! **n'importe quel sujet**, et un lecteur générique en fait des exercices vérifiables.
//!
//! Comme pour les langages, c'est une petite recette TOML qu'elle rédige après recherche
//! (`exercices/donnees/<id>.toml`) : où est le jeu, sa licence, quel champ est la question,
//! lequel la réponse, et comment vérifier (nombre, texte exact, choix). Aucun jeu n'est codé à
//! la main ici. Le téléchargement passe par `scripts/windows/donnees.ps1` (données seulement,
//! jamais de programme), avec la carte d'accord tant que `[evolution] donnees_sans_accord`
//! est faux.
//!
//! Une part fixe de chaque jeu (un sur cinq, tirée par empreinte) devient **son examen à elle**
//! pour mesurer ses progrès sur l'objectif : jamais pratiquée ni apprise. Les questions qui
//! ressemblent à l'examen d'Embryon (`exercices/examen/`) sont écartées.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::exemple::{Exemple, Message, Verification};
use crate::{objectifs::identifiant, Generateur};

/// Dossier des recettes et des données (sous `exercices/`).
pub const DOSSIER: &str = "donnees";

/// Comment vérifier une réponse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Controle {
    /// Le dernier nombre de la réponse vaut le nombre attendu.
    Nombre,
    /// La réponse finale est le texte attendu (casse, accents et ponctuation ignorés).
    Texte,
    /// Une lettre (A, B, C…) parmi des choix.
    Choix,
}

/// Où trouver le jeu sur Hugging Face (API des lignes, sans programme).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hf {
    pub dataset: String,
    #[serde(default = "defaut_config")]
    pub config: String,
    #[serde(default = "defaut_split")]
    pub split: String,
    /// Lignes au plus (place sur le disque).
    #[serde(default = "defaut_lignes")]
    pub lignes: usize,
}

fn defaut_config() -> String {
    "default".into()
}
fn defaut_split() -> String {
    "train".into()
}
fn defaut_lignes() -> usize {
    5_000
}

/// Quels champs lire.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Champs {
    pub question: String,
    pub reponse: String,
    /// Liste des choix (QCM), si la question en a.
    #[serde(default)]
    pub choix: String,
    /// La réponse attendue est ce qui suit ce séparateur (ex. `####`).
    #[serde(default)]
    pub apres: String,
}

/// Une recette de données.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recette {
    pub id: String,
    /// Sujet, en clair (devient le domaine de l'expert s'il y en a un).
    pub sujet: String,
    /// Licence lue sur la page du jeu.
    pub licence: String,
    /// Page où elle l'a lue.
    pub page: String,
    pub hf: Hf,
    pub champs: Champs,
    pub controle: Controle,
}

impl Recette {
    /// Lit une recette et vérifie qu'elle est acceptable : licence libre (NC/ND selon le
    /// réglage), identifiant propre, jamais un jeu d'examen.
    pub fn lire(texte: &str, reglage: crate::sources::Reglage) -> Result<Self> {
        let mut r: Recette = toml::from_str(texte).context("recette de données illisible")?;
        r.id = identifiant(&r.id);
        if r.id.is_empty() {
            bail!("recette sans identifiant");
        }
        let licence = crate::sources::lire_licence(&r.licence);
        let licence = if licence == crate::sources::Licence::Inconnue {
            // Noms courts (« MIT », « Apache-2.0 », « CC-BY-4.0 ») : relus comme mention.
            crate::sources::lire_licence(&format!(
                "{} license cc {}",
                r.licence,
                r.licence.replace('-', " ")
            ))
        } else {
            licence
        };
        if let Err(e) = licence.acceptable(reglage) {
            bail!("{} : {e}", r.licence);
        }
        if crate::objectifs::vise_l_examen(&format!("{} {} {}", r.id, r.hf.dataset, r.sujet)) {
            bail!("jeu d'examen : jamais appris");
        }
        if r.champs.question.trim().is_empty() || r.champs.reponse.trim().is_empty() {
            bail!("champs question et réponse obligatoires");
        }
        r.hf.lignes = r.hf.lignes.clamp(1, 100_000);
        Ok(r)
    }

    /// Fichier de données téléchargé.
    pub fn fichier(&self, exercices: &Path) -> PathBuf {
        exercices.join(DOSSIER).join(format!("{}.jsonl", self.id))
    }
}

/// Recettes présentes dans `exercices/donnees/` (les illisibles ou refusées sont sautées).
pub fn recettes(exercices: &Path, reglage: crate::sources::Reglage) -> Vec<Recette> {
    let Ok(d) = std::fs::read_dir(exercices.join(DOSSIER)) else {
        return Vec::new();
    };
    let mut v: Vec<Recette> = d
        .flatten()
        .map(|f| f.path())
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .filter_map(|p| {
            match std::fs::read_to_string(&p)
                .map_err(anyhow::Error::from)
                .and_then(|t| Recette::lire(&t, reglage))
            {
                Ok(r) => Some(r),
                Err(e) => {
                    tracing::warn!("{} : {e:#}", p.display());
                    None
                }
            }
        })
        .collect();
    v.sort_by(|a, b| a.id.cmp(&b.id));
    v
}

/// Une question tirée d'un jeu.
#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    pub id: String,
    pub enonce: String,
    pub attendu: String,
    /// Fait partie de son examen à elle (jamais pratiquée).
    pub mesure: bool,
}

fn champ(v: &Value, nom: &str) -> Option<String> {
    match v.get(nom)? {
        Value::String(s) => Some(s.clone()),
        Value::Null => None,
        autre => Some(autre.to_string()),
    }
}

/// Lit les questions d'un fichier JSONL selon la recette ; écarte celles qui ressemblent à
/// l'examen d'Embryon.
pub fn questions(
    r: &Recette,
    texte: &str,
    examen: Option<&crate::decontamination::Index>,
) -> Vec<Question> {
    let mut v = Vec::new();
    for (i, l) in texte.lines().filter(|l| !l.trim().is_empty()).enumerate() {
        let Ok(j) = serde_json::from_str::<Value>(l) else {
            continue;
        };
        // Lignes de l'API de Hugging Face : {"row": {...}}.
        let j = j.get("row").cloned().unwrap_or(j);
        let (Some(mut q), Some(mut a)) =
            (champ(&j, &r.champs.question), champ(&j, &r.champs.reponse))
        else {
            continue;
        };
        if !r.champs.apres.is_empty() {
            if let Some((_, fin)) = a.rsplit_once(&r.champs.apres) {
                a = fin.trim().to_string();
            }
        }
        if !r.champs.choix.is_empty() {
            if let Some(Value::Array(c)) = j.get(&r.champs.choix) {
                for (k, x) in c.iter().enumerate() {
                    let lettre = (b'A' + k as u8) as char;
                    let t = x
                        .as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| x.to_string());
                    q.push_str(&format!("\n{lettre}. {t}"));
                }
                // Réponse donnée par son numéro : convertie en lettre.
                if let Ok(n) = a.trim().parse::<u8>() {
                    if (n as usize) < c.len() {
                        a = ((b'A' + n) as char).to_string();
                    }
                }
            }
        }
        if q.chars().count() > 6_000 || a.trim().is_empty() {
            continue;
        }
        if examen.is_some_and(|x| x.contamine(&q)) {
            continue;
        }
        let id = format!("{}#{i}", r.id);
        let mesure = crate::concours::empreinte(&id) % 5 == 0;
        v.push(Question {
            id,
            enonce: q,
            attendu: a.trim().to_string(),
            mesure,
        });
    }
    v
}

fn plier(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c if c.is_alphanumeric() => c,
            _ => ' ',
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn nombres(s: &str) -> Vec<f64> {
    // « 1 000 » : espace de milliers retirée.
    let c: Vec<char> = s.chars().collect();
    let mut t = String::new();
    for i in 0..c.len() {
        let espace = matches!(c[i], ' ' | '\u{a0}' | '\u{202f}');
        let milliers = espace
            && i > 0
            && c[i - 1].is_ascii_digit()
            && c.len() > i + 3
            && c[i + 1..=i + 3].iter().all(|x| x.is_ascii_digit())
            && c.get(i + 4).is_none_or(|x| !x.is_ascii_digit());
        if !milliers {
            t.push(c[i]);
        }
    }
    let mut v = Vec::new();
    let mut cur = String::new();
    for ch in t.chars().chain(std::iter::once(' ')) {
        let suite =
            ch.is_ascii_digit() || ((ch == '.' || ch == ',') && !cur.is_empty() && cur != "-");
        if suite || (ch == '-' && cur.is_empty()) {
            cur.push(if ch == ',' { '.' } else { ch });
        } else {
            if let Ok(x) = cur.trim_end_matches('.').parse::<f64>() {
                v.push(x);
            }
            cur.clear();
            if ch == '-' {
                cur.push('-');
            }
        }
    }
    v
}

/// Réponse finale : ce qui suit « Réponse : » sur la dernière ligne qui en a, sinon la
/// dernière ligne.
pub fn finale(reponse: &str) -> String {
    for l in reponse.lines().rev() {
        let b = l.to_lowercase();
        for m in [
            "réponse finale :",
            "réponse :",
            "reponse :",
            "answer:",
            "réponse:",
        ] {
            if let Some(i) = b.find(m) {
                return l[i + m.len()..].trim().to_string();
            }
        }
    }
    reponse
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim()
        .to_string()
}

/// La réponse du modèle est-elle juste ?
pub fn verifier(controle: Controle, attendu: &str, reponse: &str) -> bool {
    let f = finale(reponse);
    match controle {
        Controle::Nombre => match (nombres(attendu).last(), nombres(&f).last()) {
            (Some(a), Some(b)) => (a - b).abs() <= 1e-6 * a.abs().max(1.0),
            _ => false,
        },
        Controle::Texte => plier(&f) == plier(attendu),
        Controle::Choix => {
            let lettre = |s: &str| {
                s.trim()
                    .trim_start_matches(['(', '['])
                    .chars()
                    .next()
                    .filter(|c| c.is_ascii_alphabetic())
                    .map(|c| c.to_ascii_uppercase())
            };
            lettre(&f).is_some() && lettre(&f) == lettre(attendu)
        }
    }
}

/// Consigne donnée avec chaque question.
pub const SYSTEME: &str = "Tu es Embryon. Réfléchis brièvement, puis écris ta réponse finale \
sur la dernière ligne, sous la forme « Réponse : … ».";

/// Résultat d'une séance sur un jeu.
#[derive(Debug, Default)]
pub struct Bilan {
    /// Réussites vérifiées, prêtes pour l'expert du domaine (questions hors mesure seulement).
    pub exemples: Vec<Exemple>,
    /// Questions pratiquées.
    pub pratiquees: usize,
    /// Score sur son examen à elle (s'il a été passé).
    pub mesure: Option<(f64, usize)>,
}

/// Combien de questions : pratique (hors mesure), puis son examen à elle.
#[derive(Debug, Clone, Copy)]
pub struct Quantites {
    pub pratique: usize,
    pub mesure: usize,
}

/// S'exerce (hors mesure), garde ses réussites vérifiées comme exemples (rejet des réponses
/// fausses), puis passe son examen à elle.
pub fn seance(
    gen: &mut dyn Generateur,
    r: &Recette,
    questions: &[Question],
    domaine: &str,
    n: Quantites,
    jour: &str,
    arret: &dyn Fn() -> bool,
) -> Result<Bilan> {
    let mut b = Bilan::default();
    let graine = crate::concours::empreinte(jour);
    let mut pratique: Vec<&Question> = questions.iter().filter(|q| !q.mesure).collect();
    pratique.sort_by_key(|q| crate::concours::empreinte(&q.id) ^ graine);
    for q in pratique.into_iter().take(n.pratique) {
        if arret() {
            break;
        }
        let rep = gen.repondre(SYSTEME, &[Message::user(&q.enonce)], 0.7, 700)?;
        b.pratiquees += 1;
        if verifier(r.controle, &q.attendu, &rep) {
            b.exemples.push(Exemple {
                domaine: domaine.to_string(),
                messages: vec![Message::user(&q.enonce), Message::assistant(rep)],
                verification: Verification::SourceFiable,
                origine: format!("{} ({}, {})", q.id, r.hf.dataset, r.licence),
                date: jour.to_string(),
            });
        }
    }
    let mesure: Vec<&Question> = questions
        .iter()
        .filter(|q| q.mesure)
        .take(n.mesure)
        .collect();
    if !mesure.is_empty() && !arret() {
        let mut bons = 0;
        for q in &mesure {
            let rep = gen.repondre(SYSTEME, &[Message::user(&q.enonce)], 0.0, 700)?;
            bons += verifier(r.controle, &q.attendu, &rep) as usize;
        }
        b.mesure = Some((bons as f64 / mesure.len() as f64, mesure.len()));
    }
    Ok(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECETTE: &str = r#####"
id = "Calcul GSM"
sujet = "problèmes d'arithmétique"
licence = "MIT"
page = "https://huggingface.co/datasets/openai/gsm8k"
controle = "nombre"
[hf]
dataset = "openai/gsm8k"
config = "main"
[champs]
question = "question"
reponse = "answer"
apres = "####"
"#####;

    #[test]
    fn recette_et_licence() {
        let def = crate::sources::Reglage::default();
        let r = Recette::lire(RECETTE, def).unwrap();
        assert_eq!(r.id, "calcul-gsm");
        assert_eq!(r.hf.split, "train");
        assert!(Recette::lire(&RECETTE.replace("\"MIT\"", "\"CC BY-NC 4.0\""), def).is_err());
        assert!(Recette::lire(&RECETTE.replace("\"MIT\"", "\"CC-BY-4.0\""), def).is_ok());
        assert!(Recette::lire(
            &RECETTE.replace(
                "openai/gsm8k\"\nconfig",
                "openai/openai_humaneval\"\nconfig"
            ),
            def
        )
        .is_err());
    }

    #[test]
    fn verification() {
        assert!(verifier(
            Controle::Nombre,
            "72",
            "Elle en vend 48 puis 24.\nRéponse : 72"
        ));
        assert!(verifier(Controle::Nombre, "1 000", "Réponse : 1000 €"));
        assert!(verifier(Controle::Nombre, "3,5", "Réponse : 3.5"));
        assert!(!verifier(Controle::Nombre, "72", "Réponse : 71"));
        assert!(verifier(Controle::Texte, "Canberra", "Réponse : canberra."));
        assert!(verifier(
            Controle::Choix,
            "B",
            "C'est la deuxième.\nRéponse : (b)"
        ));
        assert!(!verifier(Controle::Choix, "B", "Réponse : je ne sais pas"));
    }

    struct Calcul;
    impl Generateur for Calcul {
        fn repondre(&mut self, _: &str, m: &[Message], _: f32, _: usize) -> Result<String> {
            // Juste une fois sur deux : la longueur de la question décide.
            let q = &m.last().unwrap().content;
            Ok(if q.len() % 2 == 0 {
                "Réponse : 4".into()
            } else {
                "Réponse : 5".into()
            })
        }
        fn perte(&mut self, _: &[Message]) -> Result<f64> {
            Ok(0.0)
        }
    }

    #[test]
    fn seance_et_mesure_a_part() {
        let r = Recette::lire(RECETTE, crate::sources::Reglage::default()).unwrap();
        let mut texte = String::new();
        for i in 0..40 {
            let q = format!("Combien font 2 + 2 ?{}", " ".repeat(i % 2));
            texte.push_str(
                &serde_json::json!({"row": {"question": q, "answer": "2+2=4\n#### 4"}}).to_string(),
            );
            texte.push('\n');
        }
        let qs = questions(&r, &texte, None);
        assert_eq!(qs.len(), 40);
        let n_mesure = qs.iter().filter(|q| q.mesure).count();
        assert!(n_mesure > 0 && n_mesure < 20);
        let b = seance(
            &mut Calcul,
            &r,
            &qs,
            "calcul",
            Quantites {
                pratique: 100,
                mesure: 50,
            },
            "2026-12-26",
            &|| false,
        )
        .unwrap();
        assert_eq!(
            b.pratiquees,
            40 - n_mesure,
            "son examen n'est jamais pratiqué"
        );
        assert!(b
            .exemples
            .iter()
            .all(|e| e.messages[1].content.contains('4')));
        assert!(b.exemples.iter().all(|e| !qs
            .iter()
            .any(|q| q.mesure && q.enonce == e.messages[0].content && q.id == e.origine)));
        let (score, n) = b.mesure.unwrap();
        assert_eq!(n, n_mesure);
        assert!((0.0..=1.0).contains(&score));
    }
}
