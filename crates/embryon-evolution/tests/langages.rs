//! Langages appris : une recette réelle (QuickJS en WebAssembly, si
//! `EMBRYON_QJS_WASI` donne le chemin de `qjs-wasi.wasm`, téléchargé par la CI) et le
//! mode « compilateur » essayé avec rustc (si la cible wasm32-wasip1 est là).

use std::path::{Path, PathBuf};
use std::time::Duration;

use embryon_evolution::code::{charger_multiple, juger, Langage, Verificateur};
use embryon_evolution::langages::{installes, LangageInstalle, Recette, RECETTE, TEMOIN};

const JS: &str = r#"
id = "javascript"
nom = "JavaScript"
alias = ["js"]
extension = "js"
projet = "https://github.com/quickjs-ng/quickjs"
licence = "MIT"
prelude = """
function require(m) {
  const egal = (a, b) => JSON.stringify(a) === JSON.stringify(b);
  return {
    deepEqual: (a, b) => { if (!egal(a, b)) throw new Error('attendu ' + JSON.stringify(b) + ', obtenu ' + JSON.stringify(a)); },
    equal: (a, b) => { if (a != b) throw new Error('attendu ' + b + ', obtenu ' + a); },
  };
}
"""
exercices = ["humaneval-js", "mbpp-js"]
essai_reussi = "const assert = require('node:assert');\nassert.deepEqual([1, 2], [1, 2]);\n"
essai_echec = "const assert = require('node:assert');\nassert.deepEqual(1, 2);\n"

[execution]
mode = "interprete"
wasm = "qjs-wasi.wasm"
args = ["{fichier}"]

[[installation]]
url = "https://github.com/quickjs-ng/quickjs/releases/download/v0.18.0/qjs-wasi.wasm"
fichier = "qjs-wasi.wasm"
"#;

fn temp(nom: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("embryon-lang-{nom}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn javascript_quickjs() {
    let Some(qjs) = std::env::var_os("EMBRYON_QJS_WASI").map(PathBuf::from) else {
        eprintln!("EMBRYON_QJS_WASI absent : essai sauté");
        return;
    };
    let racine = temp("js");
    let d = racine.join("langages").join("javascript");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::copy(&qjs, d.join("qjs-wasi.wasm")).unwrap();
    std::fs::write(d.join(RECETTE), JS).unwrap();
    let l = LangageInstalle::charger(&d, &racine.join("travail"), None).unwrap();
    l.valider().unwrap();
    assert!(d.join(TEMOIN).is_file());
    assert_eq!(installes(&racine.join("langages")).len(), 1);

    let lim = Duration::from_secs(10);
    let s = l.lancer("console.log(6 * 7);", lim).unwrap();
    assert!(s.reussi && s.sortie.contains("42"), "{s:?}");
    // Boucle infinie arrêtée.
    let b = l.lancer("for (;;) {}", Duration::from_secs(2)).unwrap();
    assert!(!b.reussi && b.temps_depasse);

    // Un exercice MultiPL-E (format de humaneval-js) jugé : juste puis faux.
    let ex = charger_multiple(
        r#"{"name": "HumanEval_53_add", "prompt": "//Add two numbers x and y\nfunction add(x, y){\n", "tests": "}\n\nconst assert = require('node:assert');\n\nfunction test() {\n  let candidate = add;\n  assert.deepEqual(candidate(2, 3),5);\n  assert.deepEqual(candidate(7, 5),12);\n}\n\ntest();"}"#,
        l.langage(),
    )
    .unwrap();
    assert_eq!(ex[0].id, "javascript-humaneval-53");
    assert_eq!(Langage::depuis_id("javascript"), Some(l.langage()));
    let r = juger(
        &l,
        &ex[0],
        "```javascript\nfunction add(x, y) {\n  return x + y;\n}\n```",
    )
    .unwrap();
    assert!(r.reussi, "{}", r.erreur);
    let r = juger(&l, &ex[0], "```js\n  return x + y;\n```").unwrap();
    assert!(r.reussi, "corps seul : {}", r.erreur);
    let r = juger(
        &l,
        &ex[0],
        "```js\nfunction add(x, y) { return x - y; }\n```",
    )
    .unwrap();
    assert!(!r.reussi);
    assert!(r.erreur.contains("attendu 5"), "{}", r.erreur);
    let _ = std::fs::remove_dir_all(&racine);
}

/// Lie (ou copie) un fichier ou un dossier.
fn lier(de: &Path, vers: &Path) {
    if de.is_dir() {
        std::fs::create_dir_all(vers).unwrap();
        for e in std::fs::read_dir(de).unwrap().flatten() {
            lier(&e.path(), &vers.join(e.file_name()));
        }
    } else if std::fs::hard_link(de, vers).is_err() {
        std::fs::copy(de, vers).unwrap();
    }
}

/// Range un rustc complet dans le dossier du langage, comme une vraie installation.
fn installer_rustc(d: &Path) {
    let o = std::process::Command::new("rustc")
        .args(["--print", "sysroot"])
        .output()
        .unwrap();
    let sysroot = PathBuf::from(String::from_utf8_lossy(&o.stdout).trim());
    std::fs::create_dir_all(d.join("bin")).unwrap();
    std::fs::create_dir_all(d.join("lib").join("rustlib")).unwrap();
    for e in std::fs::read_dir(sysroot.join("bin")).unwrap().flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if n.starts_with("rustc") || n.ends_with(".dll") {
            lier(&e.path(), &d.join("bin").join(n));
        }
    }
    for e in std::fs::read_dir(sysroot.join("lib")).unwrap().flatten() {
        if e.path().is_file() {
            lier(&e.path(), &d.join("lib").join(e.file_name()));
        }
    }
    let rustlib = sysroot.join("lib").join("rustlib");
    for e in std::fs::read_dir(&rustlib).unwrap().flatten() {
        let vers = d.join("lib").join("rustlib").join(e.file_name());
        if e.file_name() == "wasm32-wasip1" {
            lier(&e.path(), &vers);
        } else if e.path().join("bin").is_dir() {
            std::fs::create_dir_all(&vers).unwrap();
            lier(&e.path().join("bin"), &vers.join("bin"));
        }
    }
}

