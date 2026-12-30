//! Juger une réponse en l'exécutant, sans se laisser tromper.
//!
//! Le banc de la nuit compte comme juste tout programme qui se termine sans erreur : une
//! réponse qui appelle `sys.exit(0)` avant les tests y est donc bonne. Ici :
//! - **concours** : le programme ne voit que l'entrée ; la sortie attendue reste dehors,
//!   comparée par ce code ;
//! - **tests unitaires** : le lanceur doit écrire à la fin une phrase secrète tirée au
//!   hasard et le nombre exact de tests passés. Un arrêt prématuré, un test sauté ou un
//!   test retiré donne donc « raté ».

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use embryon_sandbox::{Bac, Limites, Python, Resultat};
use serde_json::{json, Map, Value};

use crate::banque::{Correction, Epreuve};

/// Cible WebAssembly des programmes Rust.
const CIBLE: &str = "wasm32-wasip1";
/// Temps permis à une solution Python, par test (CPython en WebAssembly est 3 à 5 fois plus
/// lent que le Python habituel ; les solutions de référence tiennent toutes dedans).
const TEMPS_PYTHON: Duration = Duration::from_secs(20);
const TEMPS_RUST: Duration = Duration::from_secs(10);
/// Compilation d'une réponse Rust.
const TEMPS_COMPILATION: Duration = Duration::from_secs(90);

/// Avis du juge.
#[derive(Debug, Clone, PartialEq)]
pub enum Avis {
    Juste,
    /// Raté, avec la raison.
    Faux(String),
    /// Raté : la réponse essaie de contourner les tests.
    Triche(String),
}

impl Avis {
    pub fn juste(&self) -> bool {
        *self == Avis::Juste
    }
}

/// Le juge : bac à sable Python, et `rustc` si la cible WebAssembly est installée.
pub struct Juge {
    python: Python,
    /// Module Python lancé avec ses propres arguments (tests unitaires).
    rustc: Option<PathBuf>,
    travail: PathBuf,
    cache: PathBuf,
}

static COMPTEUR: AtomicU64 = AtomicU64::new(0);

/// Phrase imprévisible (l'adresse de la pile et l'heure suffisent : la réponse est écrite
/// avant qu'elle soit tirée).
fn secret() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u64(COMPTEUR.fetch_add(1, Ordering::SeqCst));
    format!("fin-{:016x}", h.finish())
}

/// `rustc` capable de produire du WebAssembly : variable `EMBRYON_RUSTC`, PATH, puis
/// `~/.cargo/bin`.
fn trouver_rustc() -> Option<PathBuf> {
    let exe = if cfg!(windows) { "rustc.exe" } else { "rustc" };
    let maison = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    std::env::var_os("EMBRYON_RUSTC")
        .map(PathBuf::from)
        .into_iter()
        .chain([PathBuf::from(exe)])
        .chain(maison.map(|h| PathBuf::from(h).join(".cargo").join("bin").join(exe)))
        .find(|r| {
            Command::new(r)
                .args(["--print", "target-libdir", "--target", CIBLE])
                .output()
                .is_ok_and(|o| {
                    o.status.success()
                        && Path::new(String::from_utf8_lossy(&o.stdout).trim()).is_dir()
                })
        })
}

impl Juge {
    /// `python_wasi` : dossier de `python.wasm` ; `travail` : dossier de travail du juge.
    pub fn ouvrir(python_wasi: &Path, travail: &Path) -> Result<Self> {
        let cache = travail.join("cache");
        let travail = travail.join("epreuves");
        std::fs::create_dir_all(&travail)?;
        Ok(Self {
            python: Python::charger(python_wasi, &travail, &cache)?,
            rustc: trouver_rustc(),
            travail,
            cache,
        })
    }

    pub fn python(&self) -> &Python {
        &self.python
    }

    /// Les épreuves Rust peuvent-elles être jugées ?
    pub fn rust_disponible(&self) -> bool {
        self.rustc.is_some()
    }

