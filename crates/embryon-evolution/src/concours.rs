//! Problèmes de programmation compétitive, vérifiés par des tests d'entrée / sortie.
//!
//! Sources libres reconnues, choisies pour leurs tests fiables (2026-12-25) :
//! - **TACO-verified** (`likaixin/TACO-verified`, MIT) : 12 898 problèmes du jeu
//!   d'entraînement de TACO (Codeforces, CodeChef, AtCoder, Codewars…), dont on n'a gardé
//!   que ceux qu'au moins une solution passe entièrement ;
//! - **rStar-Coder** (`microsoft/rStar-Coder`, CC BY 4.0, Microsoft, NeurIPS 2025) :
//!   problèmes synthétiques dont les tests ont été validés par vérification croisée de
//!   plusieurs solutions (`synthetic_rl_testcase`).
//!
//! Deux formes de tests :
//! - **entrée standard** : le programme lit l'entrée et écrit le résultat ; on compare
//!   mot à mot (espaces et retours à la ligne ignorés, comme les juges en ligne) ;
//! - **fonction** (Codewars) : `fn_name(*arguments)` doit renvoyer la valeur attendue.
//!
//! Les énoncés ne dépendent d'aucun langage : ils pourront servir à Rust et aux langages
//! appris dès que le bac à sable saura fournir une entrée standard par test.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::code::{Exercice, Genre, Langage, Partie, Source};

/// Tests gardés au plus par problème (le programme entier a 10 s).
pub const TESTS_MAX: usize = 8;
/// Taille maximale d'une entrée ou d'une sortie (caractères).
const TAILLE_MAX: usize = 4000;
/// Part des problèmes réservée au banc de la nuit (jamais apprise), en pourcents.
pub const PART_BANC: u64 = 15;

/// Tests d'un problème (rangés en JSON dans `Exercice::tests`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cas {
    /// Nom de la fonction à appeler (forme « fonction »), vide pour l'entrée standard.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub fonction: String,
    /// (entrée, sortie attendue) : texte brut pour l'entrée standard ; liste d'arguments
    /// et valeur en JSON pour une fonction.
    pub tests: Vec<(Value, Value)>,
}

/// Ligne de TACO-verified (champs gardés par le script de téléchargement).
#[derive(Deserialize)]
struct LigneTaco {
    id: Value,
    question: String,
    #[serde(default)]
    solutions: Vec<String>,
    #[serde(default)]
    starter_code: String,
    input_output: String,
}

/// Ligne de rStar-Coder `synthetic_rl_testcase`.
#[derive(Deserialize)]
struct LigneRStar {
    question_id: Value,
    question: String,
    /// Liste JSON encodée en texte.
    inputs: Value,
    outputs: Value,
}

/// Ligne trop longue pour être lue (tests énormes) : écartée sans être analysée.
pub const LIGNE_MAX: usize = 4 << 20;

/// Lit un fichier JSONL ligne par ligne, sans le charger d'un bloc (TACO-verified pèse
/// ~1,4 Go) : seules les lignes gardées restent en mémoire.
pub fn charger_fichier(
    chemin: &std::path::Path,
    mut ligne: impl FnMut(&str) -> Result<Option<Exercice>>,
) -> Result<Vec<Exercice>> {
    use std::io::{BufRead, Read};
    let f = std::fs::File::open(chemin)
        .with_context(|| format!("ouverture de {}", chemin.display()))?;
    let mut lecteur = std::io::BufReader::with_capacity(1 << 20, f);
    let mut v = Vec::new();
    let mut tampon = Vec::new();
    let mut trop_longues = 0usize;
    loop {
        tampon.clear();
        // Lecture bornée : au-delà de LIGNE_MAX, le reste de la ligne est sauté.
        let n = (&mut lecteur)
            .take(LIGNE_MAX as u64 + 1)
            .read_until(b'\n', &mut tampon)?;
        if n == 0 {
            break;
        }
        if tampon.len() > LIGNE_MAX && tampon.last() != Some(&b'\n') {
            trop_longues += 1;
            let mut poubelle = Vec::new();
            loop {
                poubelle.clear();
                let k = (&mut lecteur)
                    .take(LIGNE_MAX as u64)
                    .read_until(b'\n', &mut poubelle)?;
                if k == 0 || poubelle.last() == Some(&b'\n') {
                    break;
                }
            }
            continue;
        }
        let l = String::from_utf8_lossy(&tampon);
        if l.trim().is_empty() {
            continue;
        }
        if let Some(ex) = ligne(&l)? {
            v.push(ex);
        }
    }
    if trop_longues > 0 {
        tracing::info!(
            "{} : {trop_longues} problèmes aux tests énormes écartés",
            chemin.display()
        );
    }
    Ok(v)
}

