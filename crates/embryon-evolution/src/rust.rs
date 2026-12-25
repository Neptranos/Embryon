//! Exécuter du Rust en sécurité : `rustc` compile le programme pour **WebAssembly/WASI**
//! (`wasm32-wasip1`), puis le module tourne dans le même bac à sable que Python
//! (wasmtime : ni réseau, ni fichiers, temps et mémoire limités).
//!
//! La compilation elle-même ne lance aucun code du programme : un fichier seul, sans
//! Cargo ni dépendances, donc sans script de build ni macro procédurale étrangère. Elle
//! est limitée en temps.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};

use crate::code::{fin, Issue, Langage, Verificateur};

/// Cible WebAssembly utilisée.
pub const CIBLE: &str = "wasm32-wasip1";

static COMPTEUR: AtomicU64 = AtomicU64::new(0);

/// Rust compilé en WebAssembly, exécuté dans le bac à sable.
pub struct RustWasi {
    rustc: PathBuf,
    travail: PathBuf,
}

impl RustWasi {
    /// Trouve `rustc` (variable `EMBRYON_RUSTC`, sinon `~/.cargo/bin`, sinon le PATH)
    /// et vérifie que la cible WebAssembly est installée
    /// (`rustup target add wasm32-wasip1`, fait par INSTALLER.cmd).
    pub fn trouver(travail: &Path) -> Result<Self> {
        let exe = if cfg!(windows) { "rustc.exe" } else { "rustc" };
        let candidats: Vec<PathBuf> = std::env::var_os("EMBRYON_RUSTC")
            .map(PathBuf::from)
            .into_iter()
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
        if !fichiers.iter().any(|(n, _)| *n == "main.rs") {
            bail!("un projet Rust a besoin de main.rs");
        }
        for (n, _) in fichiers {
            if n.contains(['/', '\\']) || n.starts_with('.') || !n.ends_with(".rs") {
                bail!("fichier refusé dans un projet Rust à plat : {n}");
            }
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

    fn executer_dans(
        &self,
        dossier: &Path,
        fichiers: &[(&str, &str)],
        limite: Duration,
    ) -> Result<Issue> {
        let source = dossier.join("main.rs");
        let wasm = dossier.join("main.wasm");
        for (n, contenu) in fichiers {
            std::fs::write(dossier.join(n), contenu)?;
        }
        let mut enfant = Command::new(&self.rustc)
            .args([
                "--edition",
                "2021",
                "--target",
                CIBLE,
                "-C",
                "opt-level=1",
                "--crate-name",
                "main",
            ])
            .arg("-o")
            .arg(&wasm)
            .arg(&source)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .context("lancement de rustc")?;
        // Compilation limitée à 60 s.
        let debut = Instant::now();
        let statut = loop {
            if let Some(s) = enfant.try_wait()? {
                break Some(s);
            }
            if debut.elapsed() > Duration::from_secs(60) {
                let _ = enfant.kill();
                let _ = enfant.wait();
                break None;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let mut erreurs = String::new();
        if let Some(mut e) = enfant.stderr.take() {
            let _ = std::io::Read::read_to_string(&mut e, &mut erreurs);
        }
        match statut {
            None => {
                return Ok(Issue {
                    reussi: false,
                    erreur: "compilation trop longue".into(),
                    ..Issue::default()
                })
            }
            Some(s) if !s.success() => {
                return Ok(Issue {
                    reussi: false,
                    erreur: fin(&erreurs, 1500),
                    ..Issue::default()
                })
            }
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
        assert!(r.executer_projet(&[("lib.rs", "")], l).is_err());
        assert!(r
            .executer_projet(&[("main.rs", "fn main(){}"), ("../x.rs", "")], l)
            .is_err());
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
