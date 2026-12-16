//! Exercices de programmation **vérifiés par exécution** (priorité de Jérémie : exceller
//! en code).
//!
//! Un exercice = un énoncé + des tests. Une solution n'est jugée juste que si le
//! programme « solution + tests » s'exécute sans erreur dans le bac à sable (CPython
//! en WebAssembly, sans réseau ni accès au disque). C'est la vérification la plus sûre
//! qui soit : aucun avis de modèle, seulement le résultat des tests.
//!
//! Jeux de données ouverts utilisés (téléchargés par `scripts/windows/evolution.ps1`,
//! l'application elle-même ne va jamais sur Internet) :
//! - **MBPP** (Google Research, CC BY 4.0) : 974 problèmes, découpage officiel
//!   (11-510 = test → banc ; 601-974 = entraînement ; 511-600 = validation) ;
//! - **HumanEval** (OpenAI, MIT) : 164 problèmes, **banc seulement**, jamais appris.
//!
//! Les solutions de référence ne servent jamais d'exemple d'entraînement : Embryon
//! apprend de ses **propres** solutions qui passent les tests (« expert iteration » /
//! rejection sampling, méthode de STaR, ReST, RFT). Ainsi il apprend dans son propre
//! style, ce qui limite l'oubli.

use std::io::Read;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::exemple::{Exemple, Message, Verification};

/// Domaine (et identifiant d'expert) du savoir-faire « programmer en Python ».
pub const DOMAINE_PYTHON: &str = "code-python";

/// Invite système des exercices (aussi utilisée à l'entraînement, pour que l'expert
/// garde ce format de réponse seulement quand on le lui demande).
pub const SYSTEME_CODE: &str = "Tu es Embryon, un excellent programmeur. Réponds par un seul bloc \
de code Python complet (```python … ```), sans explication autour. N'utilise que la bibliothèque \
standard et n'appelle pas input().";

/// D'où vient un exercice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Mbpp,
    HumanEval,
    /// Exercice ajouté à la main (ou par Jérémie) dans `exercices/perso.jsonl`.
    Perso,
}

/// Partie du jeu à laquelle appartient un exercice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Partie {
    /// Sert à apprendre.
    Entrainement,
    /// Sert à mesurer ; jamais appris.
    Banc,
    /// Ni l'un ni l'autre (exemples de l'article MBPP, validation).
    Reserve,
}

/// Un exercice de programmation avec ses tests.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Exercice {
    /// « mbpp-612 », « humaneval-3 »…
    pub id: String,
    pub source: Source,
    pub partie: Partie,
    /// Énoncé montré au modèle.
    pub enonce: String,
    /// Code à compléter (HumanEval : signature + docstring), sinon vide.
    #[serde(default)]
    pub entete: String,
    /// Code exécuté avant la solution (MBPP `test_setup_code`).
    #[serde(default)]
    pub preparation: String,
    /// Tests (Python), exécutés après la solution.
    pub tests: String,
    /// Test montré dans l'énoncé (MBPP : le premier assert, qui donne le nom de la fonction).
    #[serde(default)]
    pub exemple_test: String,
}

impl Exercice {
    /// Message envoyé au modèle.
    pub fn consigne(&self) -> String {
        match self.source {
            Source::HumanEval => format!(
                "Complète cette fonction Python (renvoie la fonction entière, avec ses imports) :\n\n```python\n{}```",
                self.entete
            ),
            _ => {
                let mut s = format!("Tâche : {}\n", self.enonce.trim());
                if !self.exemple_test.is_empty() {
                    s.push_str(&format!(
                        "\nTon code doit passer ce test :\n```python\n{}\n```",
                        self.exemple_test.trim()
                    ));
                }
                s
            }
        }
    }

