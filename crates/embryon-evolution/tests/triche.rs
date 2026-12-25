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
    if Command::new("python3").arg("--version").output().is_err() {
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
