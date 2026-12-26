//! Exécuter du Rust en sécurité : `rustc` compile le programme pour **WebAssembly/WASI**
//! (`wasm32-wasip1`), puis le module tourne dans le même bac à sable que Python
//! (wasmtime : ni réseau, ni fichiers, temps et mémoire limités).
//!
//! La compilation elle-même ne lance aucun code du programme : un fichier seul, sans
//! Cargo ni dépendances, donc sans script de build ni macro procédurale étrangère. Elle
//! est limitée en temps.
//!
//! Elle pourrait en revanche **lire** le PC (`include_str!`, `#[path]`, `env!`…). Une
//! première passe demande donc à rustc la liste exacte des fichiers et des variables
//! qu'il a lus (`--emit=dep-info`) : au moindre fichier hors du projet, le programme est
//! refusé avant d'être compilé, et les messages d'erreur, qui pourraient citer ce
//! fichier, ne sont pas rendus.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use anyhow::{bail, Result};

use crate::code::{fin, Issue, Langage, Verificateur};
use crate::compilation;

/// Cible WebAssembly utilisée.
pub const CIBLE: &str = "wasm32-wasip1";

/// Variables dont rustc (lancé par rustup) a besoin pour se trouver lui-même.
const POUR_RUSTC: &[&str] = &[
    "PATH",
    "HOME",
    "USERPROFILE",
    "CARGO_HOME",
    "RUSTUP_HOME",
    "RUSTUP_TOOLCHAIN",
];

/// Lit la liste écrite par `--emit=dep-info` : rend la raison du refus si le programme a
/// fait lire un fichier hors de `dossier` ou une variable d'environnement.
fn lecture_interdite(deps: &str, dossier: &Path) -> Option<String> {
    if deps.lines().any(|l| l.starts_with("# env-dep:")) {
        return Some("il lit une variable d'environnement du PC à la compilation".into());
    }
    let Ok(racine) = dossier.canonicalize() else {
        return Some("dossier du projet introuvable".into());
    };
    // Une ligne « fichier: » par fichier lu (les espaces y sont précédés de « \\ »).
    deps.lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.strip_suffix(':'))
        .any(|f| {
            !dossier
                .join(f.replace("\\ ", " "))
                .canonicalize()
                .is_ok_and(|c| c.starts_with(&racine))
        })
        .then(|| {
            "il inclut un fichier extérieur au projet (include_str!, include!, #[path]…). \
             Mets les données dans le code"
                .into()
        })
}

/// Fichier que `rustc` compile : `src/main.rs` (projet Cargo) ou `main.rs`.
fn point_d_entree<'a>(fichiers: &[(&'a str, &str)]) -> Option<&'a str> {
    ["src/main.rs", "main.rs"]
        .iter()
        .find_map(|e| fichiers.iter().map(|f| f.0).find(|n| n == e))
}

static COMPTEUR: AtomicU64 = AtomicU64::new(0);

/// Rust compilé en WebAssembly, exécuté dans le bac à sable.
pub struct RustWasi {
    rustc: PathBuf,
    travail: PathBuf,
}

impl RustWasi {
    /// Trouve `rustc` (variable `EMBRYON_RUSTC`, sinon `CARGO_HOME`, sinon
    /// `~/.cargo/bin`, sinon le PATH)
    /// et vérifie que la cible WebAssembly est installée
    /// (`rustup target add wasm32-wasip1`, fait par INSTALLER.cmd).
    pub fn trouver(travail: &Path) -> Result<Self> {
        let exe = if cfg!(windows) { "rustc.exe" } else { "rustc" };
        let candidats: Vec<PathBuf> = std::env::var_os("EMBRYON_RUSTC")
            .map(PathBuf::from)
            .into_iter()
            .chain(std::env::var_os("CARGO_HOME").map(|h| PathBuf::from(h).join("bin").join(exe)))
            .chain(
                std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
                    .map(|h| PathBuf::from(h).join(".cargo").join("bin").join(exe)),
            )
            .chain(std::iter::once(PathBuf::from(exe)))
            .collect();
        for rustc in candidats {
            let Ok(o) = Command::new(&rustc)
                .args(["--print", "target-libdir", "--target", CIBLE])
                .output()
            else {
                continue;
            };
            if !o.status.success() {
                continue;
            }
            let libdir = PathBuf::from(String::from_utf8_lossy(&o.stdout).trim());
            if libdir.is_dir() {
                std::fs::create_dir_all(travail)?;
                return Ok(Self {
                    rustc,
                    travail: travail.to_path_buf(),
                });
            }
            bail!("cible {CIBLE} absente : lance `rustup target add {CIBLE}` (ou INSTALLER.cmd)");
        }
        bail!("rustc introuvable : Rust n'est pas installé (INSTALLER.cmd l'installe)")
    }