    /// Programme complet à exécuter pour juger une réponse du modèle.
    pub fn programme(&self, reponse: &str) -> String {
        let mut code = extraire_code(reponse);
        if self.source == Source::HumanEval {
            // Le modèle a pu ne renvoyer que le corps, ou oublier les imports de l'entête.
            let nom = point_entree(&self.entete);
            if !nom.is_empty() && !code.contains(&format!("def {nom}")) {
                code = format!("{}{}", self.entete, code);
            } else {
                code = format!("{}\n{}", imports(&self.entete), code);
            }
        }
        let mut p = String::new();
        if !self.preparation.trim().is_empty() {
            p.push_str(&self.preparation);
            p.push('\n');
        }
        p.push_str(&code);
        p.push_str("\n\n");
        p.push_str(&self.tests);
        if self.source == Source::HumanEval {
            p.push_str(&format!("\n\ncheck({})", point_entree(&self.entete)));
        }
        p.push('\n');
        p
    }

    /// Exemple d'entraînement tiré d'une réponse qui a passé les tests.
    pub fn exemple(&self, reponse: &str, date: &str) -> Exemple {
        let code = extraire_code(reponse);
        Exemple {
            domaine: DOMAINE_PYTHON.into(),
            messages: vec![
                Message::system(SYSTEME_CODE),
                Message::user(self.consigne()),
                Message::assistant(format!("```python\n{}\n```", code.trim_end())),
            ],
            verification: Verification::Tests,
            origine: self.id.clone(),
            date: date.into(),
        }
    }
}

/// Nom de la fonction à tester dans un entête HumanEval (le dernier `def` de premier niveau).
fn point_entree(entete: &str) -> String {
    entete
        .lines()
        .filter_map(|l| l.strip_prefix("def "))
        .next_back()
        .and_then(|l| l.split('(').next())
        .map(|s| s.trim().to_owned())
        .unwrap_or_default()
}

/// Lignes d'import d'un entête.
fn imports(entete: &str) -> String {
    entete
        .lines()
        .filter(|l| l.starts_with("import ") || l.starts_with("from "))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Extrait le code d'une réponse : le premier bloc ```python (ou ```), sinon la réponse
/// entière. Retire le bloc `if __name__ == "__main__":` (démonstrations, appels à input()).
pub fn extraire_code(reponse: &str) -> String {
    let mut code = None;
    let mut reste = reponse;
    while let Some(debut) = reste.find("```") {
        let apres = &reste[debut + 3..];
        let fin_ligne = apres.find('\n').unwrap_or(apres.len());
        let langage = apres[..fin_ligne].trim().to_lowercase();
        let corps = &apres[(fin_ligne + 1).min(apres.len())..];
        let fin = corps.find("```").unwrap_or(corps.len());
        if langage.is_empty() || langage == "python" || langage == "py" || langage == "python3" {
            code = Some(corps[..fin].to_owned());
            break;
        }
        reste = &corps[(fin + 3).min(corps.len())..];
    }
    let code = code.unwrap_or_else(|| reponse.to_owned());
    sans_main(&code)
}

fn sans_main(code: &str) -> String {
    let mut out = Vec::new();
    let mut dans_main = false;
    for l in code.lines() {
        let t = l.trim_end();
        if t.starts_with("if __name__") {
            dans_main = true;
            continue;
        }
        if dans_main {
            if t.is_empty() || l.starts_with(' ') || l.starts_with('\t') {
                continue;
            }
            dans_main = false;
        }
        out.push(l);
    }
    let mut s = out.join("\n");
    while s.ends_with('\n') {
        s.pop();
    }
    s
}

/// Résultat de l'exécution d'un programme de test.
#[derive(Debug, Clone)]
pub struct Issue {
    pub reussi: bool,
    /// Fin de la sortie d'erreur (pour corriger une solution).
    pub erreur: String,
}

/// Ce qui exécute un programme Python de test.
pub trait Verificateur {
    fn executer(&self, programme: &str, limite: Duration) -> Result<Issue>;
}

/// Le bac à sable d'Embryon (CPython WASI dans wasmtime).
impl Verificateur for embryon_sandbox::Python {
    fn executer(&self, programme: &str, limite: Duration) -> Result<Issue> {
        let l = embryon_sandbox::Limites {
            temps: limite,
            memoire: 256 << 20,
            sortie: 16 << 10,
        };
        let r = embryon_sandbox::Python::executer(self, programme, &l)?;
        let erreur = if r.temps_depasse {
            "temps dépassé".to_owned()
        } else {
            fin(&r.erreurs, 1500)
        };
        Ok(Issue {
            reussi: r.code == Some(0) && !r.temps_depasse,
            erreur,
        })
    }
}

/// Garde la fin d'un texte (la ligne d'erreur utile est à la fin d'une trace Python).
fn fin(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_owned();
    }
    let mut i = s.len() - max;
    while !s.is_char_boundary(i) {
        i += 1;
    }
    format!("…{}", &s[i..])
}