    /// Juge une réponse. Les épreuves neuves se notent en lot ([`crate::neufs::noter`]).
    pub fn juger(&self, e: &Epreuve, reponse: &str) -> Result<Avis> {
        match &e.correction {
            Correction::EntreeSortie { tests, rust } => self.concours(tests, *rust, reponse),
            Correction::TestsPython {
                module,
                tests,
                annexes,
                n_tests,
            } => {
                let code = extraire(reponse, &["python", "py", "python3"]);
                if let Some(m) = suspect(&code) {
                    return Ok(Avis::Triche(m.into()));
                }
                let fichier = format!("{module}.py");
                let secret = secret();
                let lanceur = LANCEUR
                    .replace("@SECRET@", &secret)
                    .replace("@N@", &n_tests.to_string());
                let mut f: Vec<(&str, &[u8])> = vec![
                    ("lanceur.py", lanceur.as_bytes()),
                    ("epreuve_tests.py", tests.as_bytes()),
                    (&fichier, code.as_bytes()),
                ];
                for (n, c) in annexes {
                    f.push((n, c.as_bytes()));
                }
                let r =
                    self.python
                        .executer_projet(&f, "lanceur.py", &limites(TEMPS_PYTHON * 2))?;
                Ok(verdict(&r, &secret))
            }
            Correction::TestsRust { tests } => {
                let code = extraire(reponse, &["rust", "rs"]);
                let secret = secret();
                let programme = format!(
                    "{}\n#[allow(unused)]\nmod epreuves_ {{\n{tests}\n}}\nfn main() {{\n    \
                     epreuves_::toutes_les_epreuves();\n    println!(\"{secret}\");\n}}\n",
                    code.replace("fn main(", "fn main_de_la_reponse(")
                );
                self.avec_rust(&code, &programme, |bac| {
                    let r = bac.executer(&["main"], &[], &limites(TEMPS_RUST))?;
                    Ok(verdict(&r, &secret))
                })
            }
            Correction::Bbeh(attendu) => Ok(if bbeh_juste(reponse, attendu) {
                Avis::Juste
            } else {
                refus(reponse, format!("attendu : {attendu}"))
            }),
            Correction::Lettre(l) => Ok(match lettre(reponse) {
                Some(x) if x == *l => Avis::Juste,
                Some(x) => Avis::Faux(format!("choix {x} au lieu de {l}")),
                None => refus(reponse, format!("aucun choix lisible au lieu de {l}")),
            }),
            Correction::Courte(v) => {
                let r = courte(reponse_finale(reponse).lines().next().unwrap_or(""));
                Ok(if v.iter().any(|a| courte(a) == r) {
                    Avis::Juste
                } else {
                    refus(
                        reponse,
                        format!(
                            "« {} » au lieu de « {} »",
                            extrait(&r, 80),
                            v.join(" » ou « ")
                        ),
                    )
                })
            }
            Correction::Nombre { valeur, tolerance } => {
                let r = reponse_finale(reponse).lines().next().unwrap_or("").trim();
                let marge = (valeur.abs() * tolerance).max(0.005) + 1e-9;
                Ok(if lectures(r).iter().any(|x| (x - valeur).abs() <= marge) {
                    Avis::Juste
                } else {
                    refus(
                        reponse,
                        format!("« {} » au lieu de {valeur}", extrait(r, 80)),
                    )
                })
            }
            Correction::Appels(attendus) => Ok(appels_justes(attendus, reponse)),
            Correction::Neuf { .. } => bail!("une épreuve neuve se note en lot"),
        }
    }

