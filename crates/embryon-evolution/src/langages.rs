//! Apprendre **seule** un nouveau langage de programmation.
//!
//! Python et Rust sont connus d'office. Pour tout autre langage, Embryon rédige une
//! **recette** (fichier `recette.toml`) après avoir cherché elle-même, sur le web :
//! - un interpréteur ou compilateur **open source** qui produit ou est du WebAssembly
//!   WASI, pour que le code s'exécute dans le bac à sable (ni réseau, ni fichiers du PC) ;
//! - des exercices **libres avec leurs tests** (MultiPL-E : HumanEval et MBPP traduits
//!   dans une vingtaine de langages).
//!
//! Rien n'est installé sans l'accord de Jérémie : l'application lui montre la recette
//! (adresses, licence, exercices) et attend son « oui ». Après l'installation, deux
//! essais prouvent que le bac à sable juge juste (un programme qui doit réussir, un qui
//! doit échouer) ; ensuite le langage rejoint les exercices de la nuit, et son expert
//! (`code-<id>`) naît dès qu'assez de solutions vérifiées sont réunies.
//!
//! Embryon prend aussi l'**initiative** : [`besoins`] compte les langages qui reviennent
//! dans les demandes de Jérémie ; au-delà d'un seuil, elle propose de l'apprendre.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::code::{fin, Issue, Langage, Verificateur};
use crate::compilation;

/// Nom du fichier de recette dans le dossier d'un langage.
pub const RECETTE: &str = "recette.toml";
/// Témoin écrit quand l'installation a passé ses deux essais.
pub const TEMOIN: &str = "installe.txt";

/// Langages dont on sait que la compilation n'exécute aucun code du programme (pas de macro
/// qui lance une commande ou écrit un fichier) : seuls ceux-là peuvent avoir un compilateur
/// sur le PC. Tous les autres, inconnus compris, s'apprennent en interprète WebAssembly.
pub const COMPILATION_SANS_EXECUTION: &[&str] = &[
    "c", "cpp", "c++", "clang", "go", "golang", "tinygo", "zig", "odin", "swift", "kotlin",
    "moonbit", "grain",
];

/// Comment exécuter les programmes du langage.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum Execution {
    /// Un interpréteur compilé en WebAssembly (ex. QuickJS `qjs-wasi.wasm`). Le
    /// programme est écrit dans `/travail/main.<extension>`.
    Interprete {
        /// Le module, relatif au dossier du langage.
        wasm: String,
        /// Arguments ; `{fichier}` = chemin du programme vu du bac à sable.
        args: Vec<String>,
        /// Dossier (relatif) monté en lecture seule à `/` (bibliothèque standard).
        #[serde(default)]
        racine: Option<String>,
    },
    /// Un compilateur qui produit un module WASI (ex. TinyGo, Zig, clang de wasi-sdk).
    /// Il tourne sur le PC mais ne lance jamais le programme : seul le module produit
    /// s'exécute, dans le bac à sable.
    Compilateur {
        /// Commande ; `{source}`, `{sortie}` et `{dossier}` sont remplacés. Le
        /// premier élément est un programme du dossier du langage (chemin relatif) :
        /// jamais un programme du PC.
        commande: Vec<String>,
        /// Variables d'environnement (mêmes remplacements).
        #[serde(default)]
        env: BTreeMap<String, String>,
    },
}

/// Un fichier à télécharger à l'installation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Telechargement {
    /// Adresse https (de préférence la page des versions officielles du projet).
    pub url: String,
    /// Nom du fichier enregistré dans le dossier du langage.
    pub fichier: String,
    /// `zip`, `tar.gz` : à extraire dans le dossier du langage (rien = garder tel quel).
    #[serde(default)]
    pub extraire: Option<String>,
    /// Empreinte SHA-256 attendue. Obligatoire pour un compilateur, qui tourne sur le
    /// PC ; pour un interpréteur WebAssembly, elle est relevée si elle manque.
    #[serde(default)]
    pub sha256: Option<String>,
}

