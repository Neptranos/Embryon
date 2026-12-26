//! Bac à sable d'Embryon : exécute du code (Python) sans risque pour le PC.
//!
//! Le programme est un module WebAssembly (CPython compilé pour WASI) exécuté par
//! wasmtime. Par construction il n'a :
//! - **aucun réseau** (WASI preview 1 n'a pas de sockets) ;
//! - **aucun fichier** hors de deux dossiers : la bibliothèque de Python, en lecture
//!   seule, et un dossier de travail vide, effacé après chaque exécution ;
//! - **aucune variable d'environnement** de Windows ni accès aux autres programmes ;
//! - une **limite de temps** (interruption par époque), de **mémoire** et de **disque**
//!   (taille et nombre de fichiers du dossier de travail, surveillés pendant l'exécution).
//!
//! La sortie (stdout/stderr) est capturée en mémoire, tronquée au-delà d'une taille fixe.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use wasmtime::{Config, Engine, Linker, Module, Store, StoreLimits, StoreLimitsBuilder};
use wasmtime_wasi::p1::WasiP1Ctx;
use wasmtime_wasi::p2::pipe::{MemoryInputPipe, MemoryOutputPipe};
use wasmtime_wasi::{FsPerms, I32Exit, WasiCtxBuilder};

/// Limites d'une exécution.
#[derive(Debug, Clone)]
pub struct Limites {
    /// Durée maximale.
    pub temps: Duration,
    /// Mémoire maximale du programme (octets).
    pub memoire: usize,
    /// Taille maximale gardée de chaque sortie (octets).
    pub sortie: usize,
}

impl Default for Limites {
    fn default() -> Self {
        Self {
            temps: Duration::from_secs(20),
            memoire: 512 << 20,
            sortie: 64 << 10,
        }
    }
}

/// Ce qu'une exécution peut écrire dans son dossier de travail, en plus des fichiers fournis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Disque {
    /// Taille totale (octets).
    pub octets: u64,
    /// Nombre de fichiers et de dossiers.
    pub fichiers: u64,
}

impl Default for Disque {
    fn default() -> Self {
        Self {
            octets: 256 << 20,
            fichiers: 10_000,
        }
    }
}

/// Le dossier de travail est mesuré à cet intervalle : c'est la durée pendant laquelle un
/// programme peut dépasser la limite avant d'être arrêté.
const SURVEILLANCE: Duration = Duration::from_millis(20);

/// Taille et nombre d'éléments d'un dossier, sans suivre les liens. S'arrête dès que
/// `plafond` est dépassé : le comptage reste court même face à des milliers de fichiers.
fn mesurer(dossier: &Path, plafond: Disque) -> Disque {
    let mut total = Disque {
        octets: 0,
        fichiers: 0,
    };
    let mut a_voir = vec![dossier.to_path_buf()];
    while let Some(d) = a_voir.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            total.fichiers += 1;
            // `metadata` sur le chemin, pas `DirEntry::metadata` : sous Windows, celle-ci
            // peut rendre une taille périmée pour un fichier encore ouvert.
            if let Ok(m) = std::fs::symlink_metadata(e.path()) {
                if m.is_dir() {
                    a_voir.push(e.path());
                } else {
                    total.octets = total.octets.saturating_add(m.len());
                }
            }
            if depasse(total, plafond) {
                return total;
            }
        }
    }
    total
}

fn depasse(total: Disque, plafond: Disque) -> bool {
    total.octets > plafond.octets || total.fichiers > plafond.fichiers
}

/// Pourquoi la surveillance a arrêté un programme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Arret {
    Temps,
    Disque,
}

/// Résultat d'une exécution.
#[derive(Debug, Clone)]
pub struct Resultat {
    pub sortie: String,
    pub erreurs: String,
    /// Code de sortie (0 = succès) ; `None` si le programme a été arrêté.
    pub code: Option<i32>,
    /// Arrêté pour avoir dépassé le temps permis.
    pub temps_depasse: bool,
    /// Arrêté pour avoir trop écrit dans son dossier de travail (expliqué dans `erreurs`).
    pub disque_depasse: bool,
    pub duree: Duration,
}