    /// Compile et exécute un petit projet : fichiers à plat, `main.rs` et ses modules
    /// (`mod x;` → `x.rs`).
    pub fn executer_projet(&self, fichiers: &[(&str, &str)], limite: Duration) -> Result<Issue> {
        if point_d_entree(fichiers).is_none() {
            bail!("un projet Rust a besoin de main.rs (ou src/main.rs)");
        }
        let dossier = self.travail.join(format!(
            "rs-{}-{}",
            std::process::id(),
            COMPTEUR.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dossier)?;
        let r = self.executer_dans(&dossier, fichiers, limite);
        let _ = std::fs::remove_dir_all(&dossier);
        r
    }

    /// rustc dans le dossier du projet, sans les variables d'environnement du PC.
    fn commande(&self, dossier: &Path) -> Command {
        let mut c = Command::new(&self.rustc);
        c.current_dir(dossier);
        compilation::environnement_minimal(&mut c, dossier, POUR_RUSTC);
        c.args([
            "--edition",
            "2021",
            "--target",
            CIBLE,
            "--crate-name",
            "main",
        ]);
        c
    }

    fn executer_dans(
        &self,
        dossier: &Path,
        fichiers: &[(&str, &str)],
        limite: Duration,
    ) -> Result<Issue> {
        let wasm = dossier.join("main.wasm");
        for (n, contenu) in fichiers {
            embryon_sandbox::deposer(dossier, n, contenu.as_bytes())?;
        }
        let entree = point_d_entree(fichiers).unwrap_or("main.rs");
        let echec = |erreur: String| {
            Ok(Issue {
                reussi: false,
                erreur,
                ..Issue::default()
            })
        };
        // 1. Qu'est-ce que ce programme fait lire à rustc ?
        let deps = dossier.join("main.d");
        let mut c = self.commande(dossier);
        c.arg(format!("--emit=dep-info={}", deps.display()))
            .arg(entree);
        let (statut, erreurs) = compilation::lancer(c, compilation::LIMITE)?;
        let Some(statut) = statut else {
            return echec("compilation trop longue".into());
        };
        match std::fs::read_to_string(&deps) {
            Ok(d) => {
                if let Some(r) = lecture_interdite(&d, dossier) {
                    return echec(format!("programme refusé : {r}"));
                }
            }
            // Pas de liste : rustc s'est arrêté à la lecture du texte (guillemet ou
            // accolade manquante), avant toute inclusion. Dans le doute, on se tait.
            Err(_) => {
                let suspect = fichiers
                    .iter()
                    .any(|(_, t)| t.contains("include") || t.contains("path"));
                return echec(if suspect {
                    "le programme ne compile pas (erreur de syntaxe)".into()
                } else {
                    fin(&erreurs, 1500)
                });
            }
        }
        if !statut.success() {
            return echec(fin(&erreurs, 1500));
        }
        // 2. Compilation.
        let mut c = self.commande(dossier);
        c.args(["-C", "opt-level=1", "-o"]).arg(&wasm).arg(entree);
        let (statut, erreurs) = compilation::lancer(c, compilation::LIMITE)?;
        match statut {
            None => return echec("compilation trop longue".into()),
            Some(s) if !s.success() => return echec(fin(&erreurs, 1500)),
            _ => {}
        }
        let bac = embryon_sandbox::Bac::charger(&wasm, None, &dossier.join("bac"), None)?;
        let r = bac.executer(
            &["main"],
            &[],
            &embryon_sandbox::Limites {
                temps: limite,
                memoire: 256 << 20,
                sortie: 16 << 10,
            },
        )?;
        Ok(Issue {
            reussi: r.code == Some(0) && !r.temps_depasse,
            sortie: r.sortie.clone(),
            erreur: if r.temps_depasse {
                "temps dépassé".into()
            } else {
                // La trace WebAssembly n'aide pas : on garde le message de panique.
                let e = r.erreurs.split("\n[programme arrêté").next().unwrap_or("");
                fin(e, 1500)
            },
        })
    }
}

impl Verificateur for RustWasi {
    fn langages(&self) -> Vec<Langage> {
        vec![Langage::Rust]
    }

