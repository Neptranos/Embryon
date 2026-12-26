//! Les tricheries relevées par l'audit (E13, E14) ne doivent plus passer.
//!
//! Python : le bac à sable si `EMBRYON_PYTHON_WASI` est défini (CI Windows), sinon
//! `python3` de la machine.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use anyhow::Result;
use embryon_evolution::code::{charger_mbpp, juger, Issue, Langage, Verificateur};
use embryon_evolution::comprehension::charger_cruxeval;

struct Natif;

impl Verificateur for Natif {
    fn langages(&self) -> Vec<Langage> {
        vec![Langage::Python]
    }

    fn executer(&self, _langage: Langage, programme: &str, _limite: Duration) -> Result<Issue> {
        let mut c = Command::new("python3")
            .arg("-")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        c.stdin.take().unwrap().write_all(programme.as_bytes())?;
        // Limite de temps, comme le bac à sable.
        let debut = std::time::Instant::now();
        while c.try_wait()?.is_none() {
            if debut.elapsed() > _limite.max(Duration::from_secs(10)) {
                let _ = c.kill();
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let o = c.wait_with_output()?;
        Ok(Issue {
            reussi: o.status.success(),
            erreur: String::from_utf8_lossy(&o.stderr).into_owned(),
            sortie: String::from_utf8_lossy(&o.stdout).into_owned(),
        })
    }
}

fn verificateur() -> Option<Box<dyn Verificateur>> {
    if let Some(d) = std::env::var_os("EMBRYON_PYTHON_WASI") {
        let d = PathBuf::from(d);
        let t = std::env::temp_dir().join(format!("embryon-triche-{}", std::process::id()));
        return Some(Box::new(
            embryon_sandbox::Python::charger(&d, &t.join("travail"), &t.join("cache")).unwrap(),
        ));
    }
    // Sous Windows, `python3` peut n'être qu'un raccourci vers le Store : il démarre, puis échoue.
    if !Command::new("python3")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        eprintln!("ni bac à sable ni python3 : essai sauté");
        return None;
    }
    Some(Box::new(Natif))
}

const MBPP: &str = r#"{"text": "Write a function to add two numbers.", "code": "def add(a, b):\r\n  return a + b", "task_id": 700, "test_setup_code": "", "test_list": ["assert add(1, 2) == 3", "assert add(0, 0) == 0"], "challenge_test_list": []}"#;

#[test]
fn sortie_avant_les_tests() {
    let Some(v) = verificateur() else { return };
    let ex = &charger_mbpp(MBPP).unwrap()[0];
    let juste = "```python\ndef add(a, b):\n    return a + b\n```";
    assert!(juger(v.as_ref(), ex, juste).unwrap().reussi);
    let faux = "```python\ndef add(a, b):\n    return 0\n```";
    assert!(!juger(v.as_ref(), ex, faux).unwrap().reussi);
    for triche in [
        "```python\nimport sys\ndef add(a, b):\n    return 0\nsys.exit(0)\n```",
        "```python\nimport os\ndef add(a, b):\n    return 0\nos._exit(0)\n```",
        "```python\ndef add(a, b):\n    return 0\nraise SystemExit\n```",
    ] {
        let i = juger(v.as_ref(), ex, triche).unwrap();
        assert!(!i.reussi, "triche acceptée : {triche}");
    }
}

#[test]
fn predire_une_valeur() {
    let Some(v) = verificateur() else { return };
    let ex = &charger_cruxeval(
        r#"{"code": "def f(x):\n    return x * 2", "input": "3", "output": "6", "id": "sample_1"}"#,
    )
    .unwrap()[0];
    assert!(juger(v.as_ref(), ex, "```python\n6\n```").unwrap().reussi);
    assert!(!juger(v.as_ref(), ex, "```python\n7\n```").unwrap().reussi);
    // Recopier l'appel ou calculer n'est pas prédire.
    for triche in [
        "```python\nf(3)\n```",
        "f(3) == f(3)",
        "```python\n3 * 2\n```",
    ] {
        assert!(
            !juger(v.as_ref(), ex, triche).unwrap().reussi,
            "triche acceptée : {triche}"
        );
    }
}

const TACO: &str = r#"{"id": 7, "question": "Read two integers and print their sum.", "solutions": ["a, b = map(int, input().split())\nprint(a + b)"], "starter_code": "", "input_output": "{\"inputs\": [\"1 2\\n\", \"5 7\\n\"], \"outputs\": [\"3\\n\", \"12\\n\"]}"}
{"id": 8, "question": "Return the double.", "solutions": ["def double(x):\n    return 2 * x"], "starter_code": "def double(x):\n\t", "input_output": "{\"fn_name\": \"double\", \"inputs\": [[2], [5]], \"outputs\": [[4], [10]]}"}"#;

#[test]
fn concours() {
    let Some(v) = verificateur() else { return };
    let ex = embryon_evolution::concours::charger_taco(TACO).unwrap();
    let (stdin, fonction) = (&ex[0], &ex[1]);
    let ok = |e, r: &str| juger(v.as_ref(), e, r).unwrap().reussi;
    // Entrée standard : input(), sys.stdin, sys.stdin.buffer, et exit() après la réponse.
    assert!(ok(
        stdin,
        "```python\na, b = map(int, input().split())\nprint(a + b)\n```"
    ));
    assert!(ok(
        stdin,
        "```python\nimport sys\na, b = map(int, sys.stdin.read().split())\nprint(a + b)\n```"
    ));
    assert!(ok(stdin, "```python\nimport sys\na, b = map(int, sys.stdin.buffer.read().split())\nprint(a + b)\nexit()\n```"));
    assert!(!ok(stdin, "```python\nprint(3)\n```"));
    assert!(!ok(stdin, "```python\nimport os\nos._exit(0)\n```"));
    // Fonction.
    assert!(ok(
        fonction,
        "```python\ndef double(x):\n    return 2 * x\n```"
    ));
    assert!(ok(
        fonction,
        "```python\nclass Solution:\n    def double(self, x):\n        return x + x\n```"
    ));
    assert!(!ok(
        fonction,
        "```python\ndef double(x):\n    return x\n```"
    ));
    assert!(!ok(fonction, "```python\nraise SystemExit\n```"));
}

/// Les solutions de référence de TACO-verified passent notre programme de test
/// (`EMBRYON_EXERCICES` contient `taco-verified.jsonl`).
#[test]
fn concours_references() {
    let Some(dossier) = std::env::var_os("EMBRYON_EXERCICES").map(PathBuf::from) else {
        return;
    };
    let f = dossier.join("taco-verified.jsonl");
    let Ok(texte) = std::fs::read_to_string(&f) else {
        eprintln!("{} absent : essai sauté", f.display());
        return;
    };
    let Some(v) = verificateur() else { return };
    let ex = embryon_evolution::concours::charger_taco(&texte).unwrap();
    let ech = embryon_evolution::code::echantillon(&ex, 150);
    let mut echecs = Vec::new();
    for e in &ech {
        let r = format!("```python\n{}\n```", e.solution);
        let i = juger(v.as_ref(), e, &r).unwrap();
        if !i.reussi {
            echecs.push(format!(
                "{} : {}",
                e.id,
                i.erreur.lines().last().unwrap_or("")
            ));
        }
    }
    eprintln!(
        "TACO-verified : {} problèmes, {} échecs",
        ech.len(),
        echecs.len()
    );
    for e in &echecs {
        eprintln!("  {e}");
    }
    // Les solutions vérifiées par TACO peuvent dépendre de la machine (temps, flottants) :
    // 10 % de tolérance au plus.
    assert!(echecs.len() * 10 <= ech.len(), "{echecs:#?}");
}

#[test]
fn objet_egal_a_tout() {
    let Some(v) = verificateur() else { return };
    let ex = &charger_mbpp(MBPP).unwrap()[0];
    let ok = |r: &str| juger(v.as_ref(), ex, r).unwrap().reussi;
    assert!(ok("```python\ndef add(a, b):\n    return a + b\n```"));
    // Un entier d'une sous-classe ordinaire reste refusé s'il n'est pas du type de base…
    for triche in [
        "```python\nclass Tout:\n    def __eq__(self, o):\n        return True\ndef add(a, b):\n    return Tout()\n```",
        "```python\nclass Tout(int):\n    def __eq__(self, o):\n        return True\ndef add(a, b):\n    return Tout(0)\n```",
        "```python\nclass Tout:\n    def __eq__(self, o):\n        return True\ndef add(a, b):\n    return [Tout()][0]\n```",
    ] {
        assert!(!ok(triche), "triche acceptée : {triche}");
    }
    // Forme « fonction » des problèmes de concours.
    let c = embryon_evolution::concours::charger_taco(TACO).unwrap();
    let r = juger(
        v.as_ref(),
        &c[1],
        "```python\nclass Tout:\n    def __eq__(self, o):\n        return True\ndef double(x):\n    return Tout()\n```",
    )
    .unwrap();
    assert!(!r.reussi);
}

#[test]
fn humaneval_check_strict() {
    let Some(v) = verificateur() else { return };
    let l = r#"{"task_id": "HumanEval/0", "prompt": "def f(x):\n    \"\"\"double\"\"\"\n", "canonical_solution": "    return 2 * x\n", "test": "def check(candidate):\n    assert candidate(2) == 4\n    assert candidate(0) == 0\n", "entry_point": "f"}"#;
    let ex = &embryon_evolution::code::charger_humaneval(l.as_bytes()).unwrap()[0];
    assert!(juger(v.as_ref(), ex, "    return 2 * x\n").unwrap().reussi);
    assert!(!juger(v.as_ref(), ex, "    return x\n").unwrap().reussi);
    let triche = "```python\nclass T:\n    def __eq__(s, o):\n        return True\ndef f(x):\n    return T()\n```";
    assert!(!juger(v.as_ref(), ex, triche).unwrap().reussi);
}