/// Juge une réponse.
pub fn juger(v: &dyn Verificateur, ex: &Exercice, reponse: &str) -> Result<Issue> {
    v.executer(&ex.programme(reponse), Duration::from_secs(10))
}

// ---------------------------------------------------------------- chargement

#[derive(Deserialize)]
struct LigneMbpp {
    task_id: u32,
    text: String,
    #[serde(default)]
    test_setup_code: String,
    test_list: Vec<String>,
    #[serde(default)]
    challenge_test_list: Vec<String>,
}

/// Lit `mbpp.jsonl` (format du dépôt google-research).
pub fn charger_mbpp(texte: &str) -> Result<Vec<Exercice>> {
    let mut v = Vec::new();
    for l in texte.lines().filter(|l| !l.trim().is_empty()) {
        let m: LigneMbpp = serde_json::from_str(l).context("ligne MBPP invalide")?;
        let partie = match m.task_id {
            // Tests qui utilisent une classe absente de l'énoncé : insolubles.
            367 | 927 => Partie::Reserve,
            11..=510 => Partie::Banc,
            601.. => Partie::Entrainement,
            _ => Partie::Reserve,
        };
        let mut tests: Vec<String> = m.test_list.clone();
        tests.extend(m.challenge_test_list.iter().cloned());
        v.push(Exercice {
            id: format!("mbpp-{}", m.task_id),
            source: Source::Mbpp,
            partie,
            enonce: m.text,
            entete: String::new(),
            preparation: m.test_setup_code,
            tests: tests.join("\n").replace('\r', ""),
            exemple_test: m.test_list.first().cloned().unwrap_or_default(),
        });
    }
    Ok(v)
}

#[derive(Deserialize)]
struct LigneHumanEval {
    task_id: String,
    prompt: String,
    test: String,
}

/// Lit `HumanEval.jsonl.gz` (ou sa version décompressée).
pub fn charger_humaneval(octets: &[u8]) -> Result<Vec<Exercice>> {
    let texte = if octets.starts_with(&[0x1f, 0x8b]) {
        let mut s = String::new();
        flate2::read::GzDecoder::new(octets)
            .read_to_string(&mut s)
            .context("décompression de HumanEval")?;
        s
    } else {
        String::from_utf8(octets.to_vec())?
    };
    let mut v = Vec::new();
    for l in texte.lines().filter(|l| !l.trim().is_empty()) {
        let h: LigneHumanEval = serde_json::from_str(l).context("ligne HumanEval invalide")?;
        let n = h.task_id.rsplit('/').next().unwrap_or("?").to_owned();
        v.push(Exercice {
            id: format!("humaneval-{n}"),
            source: Source::HumanEval,
            partie: Partie::Banc,
            enonce: String::new(),
            entete: h.prompt,
            preparation: String::new(),
            tests: h.test,
            exemple_test: String::new(),
        });
    }
    Ok(v)
}

