//! Les solutions de référence de MBPP et HumanEval doivent passer nos programmes de
//! test : cela vérifie l'assemblage « solution + tests » sur les vrais jeux.
//!
//! Lancé si `EMBRYON_EXERCICES` désigne le dossier des jeux (mbpp.jsonl,
//! HumanEval.jsonl.gz). Python : le bac à sable si `EMBRYON_PYTHON_WASI` est défini
//! (CI Windows), sinon `python3` de la machine (vérification de l'assemblage seulement).

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use anyhow::Result;
use embryon_evolution::code::{
    charger_dossier, Genre, Issue, Langage, Partie, Source, Verificateur,
};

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

fn verificateur() -> Box<dyn Verificateur> {
    if let Some(d) = std::env::var_os("EMBRYON_PYTHON_WASI") {
        let d = PathBuf::from(d);
        let t = std::env::temp_dir().join(format!("embryon-evo-{}", std::process::id()));
        return Box::new(
            embryon_sandbox::Python::charger(&d, &t.join("travail"), &t.join("cache")).unwrap(),
        );
    }
    Box::new(Natif)
}

#[test]
fn solutions_de_reference() {
    let Some(dossier) = std::env::var_os("EMBRYON_EXERCICES").map(PathBuf::from) else {
        eprintln!("EMBRYON_EXERCICES absent : essai sauté");
        return;
    };
    let v = verificateur();
    let exercices: Vec<_> = charger_dossier(&dossier)
        .unwrap()
        .into_iter()
        .filter(|e| {
            e.langage == Langage::Python
                && e.genre == Genre::Ecrire
                && matches!(e.source, Source::Mbpp | Source::HumanEval)
        })
        .collect();
    // Références : champ « code » de MBPP, « canonical_solution » de HumanEval.
    let mut refs = std::collections::HashMap::new();
    for l in std::fs::read_to_string(dossier.join("mbpp.jsonl"))
        .unwrap()
        .lines()
    {
        let j: serde_json::Value = serde_json::from_str(l).unwrap();
        refs.insert(
            format!("mbpp-{}", j["task_id"]),
            format!("```python\n{}\n```", j["code"].as_str().unwrap()),
        );
    }
    let gz = std::fs::read(dossier.join("HumanEval.jsonl.gz")).unwrap();
    let mut texte = String::new();
    std::io::Read::read_to_string(&mut flate2::read::GzDecoder::new(&gz[..]), &mut texte).unwrap();
    for l in texte.lines() {
        let j: serde_json::Value = serde_json::from_str(l).unwrap();
        let n = j["task_id"]
            .as_str()
            .unwrap()
            .rsplit('/')
            .next()
            .unwrap()
            .to_owned();
        // Corps seul, comme un modèle qui ne renverrait que la suite de la fonction.
        refs.insert(
            format!("humaneval-{n}"),
            j["canonical_solution"].as_str().unwrap().to_owned(),
        );
    }
    // Un échantillon régulier (le bac à sable prend ~0,3 s par programme).
    let ech = embryon_evolution::code::echantillon(
        &exercices,
        std::env::var("EMBRYON_EXERCICES_N")
            .ok()
            .and_then(|n| n.parse().ok())
            .unwrap_or(160),
    );
    let mut echecs = Vec::new();
    for ex in &ech {
        let r = &refs[&ex.id];
        let issue = embryon_evolution::code::juger(v.as_ref(), ex, r).unwrap();
        if !issue.reussi {
            echecs.push(format!(
                "{} : {}",
                ex.id,
                issue.erreur.lines().last().unwrap_or("")
            ));
        }
    }
    let n_he = ech.iter().filter(|e| e.source == Source::HumanEval).count();
    eprintln!(
        "{} exercices ({} HumanEval), {} échecs",
        ech.len(),
        n_he,
        echecs.len()
    );
    for e in &echecs {
        eprintln!("  {e}");
    }
    // Quelques références MBPP sont connues fausses ou dépendantes de l'ordre : on tolère 3 %.
    assert!(echecs.len() * 100 <= ech.len() * 3, "{echecs:#?}");
}