/// Une ligne de TACO-verified.
pub fn ligne_taco(l: &str) -> Result<Option<Exercice>> {
    let t: LigneTaco = serde_json::from_str(l).context("ligne TACO invalide")?;
    let Ok(io) = serde_json::from_str::<Value>(&t.input_output) else {
        return Ok(None);
    };
    let fonction = io
        .get("fn_name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let (Some(ins), Some(outs)) = (
        io.get("inputs").and_then(Value::as_array),
        io.get("outputs").and_then(Value::as_array),
    ) else {
        return Ok(None);
    };
    let id = format!("taco-{}", texte_de(&t.id));
    Ok(construire(
        id,
        Source::Taco,
        t.question,
        t.starter_code,
        fonction,
        ins,
        outs,
        t.solutions.into_iter().next().unwrap_or_default(),
    ))
}

/// Lit TACO-verified (texte entier ; pour le fichier, [`charger_fichier`]).
pub fn charger_taco(texte: &str) -> Result<Vec<Exercice>> {
    let mut v = Vec::new();
    for l in texte.lines().filter(|l| !l.trim().is_empty()) {
        v.extend(ligne_taco(l)?);
    }
    Ok(v)
}

/// Une ligne de rStar-Coder.
pub fn ligne_rstar(l: &str) -> Result<Option<Exercice>> {
    Ok(charger_rstar(l)?.pop())
}

/// Lit rStar-Coder (`synthetic_rl_testcase`).
pub fn charger_rstar(texte: &str) -> Result<Vec<Exercice>> {
    let mut v = Vec::new();
    for l in texte.lines().filter(|l| !l.trim().is_empty()) {
        let r: LigneRStar = serde_json::from_str(l).context("ligne rStar-Coder invalide")?;
        let liste = |x: &Value| -> Option<Vec<Value>> {
            match x {
                Value::Array(a) => Some(a.clone()),
                Value::String(s) => serde_json::from_str::<Vec<Value>>(s).ok(),
                _ => None,
            }
        };
        let (Some(ins), Some(outs)) = (liste(&r.inputs), liste(&r.outputs)) else {
            continue;
        };
        let id = format!("rstar-{}", texte_de(&r.question_id));
        if let Some(ex) = construire(
            id,
            Source::RStarCoder,
            r.question,
            String::new(),
            String::new(),
            &ins,
            &outs,
            String::new(),
        ) {
            v.push(ex);
        }
    }
    Ok(v)
}

fn texte_de(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        autre => autre.to_string(),
    }
}

#[allow(clippy::too_many_arguments)]
fn construire(
    id: String,
    source: Source,
    enonce: String,
    entete: String,
    fonction: String,
    ins: &[Value],
    outs: &[Value],
    solution: String,
) -> Option<Exercice> {
    if enonce.trim().is_empty() || ins.is_empty() || ins.len() != outs.len() {
        return None;
    }
    let mut tests = Vec::new();
    for (i, o) in ins.iter().zip(outs) {
        if fonction.is_empty() && !(i.is_string() && o.is_string()) {
            continue;
        }
        let taille = |v: &Value| match v {
            Value::String(s) => s.len(),
            autre => autre.to_string().len(),
        };
        if taille(i) > TAILLE_MAX || taille(o) > TAILLE_MAX {
            continue;
        }
        tests.push((i.clone(), o.clone()));
        if tests.len() == TESTS_MAX {
            break;
        }
    }
    if tests.is_empty() {
        return None;
    }
    let partie = if empreinte(&id) % 100 < PART_BANC {
        Partie::Banc
    } else {
        Partie::Entrainement
    };
    let cas = Cas { fonction, tests };
    Some(Exercice {
        id,
        source,
        langage: Langage::Python,
        genre: Genre::Ecrire,
        solution,
        partie,
        enonce,
        entete,
        preparation: String::new(),
        tests: serde_json::to_string(&cas).ok()?,
        exemple_test: String::new(),
    })
}