struct Etat {
    wasi: WasiP1Ctx,
    limites: StoreLimits,
}

/// Un programme WebAssembly prêt à être exécuté dans le bac à sable.
pub struct Bac {
    engine: Engine,
    module: Module,
    /// Dossier monté en lecture seule à la racine `/` (ex. bibliothèque de Python).
    racine: Option<PathBuf>,
    /// Où créer les dossiers de travail temporaires.
    travail: PathBuf,
    disque: Disque,
}

fn moteur() -> Result<Engine> {
    let mut c = Config::new();
    c.epoch_interruption(true);
    Ok(Engine::new(&c)?)
}

/// Compile (ou relit la version déjà compilée dans `cache`) un module .wasm.
fn charger_module(engine: &Engine, wasm: &Path, cache: Option<&Path>) -> Result<Module> {
    let meta =
        std::fs::metadata(wasm).with_context(|| format!("{} introuvable", wasm.display()))?;
    let Some(cache) = cache else {
        return Ok(Module::from_file(engine, wasm)?);
    };
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let nom = wasm
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("module");
    let fichier = cache.join(format!(
        "{nom}-{}-{}-{mtime}.cwasm",
        env!("CARGO_PKG_VERSION"),
        meta.len()
    ));
    if fichier.is_file() {
        // SAFETY : fichier produit par `Module::serialize` ci-dessous, dans le dossier
        // privé d'Embryon ; wasmtime vérifie aussi sa version et sa configuration.
        match unsafe { Module::deserialize_file(engine, &fichier) } {
            Ok(m) => return Ok(m),
            Err(e) => tracing::warn!("cache du bac à sable ignoré : {e:#}"),
        }
    }
    let module = Module::from_file(engine, wasm)?;
    std::fs::create_dir_all(cache).ok();
    if let Ok(octets) = module.serialize() {
        let tmp = fichier.with_extension("part");
        if std::fs::write(&tmp, octets).is_ok() {
            let _ = std::fs::rename(&tmp, &fichier);
        }
    }
    Ok(module)
}

static COMPTEUR: AtomicU64 = AtomicU64::new(0);

impl Bac {
    /// Prépare un module. `racine` est monté en lecture seule à `/`, `travail`
    /// accueille les dossiers temporaires, `cache` garde la version compilée.
    pub fn charger(
        wasm: &Path,
        racine: Option<&Path>,
        travail: &Path,
        cache: Option<&Path>,
    ) -> Result<Self> {
        let engine = moteur()?;
        let module = charger_module(&engine, wasm, cache)?;
        Ok(Self {
            engine,
            module,
            racine: racine.map(Path::to_path_buf),
            travail: travail.to_path_buf(),
            disque: Disque::default(),
        })
    }

    /// Change ce qu'un programme peut écrire dans son dossier de travail.
    pub fn avec_disque(mut self, disque: Disque) -> Self {
        self.disque = disque;
        self
    }

    /// Exécute le module avec ces arguments. `fichiers` sont écrits dans le dossier
    /// de travail, visible par le programme sous `/travail`.
    pub fn executer(
        &self,
        args: &[&str],
        fichiers: &[(&str, &[u8])],
        limites: &Limites,
    ) -> Result<Resultat> {
        self.executer_avec_entree(args, fichiers, &[], limites)
    }