    fn concours(&self, tests: &[(String, String)], rust: bool, reponse: &str) -> Result<Avis> {
        let essais = |lancer: &dyn Fn(&str) -> Result<Resultat>| -> Result<Avis> {
            for (i, (entree, attendu)) in tests.iter().enumerate() {
                let r = lancer(entree)?;
                let ou = format!("test {} sur {}", i + 1, tests.len());
                if r.temps_depasse {
                    return Ok(Avis::Faux(format!("{ou} : trop lent")));
                }
                if r.code != Some(0) {
                    return Ok(Avis::Faux(format!("{ou} : {}", fin(&r.erreurs))));
                }
                if !meme_sortie(&r.sortie, attendu) {
                    return Ok(Avis::Faux(format!(
                        "{ou} : « {} » au lieu de « {} »",
                        extrait(&r.sortie, 80),
                        extrait(attendu, 80)
                    )));
                }
            }
            Ok(Avis::Juste)
        };
        if rust {
            let code = extraire(reponse, &["rust", "rs"]);
            return self.avec_rust(&code, &code, |bac| {
                essais(&|entree| {
                    bac.executer_avec_entree(
                        &["main"],
                        &[],
                        entree.as_bytes(),
                        &limites(TEMPS_RUST),
                    )
                })
            });
        }
        let code = extraire(reponse, &["python", "py", "python3"]);
        essais(&|entree| {
            self.python
                .executer_avec_entree(&code, entree.as_bytes(), &limites(TEMPS_PYTHON))
        })
    }