/// Recette d'un langage.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recette {
    /// Identifiant court, en minuscules (ex. `javascript`, `go`, `lua`) ; c'est aussi
    /// l'étiquette des blocs de code et le nom du domaine `code-<id>`.
    pub id: String,
    /// Nom lisible (ex. « JavaScript »).
    pub nom: String,
    /// Autres étiquettes de blocs de code (ex. `js`).
    #[serde(default)]
    pub alias: Vec<String>,
    /// Extension des fichiers source (sans point).
    pub extension: String,
    /// Projet de l'outil (page d'accueil) et sa licence open source.
    pub projet: String,
    pub licence: String,
    pub execution: Execution,
    /// Code ajouté au début de chaque programme (ex. remplacer `require('node:assert')`
    /// pour un interpréteur sans Node).
    #[serde(default)]
    pub prelude: String,
    /// Jeux MultiPL-E à télécharger (ex. `humaneval-js`, `mbpp-js`).
    #[serde(default)]
    pub exercices: Vec<String>,
    /// Programme qui doit réussir (code de sortie 0).
    pub essai_reussi: String,
    /// Programme qui doit échouer (assertion fausse).
    pub essai_echec: String,
    pub installation: Vec<Telechargement>,
    /// Mots qui signalent ce langage dans une demande (pour l'aiguilleur).
    #[serde(default)]
    pub mots_cles: Vec<String>,
    /// Instruction qui affiche un texte, `{texte}` étant remplacé par une chaîne entre
    /// guillemets (ex. `console.log({texte});`). Sert à vérifier que les tests sont allés
    /// au bout ; sans elle, seul le code de sortie compte.
    #[serde(default)]
    pub afficher: String,
}

fn chemin_relatif_sur(p: &str) -> bool {
    !p.is_empty()
        && !p.starts_with(['/', '\\'])
        && !p.contains(':')
        && !p.split(['/', '\\']).any(|c| c == ".." || c.is_empty())
}

/// Programme du compilateur, relatif au dossier du langage (« {dossier}/ » toléré).
fn programme_local(p: &str) -> &str {
    p.strip_prefix("{dossier}")
        .map(|r| r.trim_start_matches(['/', '\\']))
        .unwrap_or(p)
}

/// Un argument désigne-t-il un endroit du PC hors des dossiers prévus (`..`, `C:\…`) ?
fn sort_du_dossier(a: &str) -> bool {
    let b = a.as_bytes();
    let lecteur = b.windows(3).enumerate().any(|(i, w)| {
        w[0].is_ascii_alphabetic()
            && w[1] == b':'
            && matches!(w[2], b'/' | b'\\')
            && (i == 0 || !b[i - 1].is_ascii_alphanumeric())
    });
    lecteur || a.contains("\\\\") || a.split(['/', '\\', '=']).any(|c| c == "..")
}

impl Recette {
    /// Lit une recette TOML.
    pub fn lire(texte: &str) -> Result<Self> {
        let r: Recette = toml::from_str(texte).context("recette illisible")?;
        r.verifier()?;
        Ok(r)
    }

    pub fn en_toml(&self) -> Result<String> {
        Ok(toml::to_string_pretty(self)?)
    }