    /// Comme [`executer`](Self::executer), avec un contenu à lire sur l'entrée standard.
    pub fn executer_avec_entree(
        &self,
        args: &[&str],
        fichiers: &[(&str, &[u8])],
        entree: &[u8],
        limites: &Limites,
    ) -> Result<Resultat> {
        let id = format!(
            "{}-{}",
            std::process::id(),
            COMPTEUR.fetch_add(1, Ordering::SeqCst)
        );
        let dossier = self.travail.join(id);
        std::fs::create_dir_all(&dossier)
            .with_context(|| format!("création de {}", dossier.display()))?;
        let r = self.executer_dans(&dossier, args, fichiers, entree, limites);
        let _ = std::fs::remove_dir_all(&dossier);
        r
    }

    fn executer_dans(
        &self,
        dossier: &Path,
        args: &[&str],
        fichiers: &[(&str, &[u8])],
        entree: &[u8],
        limites: &Limites,
    ) -> Result<Resultat> {
        for (nom, octets) in fichiers {
            deposer(dossier, nom, octets)?;
        }
        let sortie = MemoryOutputPipe::new(limites.sortie);
        let erreurs = MemoryOutputPipe::new(limites.sortie);
        let mut b = WasiCtxBuilder::new();
        b.args(args)
            .env("PYTHONDONTWRITEBYTECODE", "1")
            .env("PYTHONUNBUFFERED", "1")
            .env("HOME", "/travail")
            .stdin(MemoryInputPipe::new(entree.to_vec()))
            .stdout(sortie.clone())
            .stderr(erreurs.clone());
        if let Some(r) = &self.racine {
            b.preopened_dir(r, "/", FsPerms::ReadOnly)?;
        }
        b.preopened_dir(dossier, "/travail", FsPerms::ReadWrite)?;
        let etat = Etat {
            wasi: b.build_p1(),
            limites: StoreLimitsBuilder::new()
                .memory_size(limites.memoire)
                .instances(4)
                .tables(16)
                .memories(4)
                .build(),
        };
        let mut store = Store::new(&self.engine, etat);
        store.limiter(|e| &mut e.limites);
        store.set_epoch_deadline(1);

        let mut linker: Linker<Etat> = Linker::new(&self.engine);
        wasmtime_wasi::p1::add_to_linker_sync(&mut linker, |e: &mut Etat| &mut e.wasi)?;

        // Surveillance : au-delà du temps ou de la place permis, le programme est interrompu.
        // Les fichiers fournis ne comptent pas dans la place permise.
        let sans_limite = Disque {
            octets: u64::MAX,
            fichiers: u64::MAX,
        };
        let depart = mesurer(dossier, sans_limite);
        let plafond = Disque {
            octets: depart.octets.saturating_add(self.disque.octets),
            fichiers: depart.fichiers.saturating_add(self.disque.fichiers),
        };
        let (fin_tx, fin_rx) = std::sync::mpsc::channel::<()>();
        let engine = self.engine.clone();
        let temps = limites.temps;
        let surveille = dossier.to_path_buf();
        let surveillance = std::thread::spawn(move || {
            let debut = Instant::now();
            loop {
                let reste = temps.saturating_sub(debut.elapsed());
                let arret = if fin_rx.recv_timeout(reste.min(SURVEILLANCE)).is_ok() {
                    return None;
                } else if depasse(mesurer(&surveille, plafond), plafond) {
                    Arret::Disque
                } else if debut.elapsed() >= temps {
                    Arret::Temps
                } else {
                    continue;
                };
                engine.increment_epoch();
                return Some(arret);
            }
        });

        let debut = Instant::now();
        let issue = linker
            .instantiate(&mut store, &self.module)
            .and_then(|i| i.get_typed_func::<(), ()>(&mut store, "_start"))
            .and_then(|f| f.call(&mut store, ()));
        let duree = debut.elapsed();
        let _ = fin_tx.send(());
        let arret = surveillance.join().unwrap_or(None);
        drop(store);
        let temps_depasse = arret == Some(Arret::Temps);
        // Un programme qui finit entre deux mesures est jugé sur ce qu'il laisse.
        let disque_depasse =
            arret == Some(Arret::Disque) || depasse(mesurer(dossier, plafond), plafond);

        let sortie = String::from_utf8_lossy(&sortie.contents()).into_owned();
        let mut erreurs = String::from_utf8_lossy(&erreurs.contents()).into_owned();
        let code = match issue {
            _ if disque_depasse => {
                erreurs.push_str(&format!(
                    "\n[programme arrêté : il a trop écrit dans son dossier de travail ; limite : \
                     {} Mo et {} fichiers]",
                    self.disque.octets >> 20,
                    self.disque.fichiers
                ));
                None
            }
            Ok(()) => Some(0),
            Err(e) => match e.downcast_ref::<I32Exit>() {
                Some(x) => Some(x.0),
                None => {
                    if !temps_depasse {
                        // Piège (mémoire dépassée, instruction invalide…) : rapporté comme erreur.
                        erreurs.push_str(&format!("\n[programme arrêté : {e:#}]"));
                    }
                    None
                }
            },
        };
        Ok(Resultat {
            sortie,
            erreurs,
            code,
            temps_depasse,
            disque_depasse,
            duree,
        })
    }
}