/// Empreinte stable (FNV-1a) : la même partie d'une machine à l'autre.
pub(crate) fn empreinte(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, c| {
        (h ^ c as u64).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Message envoyé au modèle.
pub fn consigne(ex: &Exercice) -> String {
    let cas: Option<Cas> = serde_json::from_str(&ex.tests).ok();
    let fonction = cas.as_ref().map(|c| c.fonction.clone()).unwrap_or_default();
    let mut s = format!("Problème :\n\n{}\n\n", ex.enonce.trim());
    if fonction.is_empty() {
        s.push_str(
            "Écris un programme Python complet qui lit l'entrée standard et écrit la réponse \
             sur la sortie standard. Renvoie le programme dans un bloc ```python.",
        );
    } else if !ex.entete.trim().is_empty() {
        s.push_str(&format!(
            "Complète ce code Python (la fonction `{fonction}` sera appelée par les tests), et \
             renvoie-le entier dans un bloc ```python :\n\n```python\n{}\n```",
            ex.entete.trim_end()
        ));
    } else {
        s.push_str(&format!(
            "Écris la fonction Python `{fonction}` (elle sera appelée par les tests) et \
             renvoie-la dans un bloc ```python."
        ));
    }
    s
}

/// Programme de test : la solution est exécutée une fois par test, entrée standard
/// remplacée, sortie capturée et comparée mot à mot.
pub fn programme(ex: &Exercice, code: &str) -> String {
    let cas: Cas = serde_json::from_str(&ex.tests).unwrap_or(Cas {
        fonction: String::new(),
        tests: Vec::new(),
    });
    let tests = serde_json::to_string(&cas.tests).unwrap_or_else(|_| "[]".into());
    let mut p = String::from(HARNAIS);
    p.push_str(&format!(
        "__SOLUTION = {}\n__TESTS = __json.loads({})\n__FONCTION = {}\n",
        py_str(code),
        py_str(&tests),
        py_str(&cas.fonction)
    ));
    p.push_str("__lancer(__SOLUTION, __TESTS, __FONCTION)\n");
    p
}

/// Littéral Python sûr pour n'importe quel texte (JSON est un sous-ensemble des chaînes
/// Python, à `\/` près, que serde n'écrit pas).
fn py_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

const HARNAIS: &str = r#"import io as __io, json as __json, sys as __sys

def __mots(s):
    return str(s).split()

def __egal(a, b):
    # Valeur ordinaire seulement (pas d'objet « égal à tout ») : les attendus sont du JSON.
    if type(a) not in (int, float, bool, str, list, tuple, dict, type(None)):
        return False
    if isinstance(a, (list, tuple)):
        if not isinstance(b, list):
            return False
        if len(a) == 1 and len(b) == 1:
            return __egal(a[0], b[0])
        if len(a) != len(b):
            return len(b) == 1 and __egal(a, b[0])
        return all(__egal(x, y) for x, y in zip(a, b))
    if isinstance(a, dict):
        return type(b) is dict and set(map(str, a)) == set(b) and all(__egal(a[k], b[str(k)]) for k in a)
    if a == b:
        return True
    if isinstance(a, tuple):
        return __egal(list(a), b)
    if isinstance(b, list) and len(b) == 1 and not isinstance(a, list):
        return __egal(a, b[0])
    if isinstance(a, float) or isinstance(b, float):
        try:
            return abs(float(a) - float(b)) <= 1e-6 * max(1.0, abs(float(b)))
        except Exception:
            return False
    return False

def __lancer(solution, tests, fonction):
    code = compile(solution, "<solution>", "exec")
    for i, (entree, attendu) in enumerate(tests):
        if fonction:
            ns = {"__name__": "solution"}
            exec(code, ns)
            f = ns.get(fonction)
            if f is None and "Solution" in ns:
                f = getattr(ns["Solution"](), fonction, None)
            assert f is not None, "fonction %s introuvable" % fonction
            args = entree if isinstance(entree, list) else [entree]
            obtenu = f(*args)
            assert __egal(obtenu, attendu), "test %d : attendu %r, obtenu %r" % (i + 1, attendu, obtenu)
        else:
            vrai_in, vrai_out = __sys.stdin, __sys.stdout
            __sys.stdin = __io.TextIOWrapper(__io.BytesIO(entree.encode()), encoding="utf-8")
            tampon = __io.StringIO()
            __sys.stdout = tampon
            try:
                exec(code, {"__name__": "__main__"})
            except SystemExit:
                pass
            finally:
                __sys.stdin, __sys.stdout = vrai_in, vrai_out
            obtenu = tampon.getvalue()
            if __mots(obtenu) != __mots(attendu):
                o, a = obtenu.strip()[:300], str(attendu).strip()[:300]
                raise AssertionError("test %d : attendu %r, obtenu %r" % (i + 1, a, o))

"#;

#[cfg(test)]
mod tests {
    use super::*;

    const TACO: &str = r#"{"id": 7, "question": "Read two integers and print their sum.", "solutions": ["a, b = map(int, input().split())\nprint(a + b)"], "starter_code": "", "input_output": "{\"inputs\": [\"1 2\\n\", \"5 7\\n\"], \"outputs\": [\"3\\n\", \"12\\n\"]}"}
{"id": 8, "question": "Return the double.", "solutions": ["def double(x):\n    return 2 * x"], "starter_code": "def double(x):\n\t", "input_output": "{\"fn_name\": \"double\", \"inputs\": [[2], [5]], \"outputs\": [[4], [10]]}"}"#;

    #[test]
    fn lecture_taco() {
        let v = charger_taco(TACO).unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].id, "taco-7");
        let cas: Cas = serde_json::from_str(&v[0].tests).unwrap();
        assert_eq!(cas.tests.len(), 2);
        assert!(cas.fonction.is_empty());
        assert!(consigne(&v[0]).contains("entrée standard"));
        let cas: Cas = serde_json::from_str(&v[1].tests).unwrap();
        assert_eq!(cas.fonction, "double");
        assert!(consigne(&v[1]).contains("`double`"));
    }

    #[test]
    fn fichier_ligne_par_ligne() {
        let d = std::env::temp_dir().join(format!("embryon-taco-{}.jsonl", std::process::id()));
        let lignes: Vec<&str> = TACO.lines().collect();
        let enorme = format!(
            "{{\"id\": 9, \"question\": \"x\", \"solutions\": [], \"starter_code\": \"\", \"input_output\": \"{}\"}}",
            "a".repeat(LIGNE_MAX + 10)
        );
        std::fs::write(&d, format!("{}\n{enorme}\n\n{}", lignes[0], lignes[1])).unwrap();
        let v = charger_fichier(&d, ligne_taco).unwrap();
        let _ = std::fs::remove_file(&d);
        assert_eq!(
            v,
            charger_taco(TACO).unwrap(),
            "la ligne énorme est sautée, les autres lues"
        );
    }

    #[test]
    fn lecture_rstar() {
        let l = r#"{"question_id": "abc", "question": "Print n squared.", "inputs": "[\"3\\n\", \"4\\n\"]", "outputs": "[\"9\\n\", \"16\\n\"]"}"#;
        let v = charger_rstar(l).unwrap();
        assert_eq!(v[0].id, "rstar-abc");
        assert_eq!(v[0].source, Source::RStarCoder);
    }

    #[test]
    fn parties_stables() {
        let v = charger_taco(TACO).unwrap();
        assert_eq!(v, charger_taco(TACO).unwrap());
        // Environ 15 % de banc sur beaucoup d'identifiants.
        let n = (0..2000)
            .filter(|i| empreinte(&format!("taco-{i}")) % 100 < PART_BANC)
            .count();
        assert!((200..400).contains(&n), "{n}");
    }
}