    /// Refuse toute recette dangereuse ou incomplète.
    pub fn verifier(&self) -> Result<()> {
        let id_ok = (1..=16).contains(&self.id.len())
            && self.id.starts_with(|c: char| c.is_ascii_lowercase())
            && self
                .id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
        if !id_ok {
            bail!(
                "identifiant « {} » refusé (minuscules et chiffres, 16 au plus)",
                self.id
            );
        }
        if matches!(self.id.as_str(), "python" | "rust") {
            bail!("{} est déjà connu", self.id);
        }
        // Un compilateur tourne sur le PC, hors du bac à sable : seulement pour un langage dont
        // on sait que la compilation n'exécute pas de code du programme (sinon il pourrait
        // écrire n'importe où, dans la configuration par exemple, ou simuler des clics).
        if matches!(self.execution, Execution::Compilateur { .. }) {
            let nom = format!("{} {}", self.id, self.nom).to_lowercase();
            let sur = nom
                .split(|c: char| !(c.is_alphanumeric() || c == '+'))
                .any(|m| COMPILATION_SANS_EXECUTION.contains(&m));
            if !sur {
                bail!(
                    "{} : compilateur sur le PC refusé, car rien ne garantit que sa compilation \
                     n'exécute pas de code ; apprends-le avec un interprète WebAssembly",
                    self.nom
                );
            }
        }
        if self.extension.is_empty()
            || self.extension.len() > 8
            || !self.extension.chars().all(|c| c.is_ascii_alphanumeric())
        {
            bail!("extension « {} » refusée", self.extension);
        }
        if self.licence.trim().is_empty() || self.projet.trim().is_empty() {
            bail!("le projet et sa licence doivent être indiqués");
        }
        if self.installation.is_empty() {
            bail!("rien à installer");
        }
        for t in &self.installation {
            if !t.url.starts_with("https://") || t.url.contains(char::is_whitespace) {
                bail!("adresse refusée (https seulement) : {}", t.url);
            }
            if !chemin_relatif_sur(&t.fichier) || t.fichier.contains(['/', '\\']) {
                bail!("nom de fichier refusé : {}", t.fichier);
            }
            if let Some(x) = &t.extraire {
                if !matches!(x.as_str(), "zip" | "tar.gz" | "tgz" | "tar.xz") {
                    bail!("format d'archive inconnu : {x}");
                }
            }
            if let Some(h) = &t.sha256 {
                if h.len() != 64 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
                    bail!("empreinte SHA-256 invalide : {h}");
                }
            }
        }
        for e in &self.exercices {
            let ok = e
                .split_once('-')
                .map(|(jeu, l)| {
                    matches!(jeu, "humaneval" | "mbpp")
                        && !l.is_empty()
                        && l.chars()
                            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
                })
                .unwrap_or(false);
            if !ok {
                bail!("jeu d'exercices inconnu : {e} (attendu : humaneval-<l> ou mbpp-<l>)");
            }
        }
        match &self.execution {
            Execution::Interprete { wasm, args, racine } => {
                if !chemin_relatif_sur(wasm) || !wasm.ends_with(".wasm") {
                    bail!("module WebAssembly refusé : {wasm}");
                }
                if let Some(r) = racine {
                    if !chemin_relatif_sur(r) {
                        bail!("dossier racine refusé : {r}");
                    }
                }
                if !args.iter().any(|a| a.contains("{fichier}")) {
                    bail!("les arguments doivent contenir {{fichier}}");
                }
            }
            Execution::Compilateur { commande, env } => {
                if commande.is_empty() {
                    bail!("commande de compilation vide");
                }
                let exe = programme_local(&commande[0]);
                if !chemin_relatif_sur(exe) || exe.contains(['{', '}']) {
                    bail!(
                        "compilateur refusé : {} (il doit être dans le dossier installé, avec un \
                         chemin relatif)",
                        commande[0]
                    );
                }
                if let Some(a) = commande[1..]
                    .iter()
                    .chain(env.values())
                    .find(|a| sort_du_dossier(a))
                {
                    bail!("argument refusé, il sort du dossier du langage : {a}");
                }
                if let Some(t) = self.installation.iter().find(|t| t.sha256.is_none()) {
                    bail!(
                        "empreinte SHA-256 obligatoire pour un compilateur : {} (cherche celle \
                         que le projet publie avec le fichier)",
                        t.fichier
                    );
                }
                if !commande.iter().any(|a| a.contains("{sortie}"))
                    || !commande.iter().any(|a| a.contains("{source}"))
                {
                    bail!("la commande doit contenir {{source}} et {{sortie}}");
                }
            }
        }
        if self.essai_reussi.trim().is_empty() || self.essai_echec.trim().is_empty() {
            bail!("il faut un programme d'essai qui réussit et un qui échoue");
        }
        Ok(())
    }

    /// Le langage, enregistré.
    pub fn langage(&self) -> Langage {
        Langage::appris(&self.id, &self.nom, &self.alias)
    }
}

