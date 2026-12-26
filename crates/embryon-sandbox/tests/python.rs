//! Python réel dans le bac à sable (si `EMBRYON_PYTHON_WASI` désigne son dossier ;
//! la CI Windows l'installe avec scripts/windows/bac-a-sable.ps1).

use std::path::PathBuf;
use std::time::Duration;

use embryon_sandbox::{Limites, Python};

fn python() -> Option<Python> {
    let d = PathBuf::from(std::env::var_os("EMBRYON_PYTHON_WASI")?);
    let t = std::env::temp_dir().join(format!("embryon-python-{}", std::process::id()));
    Some(Python::charger(&d, &t.join("travail"), &t.join("cache")).expect("chargement de Python"))
}

#[test]
fn python_isole() {
    let Some(py) = python() else {
        eprintln!("EMBRYON_PYTHON_WASI absent : essai sauté");
        return;
    };
    let l = Limites::default();
    let r = py
        .executer(
            "import math, json\nprint(json.dumps({'r': math.factorial(20)}))",
            &l,
        )
        .unwrap();
    assert_eq!(r.code, Some(0), "{r:?}");
    assert_eq!(r.sortie.trim(), r#"{"r": 2432902008176640000}"#);

    // Pas de réseau.
    let r = py
        .executer("import socket\ns = socket.create_connection(('1.1.1.1', 80), timeout=2)\nprint('connecté')", &l)
        .unwrap();
    assert!(!r.sortie.contains("connecté"), "{r:?}");

    // Pas de fichiers du PC ; écrire dans /travail marche.
    let r = py
        .executer(
            "import os\nopen('/travail/a.txt','w').write('ok')\nprint(open('/travail/a.txt').read())\n\
             try:\n    open('/lib/x.txt','w')\n    print('ecrit')\nexcept OSError:\n    print('refuse')\n\
             print(sorted(os.listdir('/')))",
            &l,
        )
        .unwrap();
    assert!(r.sortie.starts_with("ok\nrefuse\n"), "{r:?}");
    assert!(
        !r.sortie.contains("Users") && !r.sortie.contains("Windows"),
        "{r:?}"
    );

    // Boucle infinie arrêtée.
    let r = py
        .executer(
            "while True: pass",
            &Limites {
                temps: Duration::from_secs(2),
                ..l.clone()
            },
        )
        .unwrap();
    assert!(r.temps_depasse, "{r:?}");

    // Erreur Python rapportée.
    let r = py.executer("1/0", &l).unwrap();
    assert_ne!(r.code, Some(0));
    assert!(r.erreurs.contains("ZeroDivisionError"), "{r:?}");
}

#[test]
fn projet_a_plusieurs_fichiers() {
    let Some(py) = python() else {
        eprintln!("EMBRYON_PYTHON_WASI absent : essai sauté");
        return;
    };
    let r = py
        .executer_projet(
            &[
                ("outils.py", b"def double(x):\n    return 2 * x\n"),
                ("jeu/__init__.py", b""),
                (
                    "jeu/regles.py",
                    b"def points():\n    return int(open('/travail/donnees/n.txt').read())\n",
                ),
                ("donnees/n.txt", b"7"),
                (
                    "tests.py",
                    b"import outils\nfrom jeu.regles import points\nassert outils.double(21) == 42 and points() == 7\nprint('ok')\n",
                ),
            ],
            "tests.py",
            &Limites::default(),
        )
        .unwrap();
    assert_eq!(r.code, Some(0), "{r:?}");
    assert_eq!(r.sortie.trim(), "ok");
}
