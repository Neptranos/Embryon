//! Le bac à sable tient ses promesses (modules de test en texte WebAssembly).

use std::path::PathBuf;
use std::time::Duration;

use embryon_sandbox::{Bac, Disque, Limites};

fn dossier(nom: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("embryon-bac-{nom}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn bac(nom: &str, wat: &str) -> Bac {
    let d = dossier(nom);
    let f = d.join(format!("{nom}.wat"));
    std::fs::write(&f, wat).unwrap();
    Bac::charger(&f, None, &d.join("travail"), None).unwrap()
}

const ECRIRE: &str = r#"
(module
  (import "wasi_snapshot_preview1" "fd_write" (func $fd_write (param i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 1)
  (data (i32.const 100) "bonjour\n")
  (func (export "_start")
    (i32.store (i32.const 0) (i32.const 100))
    (i32.store (i32.const 4) (i32.const 8))
    (drop (call $fd_write (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 20)))))
"#;

#[test]
fn sortie_capturee() {
    let r = bac("ecrire", ECRIRE)
        .executer(&["x"], &[], &Limites::default())
        .unwrap();
    assert_eq!(r.sortie, "bonjour\n");
    assert_eq!(r.code, Some(0));
}

#[test]
fn code_de_sortie() {
    let wat = r#"
(module
  (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
  (memory (export "memory") 1)
  (func (export "_start") (call $exit (i32.const 3))))
"#;
    let r = bac("sortie", wat)
        .executer(&["x"], &[], &Limites::default())
        .unwrap();
    assert_eq!(r.code, Some(3));
}

#[test]
fn boucle_infinie_arretee() {
    let wat = r#"
(module
  (memory (export "memory") 1)
  (func (export "_start") (loop $l (br $l))))
"#;
    let limites = Limites {
        temps: Duration::from_millis(300),
        ..Limites::default()
    };
    let r = bac("boucle", wat).executer(&["x"], &[], &limites).unwrap();
    assert!(r.temps_depasse);
    assert_eq!(r.code, None);
    assert!(r.duree < Duration::from_secs(5));
}

#[test]
fn memoire_limitee() {
    // Demande 1 Gio (16384 pages) : refusé, memory.grow renvoie -1 → code 1.
    let wat = r#"
(module
  (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
  (memory (export "memory") 1)
  (func (export "_start")
    (if (i32.eq (memory.grow (i32.const 16384)) (i32.const -1))
      (then (call $exit (i32.const 1))))
    (call $exit (i32.const 0))))
"#;
    let limites = Limites {
        memoire: 64 << 20,
        ..Limites::default()
    };
    let r = bac("memoire", wat).executer(&["x"], &[], &limites).unwrap();
    assert_eq!(r.code, Some(1), "{r:?}");
}

/// Ouvre un chemin relatif au dossier préouvert n° 3 (le seul : /travail) et renvoie l'erreur WASI.
fn ouvrir(chemin: &str) -> String {
    format!(
        r#"
(module
  (import "wasi_snapshot_preview1" "path_open"
    (func $open (param i32 i32 i32 i32 i32 i64 i64 i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
  (memory (export "memory") 1)
  (data (i32.const 100) "{chemin}")
  (func (export "_start")
    (call $exit
      (call $open (i32.const 3) (i32.const 0) (i32.const 100) (i32.const {n})
        (i32.const 0) (i64.const 2) (i64.const 0) (i32.const 0) (i32.const 48)))))
"#,
        n = chemin.len()
    )
}

#[test]
fn fichiers_hors_du_dossier_inaccessibles() {
    let b = bac("fichiers", &ouvrir("donnee.txt"));
    // Le fichier fourni est lisible…
    let r = b
        .executer(&["x"], &[("donnee.txt", b"42")], &Limites::default())
        .unwrap();
    assert_eq!(r.code, Some(0), "{r:?}");
    // … mais remonter au-dessus de /travail est refusé (ENOTCAPABLE = 76 ou EPERM = 63).
    let b = bac("evasion", &ouvrir("../../../../etc/passwd"));
    let r = b.executer(&["x"], &[], &Limites::default()).unwrap();
    assert_ne!(r.code, Some(0), "{r:?}");
}

#[test]
fn noms_de_fichiers_dangereux_refuses() {
    let b = bac("noms", ECRIRE);
    assert!(b
        .executer(&["x"], &[("../x", b"")], &Limites::default())
        .is_err());
}

/// Crée `gros` dans /travail, puis y écrit 64 Kio en boucle (`tours`, ou sans fin si 0).
fn remplir(tours: u32) -> String {
    format!(
        r#"
(module
  (import "wasi_snapshot_preview1" "path_open"
    (func $open (param i32 i32 i32 i32 i32 i64 i64 i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "fd_write" (func $fd_write (param i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 2)
  (data (i32.const 100) "gros")
  (func (export "_start") (local $i i32)
    (drop (call $open (i32.const 3) (i32.const 0) (i32.const 100) (i32.const 4)
      (i32.const 1) (i64.const 64) (i64.const 0) (i32.const 0) (i32.const 48)))
    (i32.store (i32.const 0) (i32.const 65536))
    (i32.store (i32.const 4) (i32.const 65536))
    (loop $l
      (drop (call $fd_write (i32.load (i32.const 48)) (i32.const 0) (i32.const 1) (i32.const 20)))
      (local.set $i (i32.add (local.get $i) (i32.const 1)))
      (br_if $l (i32.ne (local.get $i) (i32.const {tours}))))))
"#
    )
}

#[test]
fn disque_limite_pendant_l_execution() {
    let disque = Disque {
        octets: 4 << 20,
        fichiers: 10,
    };
    let b = bac("disque", &remplir(0)).avec_disque(disque);
    let r = b.executer(&["x"], &[], &Limites::default()).unwrap();
    assert!(r.disque_depasse && !r.temps_depasse, "{r:?}");
    assert_eq!(r.code, None);
    assert!(r.erreurs.contains("4 Mo"), "{}", r.erreurs);
    // Arrêté en route, pas au bout du temps permis.
    assert!(r.duree < Duration::from_secs(5), "{:?}", r.duree);
}

#[test]
fn disque_sous_la_limite() {
    let disque = Disque {
        octets: 4 << 20,
        fichiers: 10,
    };
    // 32 × 64 Kio = 2 Mo écrits ; les 8 Mo fournis ne comptent pas.
    let b = bac("petit", &remplir(32)).avec_disque(disque);
    let r = b
        .executer(
            &["x"],
            &[("fourni", &vec![0; 8 << 20])],
            &Limites::default(),
        )
        .unwrap();
    assert!(!r.disque_depasse, "{r:?}");
    assert_eq!(r.code, Some(0), "{r:?}");
}