/// Exercices Rust (MultiPL-E) : une vraie solution passe, une solution vide échoue à
/// l'exécution (donc le programme assemblé compile bien).
#[test]
fn exercices_rust() {
    let Some(dossier) = std::env::var_os("EMBRYON_EXERCICES").map(PathBuf::from) else {
        return;
    };
    let t = std::env::temp_dir().join(format!("embryon-evo-rs-{}", std::process::id()));
    let r = match embryon_evolution::rust::RustWasi::trouver(&t) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("Rust WebAssembly indisponible ({e:#}) : essai sauté");
            return;
        }
    };
    let rust: Vec<_> = charger_dossier(&dossier)
        .unwrap()
        .into_iter()
        .filter(|e| e.langage == Langage::Rust)
        .collect();
    if rust.is_empty() {
        eprintln!("pas d'exercices MultiPL-E : essai sauté");
        return;
    }
    eprintln!("{} exercices Rust", rust.len());
    let he0 = rust
        .iter()
        .find(|e| e.id == "rust-humaneval-0")
        .expect("HumanEval 0 en Rust");
    let juste = "```rust\nfn has_close_elements(numbers: Vec<f64>, threshold: f64) -> bool {\n    for i in 0..numbers.len() {\n        for j in 0..numbers.len() {\n            if i != j && (numbers[i] - numbers[j]).abs() < threshold {\n                return true;\n            }\n        }\n    }\n    false\n}\n```";
    let issue = embryon_evolution::code::juger(&r, he0, juste).unwrap();
    assert!(issue.reussi, "{}\n{}", he0.programme(juste), issue.erreur);
    // Corps « todo!() » : doit compiler puis paniquer, pour un échantillon.
    let mut ko = Vec::new();
    for ex in embryon_evolution::code::echantillon(&rust, 25) {
        let issue = embryon_evolution::code::juger(&r, &ex, "```rust\n    todo!()\n```").unwrap();
        if issue.reussi || !issue.erreur.contains("not yet implemented") {
            ko.push(format!("{} : {}", ex.id, issue.erreur));
        }
    }
    assert!(ko.is_empty(), "{ko:#?}");
}

/// Compréhension : les sorties attendues de CRUXEval passent ; les bugs fabriqués font
/// échouer les tests, et remettre la fonction d'origine les fait repasser.
#[test]
fn comprehension() {
    let Some(dossier) = std::env::var_os("EMBRYON_EXERCICES").map(PathBuf::from) else {
        return;
    };
    let v = verificateur();
    let tous = charger_dossier(&dossier).unwrap();
    let crux_f = dossier.join("cruxeval.jsonl");
    if crux_f.is_file() {
        let sorties: std::collections::HashMap<String, String> = std::fs::read_to_string(&crux_f)
            .unwrap()
            .lines()
            .map(|l| {
                let j: serde_json::Value = serde_json::from_str(l).unwrap();
                let n = j["id"]
                    .as_str()
                    .unwrap()
                    .rsplit('_')
                    .next()
                    .unwrap()
                    .to_owned();
                (
                    format!("crux-{n}"),
                    j["output"].as_str().unwrap().to_owned(),
                )
            })
            .collect();
        let crux: Vec<_> = tous
            .iter()
            .filter(|e| e.genre == Genre::PredireSortie)
            .cloned()
            .collect();
        let mut ko = Vec::new();
        for ex in embryon_evolution::code::echantillon(&crux, 60) {
            let rep = format!("```python\n{}\n```", sorties[&ex.id]);
            if !embryon_evolution::code::juger(v.as_ref(), &ex, &rep)
                .unwrap()
                .reussi
            {
                ko.push(ex.id.clone());
            }
            assert!(
                !embryon_evolution::code::juger(v.as_ref(), &ex, "```python\nobject()\n```")
                    .unwrap()
                    .reussi
            );
        }
        eprintln!(
            "CRUXEval : {} exercices, {} échecs {ko:?}",
            crux.len(),
            ko.len()
        );
        assert!(ko.len() <= 1, "{ko:?}");
    }
    let mbpp: Vec<_> = tous
        .iter()
        .filter(|e| e.source == Source::Mbpp && e.partie == Partie::Entrainement)
        .cloned()
        .collect();
    let bugs = embryon_evolution::comprehension::generer_bugs(&mbpp, v.as_ref(), 6, 8, 42).unwrap();
    eprintln!("{} bugs fabriqués", bugs.len());
    assert!(bugs.len() >= 4);
    for b in &bugs {
        assert!(b.entete.lines().count() >= 30, "fichier trop court");
        // Réponse vide : le bug reste, les tests échouent.
        assert!(
            !embryon_evolution::code::juger(v.as_ref(), b, "rien")
                .unwrap()
                .reussi
        );
        // La fonction d'origine : les tests repassent.
        let origine = mbpp
            .iter()
            .find(|e| {
                embryon_evolution::comprehension::fonctions(&e.solution).first() == Some(&b.enonce)
            })
            .unwrap();
        let rep = format!("```python\n{}\n```", origine.solution);
        let i = embryon_evolution::code::juger(v.as_ref(), b, &rep).unwrap();
        assert!(i.reussi, "{}: {}", b.id, i.erreur);
    }
}