/// Dossier d'un langage.
pub fn dossier_langage(langages: &Path, id: &str) -> PathBuf {
    langages.join(id)
}

/// Fichiers d'exercices téléchargés pour un langage appris (`appris-<id>-*.jsonl`).
pub fn fichiers_exercices(exercices: &Path, id: &str) -> Vec<PathBuf> {
    let prefixe = format!("appris-{id}-");
    let mut v: Vec<PathBuf> = std::fs::read_dir(exercices)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .map(|f| f.to_string_lossy())
                .is_some_and(|f| f.starts_with(&prefixe) && f.ends_with(".jsonl"))
        })
        .collect();
    v.sort();
    v
}

/// Nom du fichier d'un jeu d'exercices (écrit par le script d'installation).
pub fn fichier_jeu(exercices: &Path, id: &str, jeu: &str) -> PathBuf {
    exercices.join(format!("appris-{id}-{jeu}.jsonl"))
}

/// Recettes des langages **installés** (témoin présent) : les enregistre et les rend.
pub fn installes(langages: &Path) -> Vec<Recette> {
    let mut v = Vec::new();
    for e in std::fs::read_dir(langages).into_iter().flatten().flatten() {
        let d = e.path();
        if !d.join(TEMOIN).is_file() {
            continue;
        }
        match std::fs::read_to_string(d.join(RECETTE))
            .map_err(anyhow::Error::from)
            .and_then(|t| Recette::lire(&t))
        {
            Ok(r) => {
                r.langage();
                v.push(r);
            }
            Err(e) => tracing::warn!("recette de {} ignorée : {e:#}", d.display()),
        }
    }
    v.sort_by(|a, b| a.id.cmp(&b.id));
    v
}

static COMPTEUR: AtomicU64 = AtomicU64::new(0);

/// Résultat brut d'une exécution (pour l'outil « exécuter du code »).
#[derive(Debug, Clone)]
pub struct Sortie {
    pub sortie: String,
    pub erreurs: String,
    pub reussi: bool,
    pub temps_depasse: bool,
}

/// Un langage appris, prêt à exécuter des programmes dans le bac à sable.
pub struct LangageInstalle {
    pub recette: Recette,
    langage: Langage,
    dossier: PathBuf,
    travail: PathBuf,
    /// Interpréteur chargé une fois (mode `interprete`).
    bac: Option<embryon_sandbox::Bac>,
}

fn remplacer(s: &str, paires: &[(&str, &str)]) -> String {
    let mut s = s.to_owned();
    for (k, v) in paires {
        s = s.replace(k, v);
    }
    s
}

impl LangageInstalle {
    /// Charge un langage depuis son dossier (sans vérifier le témoin).
    pub fn charger(dossier: &Path, travail: &Path, cache: Option<&Path>) -> Result<Self> {
        let texte = std::fs::read_to_string(dossier.join(RECETTE))
            .with_context(|| format!("recette absente dans {}", dossier.display()))?;
        let recette = Recette::lire(&texte)?;
        std::fs::create_dir_all(travail)?;
        let bac = match &recette.execution {
            Execution::Interprete { wasm, racine, .. } => {
                let w = dossier.join(wasm);
                if !w.is_file() {
                    bail!("{} absent : le langage n'est pas installé", w.display());
                }
                let r = racine.as_ref().map(|r| dossier.join(r));
                Some(embryon_sandbox::Bac::charger(
                    &w,
                    r.as_deref(),
                    travail,
                    cache,
                )?)
            }
            Execution::Compilateur { .. } => None,
        };
        Ok(Self {
            langage: recette.langage(),
            recette,
            dossier: dossier.to_path_buf(),
            travail: travail.to_path_buf(),
            bac,
        })
    }

    pub fn langage(&self) -> Langage {
        self.langage
    }