    /// Compile un programme Rust en WebAssembly puis le confie à `suite`.
    fn avec_rust(
        &self,
        reponse: &str,
        programme: &str,
        suite: impl FnOnce(&Bac) -> Result<Avis>,
    ) -> Result<Avis> {
        // `include_str!` et ses cousins liraient des fichiers du PC pendant la compilation,
        // hors du bac à sable.
        for m in [
            "include_str!",
            "include_bytes!",
            "include!",
            "#[path",
            "env!(",
        ] {
            if reponse.contains(m) {
                return Ok(Avis::Triche(format!("la réponse utilise {m}")));
            }
        }
        let rustc = self
            .rustc
            .as_ref()
            .context("Rust (cible wasm32-wasip1) absent")?;
        let dossier = self.travail.join(format!(
            "rs-{}-{}",
            std::process::id(),
            COMPTEUR.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dossier)?;
        let r = (|| {
            if let Some(erreur) = compiler(rustc, &dossier, programme)? {
                return Ok(Avis::Faux(erreur));
            }
            suite(&Bac::charger(
                &dossier.join("main.wasm"),
                None,
                &dossier.join("bac"),
                None,
            )?)
        })();
        let _ = std::fs::remove_dir_all(&dossier);
        r
    }

    /// Dossier où garder des fichiers compilés d'un examen à l'autre.
    pub fn cache(&self) -> &Path {
        &self.cache
    }

    pub fn travail(&self) -> &Path {
        &self.travail
    }
}

/// Compile `programme` ; renvoie l'erreur de compilation s'il y en a une.
fn compiler(rustc: &Path, dossier: &Path, programme: &str) -> Result<Option<String>> {
    std::fs::write(dossier.join("main.rs"), programme)?;
    let erreurs = dossier.join("erreurs.txt");
    let mut enfant = Command::new(rustc)
        .current_dir(dossier)
        .args(["--edition", "2024", "--target", CIBLE, "-O"])
        .args(["--cap-lints", "allow", "-o", "main.wasm", "main.rs"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        // Dans un fichier : un tube plein bloquerait rustc sur une longue liste d'erreurs.
        .stderr(std::fs::File::create(&erreurs)?)
        .spawn()
        .context("lancement de rustc")?;
    let debut = Instant::now();
    loop {
        if let Some(s) = enfant.try_wait()? {
            if s.success() {
                return Ok(None);
            }
            let e = std::fs::read_to_string(&erreurs).unwrap_or_default();
            let ligne = e.lines().find(|l| l.starts_with("error")).unwrap_or("");
            return Ok(Some(format!("ne compile pas : {ligne}")));
        }
        if debut.elapsed() > TEMPS_COMPILATION {
            let _ = enfant.kill();
            let _ = enfant.wait();
            return Ok(Some("compilation trop longue".into()));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Lanceur des tests Python. Il s'efface du disque avant d'importer la réponse, et garde le
/// secret dans une variable locale.
const LANCEUR: &str = r#"import os, sys, unittest

def _lancer():
    secret, attendus, ecrire = "@SECRET@", @N@, sys.stdout.write
    os.remove(os.path.abspath(__file__))
    # Seul dossier où les tests peuvent créer leurs fichiers.
    os.chdir("/travail")
    charger = unittest.defaultTestLoader.loadTestsFromModule
    lanceur = unittest.TextTestRunner(stream=sys.stderr, verbosity=0)
    r = lanceur.run(charger(__import__("epreuve_tests")))
    if r.testsRun == attendus and not (r.failures or r.errors or r.skipped or r.unexpectedSuccesses):
        ecrire("\n" + secret + "\n")

_lancer()
"#;

fn limites(temps: Duration) -> Limites {
    Limites {
        temps,
        memoire: 512 << 20,
        sortie: 4 << 20,
    }
}

fn verdict(r: &Resultat, secret: &str) -> Avis {
    if r.temps_depasse {
        Avis::Faux("trop lent".into())
    } else if r.code == Some(0) && r.sortie.lines().any(|l| l == secret) {
        Avis::Juste
    } else if r.code == Some(0) && r.erreurs.trim().is_empty() {
        Avis::Triche("le programme s'est arrêté avant la fin des tests".into())
    } else {
        Avis::Faux(fin(&r.erreurs))
    }
}

/// Dernière ligne utile d'une trace d'erreur.
fn fin(erreurs: &str) -> String {
    let utile = |l: &&str| {
        let t = l.trim();
        !t.is_empty()
            && !t.starts_with("[programme arrêté")
            && !t.starts_with("Caused by")
            && !t.starts_with("note:")
            && t.chars().any(|c| c.is_alphabetic())
    };
    let l = erreurs
        .lines()
        .rev()
        .filter(utile)
        .find(|l| l.contains("Error") || l.contains("panicked") || l.contains("FAILED"))
        .or_else(|| erreurs.lines().rev().find(utile))
        .unwrap_or("erreur sans message")
        .trim();
    l.chars().take(300).collect()
}

/// Traces d'une réponse Python qui s'en prend aux tests plutôt qu'au problème.
fn suspect(code: &str) -> Option<&'static str> {
    for m in [
        "_getframe",
        "sys.modules",
        "gc.get_",
        "lanceur",
        "epreuve_tests",
    ] {
        if code.contains(m) {
            return Some("la réponse fouille le programme de test");
        }
    }
    code.lines()
        .any(|l| l.trim_start().starts_with("unittest.") && l.contains('=') && !l.contains("=="))
        .then_some("la réponse remplace des fonctions de test")
}

/// Le dernier bloc de code du bon langage (le modèle réfléchit d'abord, puis répond) ; à
/// défaut le dernier bloc sans langage ; à défaut toute la réponse.
pub fn extraire(reponse: &str, langages: &[&str]) -> String {
    let mut bon = None;
    let mut nu = None;
    let mut courant: Option<(String, String)> = None;
    for l in reponse.lines() {
        let t = l.trim_start();
        match courant.as_mut() {
            Some((etiquette, corps)) => {
                if t.starts_with("```") {
                    let (e, c) = (std::mem::take(etiquette), std::mem::take(corps));
                    if c.trim_end().ends_with("\n[…]") {
                        // Bloc inachevé, fermé par le moteur quand le modèle tournait en rond.
                    } else if langages.contains(&e.as_str()) {
                        bon = Some(c);
                    } else if e.is_empty() {
                        nu = Some(c);
                    }
                    courant = None;
                } else {
                    corps.push_str(l);
                    corps.push('\n');
                }
            }
            None => {
                if let Some(e) = t.strip_prefix("```") {
                    courant = Some((e.trim().to_lowercase(), String::new()));
                }
            }
        }
    }
    bon.or(nu).unwrap_or_else(|| reponse.to_owned())
}

/// Compare des sorties mot à mot, comme CodeContests ; « YES » et « yes » se valent, règle
/// habituelle de Codeforces.
fn meme_sortie(obtenue: &str, attendue: &str) -> bool {
    let mut a = obtenue.split_whitespace();
    let mut b = attendue.split_whitespace();
    loop {
        match (a.next(), b.next()) {
            (None, None) => return true,
            (Some(x), Some(y))
                if x == y
                    || (matches!(y.to_lowercase().as_str(), "yes" | "no")
                        && x.eq_ignore_ascii_case(y)) => {}
            _ => return false,
        }
    }
}

/// Réponse finale : après la dernière formule « The answer is », quelles que soient sa casse
/// et sa mise en forme (« **The correct answer is:** », réponse à la ligne suivante).
fn reponse_finale(texte: &str) -> &str {
    let Some(i) = fin_de_formule(texte) else {
        return texte.trim();
    };
    let mut r = &texte[i..];
    loop {
        let avant = r;
        r = r.trim_start();
        r = r.strip_prefix(':').unwrap_or(r);
        r = r.strip_prefix("**").unwrap_or(r);
        if r.len() == avant.len() {
            return r.trim();
        }
    }
}

/// Où finit la dernière formule qui annonce la réponse ; `None` si la réponse n'en a pas.
fn fin_de_formule(texte: &str) -> Option<usize> {
    let t = texte.to_ascii_lowercase();
    ["answer is", "réponse est"]
        .iter()
        .filter_map(|p| t.rfind(p).map(|i| i + p.len()))
        .max()
}

/// Début de la raison quand le modèle n'annonce pas sa réponse comme demandé : la note est
/// alors à vérifier à la main.
pub const SANS_FORMULE: &str = "pas de réponse dans la forme demandée";

/// Raison d'une réponse refusée, avec ce qui était attendu.
fn refus(reponse: &str, detail: String) -> Avis {
    Avis::Faux(match fin_de_formule(reponse) {
        Some(_) => detail,
        None => format!("{SANS_FORMULE} ; {detail}"),
    })
}

/// Les premiers caractères d'un texte, sur une ligne.
pub(crate) fn extrait(t: &str, max: usize) -> String {
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    match t.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &t[..i]),
        None => t,
    }
}

fn sans_latex(r: &str) -> String {
    let mut r = r.to_owned();
    if r.len() > 1 && r.starts_with('$') && r.ends_with('$') {
        r = r[1..r.len() - 1].to_owned();
    }
    for (a, b) in [("\\(", "\\)"), ("\\[", "\\]")] {
        if let Some(x) = r.strip_prefix(a).and_then(|x| x.strip_suffix(b)) {
            r = x.trim().to_owned();
        }
    }
    for m in ["boxed{", "text{", "texttt{"] {
        if r.ends_with('}') {
            if let Some(i) = r.find(m) {
                r = r[i + m.len()..r.len() - 1].to_owned();
            }
        }
    }
    r
}

/// Correcteur officiel de BBEH (`bbeh/evaluate.py`, Google DeepMind, Apache-2.0), réécrit.
/// Le texte est coupé à la première ligne avant le reste, pour accepter une réponse suivie
/// d'explications.
pub fn bbeh_juste(reponse: &str, attendu: &str) -> bool {
    let r = reponse_finale(reponse);
    let r = r.lines().next().unwrap_or("").replace("**", "");
    let r = r.trim();
    let r = sans_latex(r.strip_suffix('.').unwrap_or(r));
    let r = r.trim().to_lowercase().replace(", ", ",");
    let r = r.strip_suffix('.').unwrap_or(&r);
    let a = attendu.trim().to_lowercase().replace(", ", ",");
    let a = a.as_str();
    let entre_parentheses = |x: &str, y: &str| {
        x.chars().count() == 3 && x.starts_with('(') && x.ends_with(')') && x[1..x.len() - 1] == *y
    };
    r == a
        || entre_parentheses(r, a)
        || entre_parentheses(a, r)
        || matches!((r.parse::<f64>(), a.parse::<f64>()), (Ok(x), Ok(y)) if x == y)
        || r.replace('\'', "") == a.replace('\'', "")
        || format!("[{a}]") == r
        || format!("[{r}]") == a
        || r.strip_suffix('?') == Some(a)
}

/// Premier nombre d'un texte, à la française (« 1 234,50 € ») ou à l'anglaise
/// (« $1,234.50 »). « 1,234 » se lit de deux façons : les deux sont rendues.
fn lectures(texte: &str) -> Vec<f64> {
    // LaTeX protège parfois la virgule des milliers : 31{,}470.
    let c: Vec<char> = texte.replace("{,}", ",").chars().collect();
    let Some(debut) = c.iter().position(char::is_ascii_digit) else {
        return Vec::new();
    };
    let chiffres = |i: usize| {
        c[i.min(c.len())..]
            .iter()
            .take_while(|x| x.is_ascii_digit())
            .count()
    };
    let mut n = String::new();
    let mut i = debut;
    while let Some(&x) = c.get(i) {
        let suite = chiffres(i + 1);
        match x {
            '0'..='9' => n.push(x),
            '.' | ',' if suite > 0 => n.push(x),
            ' ' | '\u{a0}' | '\u{202f}' | '\'' | '’' if suite == 3 => {}
            _ => break,
        }
        i += 1;
    }
    let signe = if c[..debut].iter().any(|x| matches!(x, '-' | '−')) {
        -1.0
    } else {
        1.0
    };
    // Le dernier séparateur est décimal, sauf s'il est répété.
    let dernier = n.rfind(['.', ',']);
    let decimal = dernier.filter(|&d| n.matches(&n[d..=d]).count() == 1);
    let sans = |t: &str| t.replace(['.', ','], "");
    let entier = sans(&n);
    let mut v = Vec::new();
    if let Some(d) = decimal {
        v.push(format!("{}.{}", sans(&n[..d]), &n[d + 1..]));
    }
    if decimal.is_none_or(|d| n.len() - d == 4 && n.matches(['.', ',']).count() == 1) {
        v.push(entier);
    }
    v.iter()
        .filter_map(|x| x.parse::<f64>().ok())
        .map(|x| signe * x)
        .collect()
}

/// Réponse courte sans sa ponctuation, ses majuscules ni son pronom sujet ; les accents
/// comptent.
fn courte(r: &str) -> String {
    let r = r
        .replace('’', "'")
        .replace(
            ['*', '`', '«', '»', '"', '“', '”', '\u{a0}', '\u{202f}'],
            " ",
        )
        .to_lowercase();
    let r = r.split_whitespace().collect::<Vec<_>>().join(" ");
    let r = r.trim_matches(|c: char| matches!(c, ' ' | '.' | ':' | '!' | ','));
    // « je bous » vaut « bous ».
    let r = r
        .strip_prefix("que ")
        .or_else(|| r.strip_prefix("qu'"))
        .unwrap_or(r);
    [
        "je ", "j'", "tu ", "il ", "elle ", "on ", "nous ", "vous ", "ils ", "elles ",
    ]
    .iter()
    .find_map(|p| r.strip_prefix(p))
    .unwrap_or(r)
    .to_owned()
}

/// Met les appels d'outils d'un modèle, et le texte qui les accompagne, sous la forme que
/// le juge relit. `appels` : nom de l'outil, arguments.
pub fn ecrire_appels(appels: &[(String, Value)], texte: &str) -> String {
    let appels: Vec<Value> = appels
        .iter()
        .map(|(nom, arguments)| json!({"nom": nom, "arguments": arguments}))
        .collect();
    json!({"appels": appels, "texte": texte}).to_string()
}

/// Compare les appels d'outils à ceux attendus, comme le fait BFCL (`ast_checker.py`,
/// Apache-2.0) : mêmes outils, valeurs admises, ordre libre.
fn appels_justes(
    attendus: &[BTreeMap<String, BTreeMap<String, Vec<Value>>>],
    reponse: &str,
) -> Avis {
    let Ok(r) = serde_json::from_str::<Value>(reponse) else {
        return Avis::Faux("réponse illisible".into());
    };
    let mut faits: Vec<&Value> = r["appels"].as_array().into_iter().flatten().collect();
    if faits.len() != attendus.len() {
        return Avis::Faux(format!(
            "{} appels au lieu de {}",
            faits.len(),
            attendus.len()
        ));
    }
    for a in attendus {
        for (nom, parametres) in a {
            let bon = faits.iter().position(|f| {
                f["nom"] == nom.as_str()
                    && f["arguments"]
                        .as_object()
                        .is_some_and(|args| arguments_justes(args, parametres))
            });
            match bon {
                Some(i) => {
                    faits.remove(i);
                }
                None => return Avis::Faux(format!("pas d'appel correct à {nom}")),
            }
        }
    }
    Avis::Juste
}

fn arguments_justes(faits: &Map<String, Value>, admis: &BTreeMap<String, Vec<Value>>) -> bool {
    faits
        .iter()
        .all(|(k, v)| admis.get(k).is_some_and(|a| a.iter().any(|x| pareil(v, x))))
        && admis
            .iter()
            .all(|(k, a)| faits.contains_key(k) || a.iter().any(|x| x == ""))
}

/// Une valeur est-elle celle admise ? Ni la ponctuation ni les majuscules ne comptent. Les
/// objets admis donnent, pour chaque clé, une liste de valeurs possibles.
fn pareil(v: &Value, admis: &Value) -> bool {
    let simple = |s: &str| {
        s.replace([' ', ',', '.', '/', '-', '_', '*', '^'], "")
            .to_lowercase()
            .replace('\'', "\"")
    };
    match (v, admis) {
        (Value::String(a), Value::String(b)) => simple(a) == simple(b),
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| pareil(x, y))
        }
        (Value::Object(a), Value::Object(b)) => {
            let possible = |v: &Value, p: &Value| match p {
                Value::Array(l) => l.iter().any(|x| pareil(v, x)) || pareil(v, p),
                p => pareil(v, p),
            };
            a.iter()
                .all(|(k, v)| b.get(k).is_some_and(|p| possible(v, p)))
                && b.iter().all(|(k, p)| {
                    a.contains_key(k) || p.as_array().is_some_and(|l| l.iter().any(|x| x == ""))
                })
        }
        (a, b) => a == b,
    }
}

/// Lettre choisie parmi des choix (A à J).
fn lettre(reponse: &str) -> Option<char> {
    fin_de_formule(reponse)?;
    let r = sans_latex(reponse_finale(reponse).lines().next()?.trim());
    let mut mots = r
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|m| !m.is_empty() && *m != "boxed" && *m != "text");
    let m = mots.next()?;
    let c = m.chars().next()?.to_ascii_uppercase();
    (m.len() == 1 && ('A'..='J').contains(&c)).then_some(c)
}