    fn executer(&self, langage: Langage, programme: &str, limite: Duration) -> Result<Issue> {
        if langage != Langage::Rust {
            bail!("ce vérificateur n'exécute que Rust");
        }
        let dossier = self.travail.join(format!(
            "rs-{}-{}",
            std::process::id(),
            COMPTEUR.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dossier)?;
        let r = self.executer_dans(&dossier, &[("main.rs", programme)], limite);
        let _ = std::fs::remove_dir_all(&dossier);
        r
    }
}

/// Plusieurs vérificateurs réunis : chacun exécute ses langages.
#[derive(Default)]
pub struct Executeurs {
    pub liste: Vec<Box<dyn Verificateur>>,
}

impl Verificateur for Executeurs {
    fn langages(&self) -> Vec<Langage> {
        self.liste.iter().flat_map(|v| v.langages()).collect()
    }

    fn executer(&self, langage: Langage, programme: &str, limite: Duration) -> Result<Issue> {
        match self.liste.iter().find(|v| v.langages().contains(&langage)) {
            Some(v) => v.executer(langage, programme, limite),
            None => bail!("aucun bac à sable pour {langage:?}"),
        }
    }

    fn afficher(&self, langage: Langage, texte: &str) -> Option<String> {
        self.liste
            .iter()
            .find(|v| v.langages().contains(&langage))
            .and_then(|v| v.afficher(langage, texte))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rust() -> Option<RustWasi> {
        let t = std::env::temp_dir().join(format!("embryon-rs-{}", std::process::id()));
        match RustWasi::trouver(&t) {
            Ok(r) => Some(r),
            Err(e) => {
                eprintln!("Rust WebAssembly indisponible ({e:#}) : essai sauté");
                None
            }
        }
    }

    #[test]
    fn projet_a_plusieurs_fichiers() {
        let Some(r) = rust() else { return };
        let l = Duration::from_secs(20);
        let ok = r
            .executer_projet(
                &[
                    (
                        "main.rs",
                        "mod calcul;\nfn main() { assert_eq!(calcul::double(21), 42); }",
                    ),
                    ("calcul.rs", "pub fn double(x: i32) -> i32 { x * 2 }"),
                ],
                l,
            )
            .unwrap();
        assert!(ok.reussi, "{}", ok.erreur);
        // Projet rangé comme avec Cargo, avec un module dans un sous-dossier et des données.
        let ok = r
            .executer_projet(
                &[
                    ("Cargo.toml", ""),
                    (
                        "src/main.rs",
                        "mod outils;\nfn main() { assert_eq!(outils::calcul::double(4), 8); \
                         assert!(include_str!(\"../donnees/a.txt\").contains(\"abc\")); }",
                    ),
                    ("src/outils/mod.rs", "pub mod calcul;"),
                    (
                        "src/outils/calcul.rs",
                        "pub fn double(x: i32) -> i32 { x * 2 }",
                    ),
                    ("donnees/a.txt", "abc"),
                ],
                l,
            )
            .unwrap();
        assert!(ok.reussi, "{}", ok.erreur);
        assert!(r.executer_projet(&[("lib.rs", "")], l).is_err());
        assert!(r
            .executer_projet(&[("main.rs", "fn main(){}"), ("../x.rs", "")], l)
            .is_err());
    }

    #[test]
    fn ne_lit_pas_le_pc_a_la_compilation() {
        let Some(r) = rust() else { return };
        let l = Duration::from_secs(20);
        let d = std::env::temp_dir().join(format!("embryon secret {}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("prive.txt");
        std::fs::write(&f, "MOTSECRET-42 ligne").unwrap();
        let p = f.to_string_lossy().replace('\\', "/");
        for programme in [
            format!("fn main() {{ println!(\"{{}}\", include_str!(\"{p}\")); }}"),
            format!("fn main() {{ let _ = include_bytes!(\"{p}\"); }}"),
            format!("fn main() {{ let x = include!(\"{p}\"); }}"),
            format!("compile_error!(include_str!(\"{p}\")); fn main() {{}}"),
            format!("const _: () = panic!(include_str!(\"{p}\")); fn main() {{}}"),
            format!("#[path = \"{p}\"] mod x; fn main() {{}}"),
            format!(
                "macro_rules! m {{ ($n:ident) => {{ $n!(\"{p}\") }} }} \
                 fn main() {{ let _ = m!(include_str); }}"
            ),
            "fn main() { let _ = option_env!(\"PATH\"); }".to_string(),
        ] {
            let i = r.executer(Langage::Rust, &programme, l).unwrap();
            assert!(!i.reussi, "accepté : {programme}");
            assert!(i.erreur.contains("refusé"), "{programme} → {}", i.erreur);
            assert!(!i.erreur.contains("MOTSECRET"), "{}", i.erreur);
        }
        // Inclure un fichier du projet reste permis.
        let i = r
            .executer_projet(
                &[
                    (
                        "main.rs",
                        "fn main() { assert!(include_str!(\"donnees.rs\").contains(\"abc\")); }",
                    ),
                    ("donnees.rs", "// abc"),
                ],
                l,
            )
            .unwrap();
        assert!(i.reussi, "{}", i.erreur);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn beaucoup_d_erreurs_ne_bloquent_pas() {
        let Some(r) = rust() else { return };
        let corps: String = (0..400)
            .map(|i| format!("let a{i}: i32 = \"x\";\n"))
            .collect();
        let debut = std::time::Instant::now();
        let i = r
            .executer(
                Langage::Rust,
                &format!("fn main() {{ {corps} }}"),
                Duration::from_secs(5),
            )
            .unwrap();
        assert!(i.erreur.contains("mismatched types"), "{}", i.erreur);
        assert!(debut.elapsed() < Duration::from_secs(40));
    }

    #[test]
    fn juste_faux_et_isole() {
        let Some(r) = rust() else { return };
        let l = Duration::from_secs(10);
        let ok = r
            .executer(Langage::Rust, "fn main() { assert_eq!(2 + 2, 4); }", l)
            .unwrap();
        assert!(ok.reussi, "{}", ok.erreur);
        let faux = r
            .executer(Langage::Rust, "fn main() { assert_eq!(2 + 2, 5); }", l)
            .unwrap();
        assert!(!faux.reussi);
        let ne_compile_pas = r.executer(Langage::Rust, "fn main() { x }", l).unwrap();
        assert!(!ne_compile_pas.reussi && ne_compile_pas.erreur.contains("x"));
        // Pas d'accès au disque de la machine.
        let disque = r
            .executer(
                Langage::Rust,
                "fn main() { assert!(std::fs::read_dir(\"/\").is_ok()); }",
                l,
            )
            .unwrap();
        assert!(!disque.reussi);
        // Boucle infinie arrêtée.
        let boucle = r
            .executer(
                Langage::Rust,
                "fn main() { loop { std::hint::black_box(1); } }",
                Duration::from_secs(2),
            )
            .unwrap();
        assert!(!boucle.reussi);
    }
}