    /// Exécute un programme complet (prélude ajouté) et rend ses sorties.
    pub fn lancer(&self, programme: &str, limite: Duration) -> Result<Sortie> {
        let source = format!("{}{}", self.recette.prelude, programme);
        let nom = format!("main.{}", self.recette.extension);
        let limites = embryon_sandbox::Limites {
            temps: limite,
            memoire: 256 << 20,
            sortie: 16 << 10,
        };
        let r = match &self.recette.execution {
            Execution::Interprete { args, .. } => {
                let fichier = format!("/travail/{nom}");
                let args: Vec<String> = args
                    .iter()
                    .map(|a| a.replace("{fichier}", &fichier))
                    .collect();
                let mut a: Vec<&str> = vec![self.recette.id.as_str()];
                a.extend(args.iter().map(String::as_str));
                self.bac.as_ref().expect("interpréteur chargé").executer(
                    &a,
                    &[(nom.as_str(), source.as_bytes())],
                    &limites,
                )?
            }
            Execution::Compilateur { commande, env } => {
                let d = self.travail.join(format!(
                    "{}-{}-{}",
                    self.recette.id,
                    std::process::id(),
                    COMPTEUR.fetch_add(1, Ordering::SeqCst)
                ));
                std::fs::create_dir_all(&d)?;
                let r = self.compiler_et_lancer(&d, &nom, &source, commande, env, &limites);
                let _ = std::fs::remove_dir_all(&d);
                match r? {
                    Ok(r) => r,
                    Err(erreur) => {
                        return Ok(Sortie {
                            sortie: String::new(),
                            erreurs: erreur,
                            reussi: false,
                            temps_depasse: false,
                        })
                    }
                }
            }
        };
        let erreurs = r.erreurs.split("\n[programme arrêté").next().unwrap_or("");
        Ok(Sortie {
            reussi: r.code == Some(0) && !r.temps_depasse,
            temps_depasse: r.temps_depasse,
            sortie: r.sortie,
            erreurs: if r.code.is_none() && !r.temps_depasse && erreurs.trim().is_empty() {
                r.erreurs
            } else {
                erreurs.to_owned()
            },
        })
    }

    /// Programme du compilateur : un fichier qui est bien dans le dossier du langage
    /// (un lien qui en sortirait est refusé).
    fn compilateur(&self, commande: &str) -> Result<PathBuf> {
        let racine = self.dossier.canonicalize()?;
        let exe = programme_local(commande);
        [exe.to_owned(), format!("{exe}.exe")]
            .iter()
            .filter_map(|n| racine.join(n).canonicalize().ok())
            .find(|p| p.is_file() && p.starts_with(&racine))
            .with_context(|| format!("compilateur {exe} absent du dossier du langage"))
    }

    /// Compile (60 s au plus) puis exécute le module dans le bac à sable. `Ok(Err(…))`
    /// = le programme ne compile pas.
    fn compiler_et_lancer(
        &self,
        d: &Path,
        nom: &str,
        source: &str,
        commande: &[String],
        env: &BTreeMap<String, String>,
        limites: &embryon_sandbox::Limites,
    ) -> Result<std::result::Result<embryon_sandbox::Resultat, String>> {
        let src = d.join(nom);
        let wasm = d.join("main.wasm");
        std::fs::write(&src, source)?;
        let s = src.to_string_lossy().into_owned();
        let w = wasm.to_string_lossy().into_owned();
        let dl = self.dossier.to_string_lossy().into_owned();
        let paires = [
            ("{source}", s.as_str()),
            ("{sortie}", w.as_str()),
            ("{dossier}", dl.as_str()),
        ];
        let exe = self.compilateur(&commande[0])?;
        let mut c = Command::new(exe);
        c.args(commande[1..].iter().map(|a| remplacer(a, &paires)))
            .current_dir(d);
        // Rien de l'environnement du PC ; ses dossiers personnels et temporaires sont
        // ceux de la compilation. La recette peut ajouter ses propres variables.
        compilation::environnement_minimal(&mut c, d, &[]);
        for k in ["HOME", "USERPROFILE", "LOCALAPPDATA", "APPDATA"] {
            c.env(k, d);
        }
        for (k, v) in env {
            c.env(k, remplacer(v, &paires));
        }
        let (statut, texte) = compilation::lancer(c, compilation::LIMITE)?;
        match statut {
            None => return Ok(Err("compilation trop longue".into())),
            Some(s) if !s.success() || !wasm.is_file() => return Ok(Err(fin(&texte, 1500))),
            _ => {}
        }
        let bac = embryon_sandbox::Bac::charger(&wasm, None, &d.join("bac"), None)?;
        Ok(Ok(bac.executer(&["main"], &[], limites)?))
    }