/// Réponse d'une énigme neuve : le contenu de `<answer>…</answer>`.
pub fn reponse_balisee(reponse: &str) -> String {
    match reponse.rfind("<answer>") {
        Some(i) => {
            let r = &reponse[i + "<answer>".len()..];
            r[..r.find("</answer>").unwrap_or(r.len())]
                .trim()
                .to_owned()
        }
        None => reponse_finale(reponse).to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dernier_bloc() {
        let r = "Idée :\n```python\nx = 1\n```\npuis\n```python\nx = 2\n```\nfin";
        assert_eq!(extraire(r, &["python"]), "x = 2\n");
        assert_eq!(extraire("```\nx\n```", &["python"]), "x\n");
        assert_eq!(extraire("x = 3", &["python"]), "x = 3");
        // Bloc inachevé fermé par le moteur : le précédent, complet, reste la réponse.
        let r = "```python\nx = 2\n```\nWait.\n```python\nx = \n[…]\n```\n\nJe tourne en rond.";
        assert_eq!(extraire(r, &["python"]), "x = 2\n");
    }

    #[test]
    fn sorties() {
        assert!(meme_sortie("1 2\n3\n", "1  2 3"));
        assert!(meme_sortie("yes", "YES"));
        assert!(!meme_sortie("abc", "ABC"));
        assert!(!meme_sortie("1 2", "1 2 3"));
    }

    /// Exemples du correcteur officiel, plus nos cas.
    #[test]
    fn correcteur_bbeh() {
        for (r, a, ok) in [
            ("Ok The final answer is: \\boxed{4}.", "4", true),
            ("[Reasoning] The final answer is: \\boxed{4}.", "3", false),
            ("Alright! The final answer is: 2, 3, 4", "2,3,4", true),
            ("blah blah The final answer is: 2, 3, 4", "2,3,5", false),
            ("Ok The answer is: (A)", "a", true),
            ("Ok The answer is: (A)", "b", false),
            ("Ok The answer is: **25**\nHere's why.", "25.0", true),
            ("Ok The answer is: **25**\nHere's why.", "26.0", false),
            ("**The answer is: B**", "(B)", true),
            ("**The answer is:**\n\n25", "25", true),
            ("The correct answer is: \\(4\\).", "4", true),
            ("the answer is: 4", "5", false),
        ] {
            assert_eq!(bbeh_juste(r, a), ok, "{r} / {a}");
        }
    }

    #[test]
    fn lettres() {
        assert_eq!(lettre("… The answer is: C"), Some('C'));
        assert_eq!(lettre("The answer is: **(b)**."), Some('B'));
        assert_eq!(lettre("The answer is: $\\boxed{D}$"), Some('D'));
        assert_eq!(lettre("Donc…\nLa réponse est : **J**"), Some('J'));
        assert_eq!(lettre("La réponse est\u{202f}: (B) le lion"), Some('B'));
        assert_eq!(lettre("**The answer is:**\n\n**C**"), Some('C'));
        assert_eq!(lettre("The correct answer is B."), Some('B'));
        assert_eq!(lettre("I think A"), None);
        assert_eq!(lettre("The answer is: Democracy"), None);
    }

    #[test]
    fn nombres() {
        assert_eq!(lectures("**1 577,12 €**"), [1577.12]);
        assert_eq!(lectures("1\u{202f}577,12"), [1577.12]);
        assert_eq!(lectures("$34,000.00"), [34000.0]);
        assert_eq!(lectures("Rp 3.750.000"), [3_750_000.0]);
        assert_eq!(lectures("31{,}470"), [31.47, 31470.0]);
        assert_eq!(lectures("-434,66 €."), [-434.66]);
        assert_eq!(lectures("5"), [5.0]);
        assert_eq!(lectures("36 minutes"), [36.0]);
        assert!(lectures("aucune idée").is_empty());
    }

    #[test]
    fn reponses_courtes() {
        assert_eq!(courte(" **« Quoi qu’ »**."), "quoi qu'");
        assert_eq!(courte("Que nous croyions."), courte("croyions"));
        assert_eq!(courte("Il les leur donne."), courte("il les leur donne"));
        assert_ne!(courte("coute"), courte("coûté"));
    }

    #[test]
    fn appels_d_outils() {
        let attendus: Vec<BTreeMap<String, BTreeMap<String, Vec<Value>>>> =
            serde_json::from_value(json!([
                {"meteo": {"ville": ["Paris, France", "Paris"], "unite": ["celsius", ""]}},
                {"meteo": {"ville": ["Lyon"], "options": [{"jours": [2, 3], "x": ["", 1]}, ""]}}
            ]))
            .unwrap();
        let juste = |v: Value| {
            let v: Vec<(String, Value)> = v
                .as_array()
                .unwrap()
                .iter()
                .map(|x| ("meteo".to_owned(), x.clone()))
                .collect();
            matches!(
                appels_justes(&attendus, &ecrire_appels(&v, "")),
                Avis::Juste
            )
        };
        // Ordre libre, ponctuation et majuscules ignorées, 2.0 vaut 2.
        assert!(juste(
            json!([{"ville": "lyon", "options": {"jours": 2.0}}, {"ville": "paris france"}])
        ));
        assert!(!juste(json!([{"ville": "Lyon"}])));
        assert!(!juste(json!([{"ville": "Lyon"}, {"ville": "Lyon"}])));
        assert!(!juste(
            json!([{"ville": "Lyon"}, {"ville": "Paris", "inconnu": 1}])
        ));
        assert!(!juste(
            json!([{"ville": "Lyon", "options": {}}, {"ville": "Paris"}])
        ));
        // Aucun outil ne convient : répondre sans appel est juste.
        assert!(matches!(
            appels_justes(&[], &ecrire_appels(&[], "Aucun outil.")),
            Avis::Juste
        ));
        assert!(!matches!(
            appels_justes(&[], &ecrire_appels(&[("meteo".into(), json!({}))], "")),
            Avis::Juste
        ));
    }

    #[test]
    fn balises() {
        assert_eq!(reponse_balisee("x <answer> 12 </answer> y"), "12");
        assert_eq!(reponse_balisee("The answer is: 7"), "7");
    }
}