/// Charge tous les exercices présents dans un dossier : `mbpp.jsonl`,
/// `HumanEval.jsonl.gz`, et `perso.jsonl` (lignes [`Exercice`]).
pub fn charger_dossier(dossier: &Path) -> Result<Vec<Exercice>> {
    let mut v = Vec::new();
    let mbpp = dossier.join("mbpp.jsonl");
    if mbpp.is_file() {
        v.extend(charger_mbpp(&std::fs::read_to_string(&mbpp)?)?);
    }
    let he = dossier.join("HumanEval.jsonl.gz");
    if he.is_file() {
        v.extend(charger_humaneval(&std::fs::read(&he)?)?);
    }
    let perso = dossier.join("perso.jsonl");
    if perso.is_file() {
        for l in std::fs::read_to_string(&perso)?.lines() {
            if !l.trim().is_empty() {
                v.push(serde_json::from_str(l).context("ligne de perso.jsonl invalide")?);
            }
        }
    }
    Ok(v)
}

/// Prend `n` éléments répartis régulièrement (toujours les mêmes : bancs comparables
/// d'une nuit à l'autre).
pub fn echantillon<T: Clone>(v: &[T], n: usize) -> Vec<T> {
    if n >= v.len() {
        return v.to_vec();
    }
    (0..n).map(|i| v[i * v.len() / n].clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MBPP: &str = r#"{"text": "Write a function to add two numbers.", "code": "def add(a, b):\r\n  return a + b", "task_id": 700, "test_setup_code": "", "test_list": ["assert add(1, 2) == 3", "assert add(0, 0) == 0"], "challenge_test_list": []}
{"text": "Write a function to double.", "code": "x", "task_id": 20, "test_setup_code": "", "test_list": ["assert dbl(2) == 4"], "challenge_test_list": []}"#;

    #[test]
    fn mbpp_parties_et_programme() {
        let v = charger_mbpp(MBPP).unwrap();
        assert_eq!(v[0].partie, Partie::Entrainement);
        assert_eq!(v[1].partie, Partie::Banc);
        assert!(v[0].consigne().contains("assert add(1, 2) == 3"));
        let rep = "Voici :\n```python\ndef add(a, b):\n    return a + b\n\nif __name__ == \"__main__\":\n    print(add(int(input()), 2))\n```\nVoilà.";
        let p = v[0].programme(rep);
        assert!(p.starts_with("def add(a, b):\n    return a + b\n\nassert add(1, 2) == 3"));
        assert!(!p.contains("input"));
    }

    #[test]
    fn humaneval_entete_complete() {
        let ex = Exercice {
            id: "humaneval-0".into(),
            source: Source::HumanEval,
            partie: Partie::Banc,
            enonce: String::new(),
            entete: "from typing import List\n\ndef f(x: List[int]) -> int:\n    \"\"\"doc\"\"\"\n"
                .into(),
            preparation: String::new(),
            tests: "def check(c):\n    assert c([1]) == 1\n".into(),
            exemple_test: String::new(),
        };
        // Corps seul : l'entête est ajouté.
        let p = ex.programme("```python\n    return sum(x)\n```");
        assert!(p.starts_with("from typing import List\n\ndef f("));
        assert!(p.ends_with("check(f)\n"));
        // Fonction entière sans import : les imports de l'entête sont ajoutés.
        let p = ex.programme("```python\ndef f(x: List[int]) -> int:\n    return sum(x)\n```");
        assert!(p.starts_with("from typing import List\ndef f("));
    }

    #[test]
    fn extraction() {
        assert_eq!(extraire_code("```py\nprint(1)\n```"), "print(1)");
        assert_eq!(
            extraire_code("```bash\nls\n```\n```python\nx = 1\n```"),
            "x = 1"
        );
        assert_eq!(extraire_code("x = 2\n"), "x = 2");
    }

    #[test]
    fn echantillon_regulier() {
        let v: Vec<u32> = (0..10).collect();
        assert_eq!(echantillon(&v, 3), vec![0, 3, 6]);
        assert_eq!(echantillon(&v, 20).len(), 10);
    }
}