    /// Les deux essais : l'un doit réussir, l'autre échouer. Sinon le bac à sable ne
    /// saurait pas juger, et le langage n'est pas gardé.
    pub fn essayer(&self) -> Result<()> {
        let l = Duration::from_secs(20);
        let ok = self.lancer(&self.recette.essai_reussi, l)?;
        if !ok.reussi {
            bail!(
                "le programme d'essai aurait dû réussir : {}",
                fin(&format!("{}\n{}", ok.sortie, ok.erreurs), 800)
            );
        }
        let ko = self.lancer(&self.recette.essai_echec, l)?;
        if ko.reussi {
            bail!("le programme d'essai aurait dû échouer : le bac à sable ne verrait pas les erreurs");
        }
        Ok(())
    }

    /// Essaie puis écrit le témoin : le langage rejoint les exercices de la nuit.
    pub fn valider(&self) -> Result<()> {
        self.essayer()?;
        std::fs::write(
            self.dossier.join(TEMOIN),
            format!("{}\n", crate::registre::horodatage()),
        )?;
        Ok(())
    }
}

impl Verificateur for LangageInstalle {
    fn langages(&self) -> Vec<Langage> {
        vec![self.langage]
    }

    fn afficher(&self, langage: Langage, texte: &str) -> Option<String> {
        (langage == self.langage && self.recette.afficher.contains("{texte}")).then(|| {
            self.recette
                .afficher
                .replace("{texte}", &format!("{texte:?}"))
        })
    }

    fn executer(&self, langage: Langage, programme: &str, limite: Duration) -> Result<Issue> {
        if langage != self.langage {
            bail!("ce vérificateur n'exécute que {}", self.recette.nom);
        }
        let s = self.lancer(programme, limite)?;
        Ok(Issue {
            reussi: s.reussi,
            sortie: s.sortie.clone(),
            erreur: if s.temps_depasse {
                "temps dépassé".into()
            } else {
                fin(&s.erreurs, 1500)
            },
        })
    }
}

// ------------------------------------------------------------ initiative

/// Langages que l'on sait reconnaître dans une demande : (id, nom, indices). Une
/// liste, pas du code par langage : elle ne sert qu'à **remarquer** un besoin.
pub const LANGAGES_REPERES: &[(&str, &str, &[&str])] = &[
    (
        "javascript",
        "JavaScript",
        &[
            "javascript",
            "```js",
            "node.js",
            "nodejs",
            "typescript",
            "```ts",
        ],
    ),
    ("go", "Go", &["golang", "```go", "en go ", "goroutine"]),
    ("cpp", "C++", &["c++", "```cpp", "```c++"]),
    ("c", "C", &["en c ", "```c\n", "langage c "]),
    ("java", "Java", &["```java", "en java", "java "]),
    ("csharp", "C#", &["c#", "```csharp", "```cs", ".net"]),
    ("lua", "Lua", &["```lua", "en lua", "lua "]),
    ("php", "PHP", &["```php", "php"]),
    ("ruby", "Ruby", &["```ruby", "en ruby", "ruby "]),
    ("swift", "Swift", &["```swift", "en swift"]),
    ("kotlin", "Kotlin", &["```kotlin", "kotlin"]),
    ("scala", "Scala", &["```scala", "en scala"]),
    ("haskell", "Haskell", &["```haskell", "haskell"]),
    ("julia", "Julia", &["```julia", "en julia"]),
    ("r", "R", &["```r\n", "en r ", "langage r"]),
    ("perl", "Perl", &["```perl", "en perl"]),
    (
        "bash",
        "Bash",
        &["```bash", "```sh", "script bash", "shell"],
    ),
    ("zig", "Zig", &["```zig", "en zig"]),
    ("dart", "Dart", &["```dart", "flutter"]),
    ("elixir", "Elixir", &["```elixir", "elixir"]),
    ("ocaml", "OCaml", &["```ocaml", "ocaml"]),
];