#[test]
fn mode_compilateur_avec_rustc() {
    // rustc joue ici le rôle d'un compilateur appris (le mécanisme est le même pour
    // TinyGo, Zig ou clang de wasi-sdk).
    let ok = std::process::Command::new("rustc")
        .args(["--print", "target-libdir", "--target", "wasm32-wasip1"])
        .output()
        .map(|o| {
            o.status.success() && PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()).is_dir()
        })
        .unwrap_or(false);
    if !ok {
        eprintln!("rustc + wasm32-wasip1 absents : essai sauté");
        return;
    }
    let recette = r#"
id = "rouille"
nom = "Rouille"
extension = "rs"
projet = "https://www.rust-lang.org"
licence = "MIT/Apache-2.0"
essai_reussi = "fn main() { assert_eq!(1 + 1, 2); }"
essai_echec = "fn main() { assert_eq!(1 + 1, 3); }"

[execution]
mode = "compilateur"
commande = ["bin/rustc", "--target", "wasm32-wasip1", "-o", "{sortie}", "{source}"]

[[installation]]
url = "https://static.rust-lang.org/rustup/dist/x86_64-unknown-linux-gnu/rustup-init"
fichier = "rustup-init"
sha256 = "0000000000000000000000000000000000000000000000000000000000000000"
"#;
    let r = Recette::lire(recette).unwrap();
    let racine = temp("cc");
    let d = racine.join("rouille");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join(RECETTE), r.en_toml().unwrap()).unwrap();
    let l = LangageInstalle::charger(&d, &racine.join("travail"), None).unwrap();
    // Le rustc du PC n'est pas pris : seul le dossier du langage compte.
    let e = l.valider().unwrap_err();
    assert!(e.to_string().contains("absent du dossier"), "{e:#}");
    installer_rustc(&d);
    l.valider().unwrap();
    let s = l
        .lancer(
            "fn main() { println!(\"{}\", 6 * 7); }",
            Duration::from_secs(10),
        )
        .unwrap();
    assert!(s.reussi && s.sortie.contains("42"), "{s:?}");
    let e = l
        .executer(l.langage(), "fn main() { x }", Duration::from_secs(10))
        .unwrap();
    assert!(!e.reussi && e.erreur.contains("x"));
    // Le programme ne voit pas le disque du PC.
    let disque = l
        .executer(
            l.langage(),
            "fn main() { assert!(std::fs::read_dir(\"/\").is_ok()); }",
            Duration::from_secs(10),
        )
        .unwrap();
    assert!(!disque.reussi);
    let _ = std::fs::remove_dir_all(&racine);
}