/// Écrit un fichier de programme dans `dossier`, sous-dossiers compris (`paquet/a.py`),
/// jamais ailleurs.
pub fn deposer(dossier: &Path, nom: &str, octets: &[u8]) -> Result<()> {
    if nom.contains(['\\', ':'])
        || nom.split('/').count() > 8
        || nom.split('/').any(|p| p.is_empty() || p.starts_with('.'))
    {
        bail!("nom de fichier refusé : {nom}");
    }
    let f = dossier.join(nom);
    if let Some(d) = f.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(&f, octets).with_context(|| format!("écriture de {nom}"))
}

/// Python dans le bac à sable : CPython compilé pour WASI (`python.wasm` et son
/// dossier `lib/`, rangés ensemble dans `dossier`).
pub struct Python {
    bac: Bac,
}

impl Python {
    /// Fichier `python.wasm` attendu dans `dossier`.
    pub fn wasm(dossier: &Path) -> PathBuf {
        dossier.join("python.wasm")
    }

    pub fn present(dossier: &Path) -> bool {
        Self::wasm(dossier).is_file()
    }

    /// Charge Python (première fois : compilation, quelques secondes, puis cache).
    pub fn charger(dossier: &Path, travail: &Path, cache: &Path) -> Result<Self> {
        if !Self::present(dossier) {
            bail!(
                "Python du bac à sable absent ({}) : relance INSTALLER.cmd",
                Self::wasm(dossier).display()
            );
        }
        Ok(Self {
            bac: Bac::charger(&Self::wasm(dossier), Some(dossier), travail, Some(cache))?,
        })
    }

    /// Exécute un petit projet (plusieurs fichiers dans `/travail`, sous-dossiers
    /// compris, qui peuvent s'importer entre eux) en lançant `entree`.
    pub fn executer_projet(
        &self,
        fichiers: &[(&str, &[u8])],
        entree: &str,
        limites: &Limites,
    ) -> Result<Resultat> {
        let chemin = format!("/travail/{entree}");
        // Pas de -I : il retirerait le dossier du script des chemins d'import.
        self.bac
            .executer(&["python", "-E", "-s", &chemin], fichiers, limites)
    }

    /// Exécute un script Python qui lit `entree` sur son entrée standard.
    pub fn executer_avec_entree(
        &self,
        code: &str,
        entree: &[u8],
        limites: &Limites,
    ) -> Result<Resultat> {
        self.bac.executer_avec_entree(
            &["python", "-I", "/travail/script.py"],
            &[("script.py", code.as_bytes())],
            entree,
            limites,
        )
    }

    /// Exécute un script Python.
    pub fn executer(&self, code: &str, limites: &Limites) -> Result<Resultat> {
        self.bac.executer(
            &["python", "-I", "/travail/script.py"],
            &[("script.py", code.as_bytes())],
            limites,
        )
    }
}