/// Langages repérés dans un texte (demande de Jérémie ou réponse).
pub fn reperer(texte: &str) -> Vec<&'static str> {
    let t = format!(" {} ", texte.to_lowercase());
    LANGAGES_REPERES
        .iter()
        .filter(|(_, _, indices)| indices.iter().any(|i| t.contains(i)))
        .map(|(id, _, _)| *id)
        .collect()
}

/// Nom lisible d'un langage repéré.
pub fn nom_repere(id: &str) -> &str {
    LANGAGES_REPERES
        .iter()
        .find(|(i, _, _)| *i == id)
        .map(|(_, n, _)| *n)
        .unwrap_or(id)
}

/// Compteur des besoins (langages demandés mais pas encore appris), gardé d'un jour à
/// l'autre : id → (jours où il est apparu, dernière date, déjà proposé le).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Besoins {
    pub langages: BTreeMap<String, Besoin>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Besoin {
    /// Nombre de demandes où il est apparu.
    pub demandes: u32,
    /// Jours distincts où il est apparu.
    pub jours: u32,
    pub dernier_jour: String,
    /// Date de la dernière proposition faite à Jérémie (on attend 14 jours avant de
    /// reproposer un langage refusé ou ignoré).
    #[serde(default)]
    pub propose_le: Option<String>,
}

/// Seuils de l'initiative : un langage est proposé quand il revient dans au moins
/// `demandes` demandes réparties sur au moins `jours` jours.
#[derive(Debug, Clone, Copy)]
pub struct SeuilsBesoin {
    pub demandes: u32,
    pub jours: u32,
}

impl Default for SeuilsBesoin {
    fn default() -> Self {
        Self {
            demandes: 5,
            jours: 2,
        }
    }
}

impl Besoins {
    /// Compte les langages d'une demande faite ce jour-là (ceux déjà connus exclus).
    pub fn noter(&mut self, texte: &str, jour: &str, connus: &[String]) {
        for id in reperer(texte) {
            if connus.iter().any(|c| c == id) {
                continue;
            }
            let b = self.langages.entry(id.to_owned()).or_default();
            b.demandes += 1;
            if b.dernier_jour != jour {
                b.jours += 1;
                b.dernier_jour = jour.to_owned();
            }
        }
    }

    /// Langages à proposer aujourd'hui (au plus un : une chose à la fois).
    pub fn a_proposer(&self, s: SeuilsBesoin, jour: &str, connus: &[String]) -> Option<String> {
        let recent = |d: &Option<String>| {
            d.as_deref().is_some_and(|d| {
                match (
                    chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d"),
                    chrono::NaiveDate::parse_from_str(jour, "%Y-%m-%d"),
                ) {
                    (Ok(a), Ok(b)) => (b - a).num_days() < 14,
                    _ => true,
                }
            })
        };
        self.langages
            .iter()
            .filter(|(id, b)| {
                !connus.iter().any(|c| c == *id)
                    && b.demandes >= s.demandes
                    && b.jours >= s.jours
                    && !recent(&b.propose_le)
            })
            .max_by_key(|(_, b)| (b.demandes, b.jours))
            .map(|(id, _)| id.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub const JS: &str = r#"
id = "javascript"
nom = "JavaScript"
alias = ["js"]
extension = "js"
projet = "https://github.com/quickjs-ng/quickjs"
licence = "MIT"
prelude = "function require(m) { return { deepEqual: (a, b) => { if (JSON.stringify(a) !== JSON.stringify(b)) throw new Error('assert'); } }; }\n"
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

    #[test]
    fn recette_lue_et_controlee() {
        let r = Recette::lire(JS).unwrap();
        assert_eq!(r.id, "javascript");
        assert_eq!(r.langage().domaine(), "code-javascript");
        assert!(r.langage().etiquettes().contains(&"js"));
        let relue = Recette::lire(&r.en_toml().unwrap()).unwrap();
        assert_eq!(relue, r);

        let mut m = r.clone();
        m.installation[0].url = "http://exemple.org/x".into();
        assert!(m.verifier().is_err());
        let mut m = r.clone();
        m.installation[0].fichier = "../x".into();
        assert!(m.verifier().is_err());
        let mut m = r.clone();
        m.execution = Execution::Interprete {
            wasm: "../../x.wasm".into(),
            args: vec!["{fichier}".into()],
            racine: None,
        };
        assert!(m.verifier().is_err());
        let mut m = r.clone();
        m.id = "Python".into();
        assert!(m.verifier().is_err());
        let mut m = r;
        m.exercices = vec!["n'importe".into()];
        assert!(m.verifier().is_err());
    }

    #[test]
    fn compilateur_limite_au_dossier_installe() {
        let mut r = Recette::lire(JS).unwrap();
        r.installation[0].sha256 = Some("a".repeat(64));
        let avec = |c: &[&str]| {
            let mut m = r.clone();
            m.id = "go".into();
            m.nom = "Go".into();
            m.execution = Execution::Compilateur {
                commande: c.iter().map(|x| x.to_string()).collect(),
                env: BTreeMap::new(),
            };
            m
        };
        let ok = avec(&["bin/tinygo", "build", "-o", "{sortie}", "{source}"]);
        ok.verifier().unwrap();
        // Compilation qui exécute du code (macros), ou langage inconnu : jamais sur le PC.
        for (id, nom) in [
            ("nim", "Nim"),
            ("hs", "Haskell (GHC)"),
            ("nouveau", "Nouveau"),
        ] {
            let mut m = ok.clone();
            m.id = id.into();
            m.nom = nom.into();
            assert!(m.verifier().is_err(), "{nom}");
        }
        avec(&["{dossier}/zig", "-o{sortie}", "{source}"])
            .verifier()
            .unwrap();
        for exe in [
            "C:\\Windows\\System32\\cmd.exe",
            "/bin/sh",
            "../autre/x",
            "{dossier}/../x",
            "{source}",
        ] {
            assert!(
                avec(&[exe, "{sortie}", "{source}"]).verifier().is_err(),
                "{exe}"
            );
        }
        for a in [
            "-I../..",
            "--lib=C:/Users",
            "{dossier}/../..",
            "\\\\serveur\\x",
        ] {
            // « -I../.. » contient bien un composant « .. » après la première barre.
            assert!(
                avec(&["cc", a, "{sortie}", "{source}"]).verifier().is_err(),
                "{a}"
            );
        }
        // Sans empreinte : refusé pour un compilateur.
        let mut m = ok;
        m.installation[0].sha256 = None;
        assert!(m
            .verifier()
            .unwrap_err()
            .to_string()
            .contains("obligatoire"));
    }

    #[test]
    fn initiative() {
        let mut b = Besoins::default();
        let connus = vec!["rust".to_string()];
        for _ in 0..3 {
            b.noter(
                "Peux-tu m'écrire ça en Go ? ```go\nfunc main() {}\n```",
                "2026-12-15",
                &connus,
            );
        }
        b.noter("Ce code Rust ne compile pas", "2026-12-15", &connus);
        let s = SeuilsBesoin::default();
        assert_eq!(b.a_proposer(s, "2026-12-15", &connus), None);
        b.noter("une goroutine qui bloque", "2026-12-16", &connus);
        b.noter("et en golang ?", "2026-12-16", &connus);
        assert_eq!(b.langages["go"].jours, 2);
        assert_eq!(
            b.a_proposer(s, "2026-12-16", &connus).as_deref(),
            Some("go")
        );
        b.langages.get_mut("go").unwrap().propose_le = Some("2026-12-16".into());
        assert_eq!(b.a_proposer(s, "2026-12-20", &connus), None);
        assert_eq!(
            b.a_proposer(s, "2027-01-05", &connus).as_deref(),
            Some("go")
        );
        assert!(!b.langages.contains_key("rust"));
    }
}
