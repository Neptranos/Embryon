//! Exercices de programmation **vérifiés par exécution** (priorité de Jérémie : exceller
//! en code).
//!
//! Un exercice = un énoncé + des tests. Une solution n'est jugée juste que si le
//! programme « solution + tests » s'exécute sans erreur dans le bac à sable (CPython
//! en WebAssembly, sans réseau ni accès au disque). C'est la vérification la plus sûre
//! qui soit : aucun avis de modèle, seulement le résultat des tests.
//!
//! Jeux de données ouverts utilisés (téléchargés par `scripts/windows/evolution.ps1`,
//! l'application elle-même ne va jamais sur Internet) :
//! - **MBPP** (Google Research, CC BY 4.0) : 974 problèmes, découpage officiel
//!   (11-510 = test → banc ; 601-974 = entraînement ; 511-600 = validation) ;
//! - **HumanEval** (OpenAI, MIT) : 164 problèmes, **banc seulement**, jamais appris.
//!
//! Les solutions de référence ne servent jamais d'exemple d'entraînement : Embryon
//! apprend de ses **propres** solutions qui passent les tests (« expert iteration » /
//! rejection sampling, méthode de STaR, ReST, RFT). Ainsi il apprend dans son propre
//! style, ce qui limite l'oubli.

use std::io::Read;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::exemple::{Exemple, Message, Verification};

/// Domaine (et identifiant d'expert) du savoir-faire « programmer en Python ».
pub const DOMAINE_PYTHON: &str = "code-python";
/// Domaine du savoir-faire « programmer en Rust ».
pub const DOMAINE_RUST: &str = "code-rust";

/// Langage d'un exercice : Python et Rust sont connus d'office ; les autres sont
/// **appris** par Embryon (voir [`crate::langages`]) et enregistrés à l'exécution.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Langage {
    #[default]
    Python,
    Rust,
    /// Langage appris (identifiant de sa recette, ex. `javascript`, `go`).
    Appris(&'static str),
}

/// Ce qu'on sait d'un langage appris (chaînes gardées pour toute la vie du programme :
/// il y en a peu, une par langage).
#[derive(Debug, Clone, Copy)]
struct Info {
    id: &'static str,
    nom: &'static str,
    domaine: &'static str,
    systeme: &'static str,
    alias: &'static [&'static str],
}

static APPRIS: std::sync::Mutex<Vec<Info>> = std::sync::Mutex::new(Vec::new());

fn info(id: &str) -> Option<Info> {
    APPRIS
        .lock()
        .expect("langages appris")
        .iter()
        .find(|i| i.id == id)
        .copied()
}

fn garder(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

impl Langage {
    /// Enregistre (ou retrouve) un langage appris.
    pub fn appris(id: &str, nom: &str, alias: &[String]) -> Langage {
        let id = id.trim().to_lowercase();
        match id.as_str() {
            "python" => return Langage::Python,
            "rust" => return Langage::Rust,
            _ => {}
        }
        let mut v = APPRIS.lock().expect("langages appris");
        if let Some(i) = v.iter().find(|i| i.id == id) {
            return Langage::Appris(i.id);
        }
        let nom = if nom.trim().is_empty() {
            id.clone()
        } else {
            nom.trim().to_owned()
        };
        let i = Info {
            id: garder(id.clone()),
            domaine: garder(format!("code-{id}")),
            systeme: garder(format!(
                "Tu es Embryon, un excellent programmeur. Réponds par un seul bloc de code {nom} \
                 complet (```{id} … ```) contenant la fonction demandée (et ses imports), sans \
                 programme principal et sans explication autour. N'utilise que la bibliothèque \
                 standard."
            )),
            nom: garder(nom),
            alias: Box::leak(
                alias
                    .iter()
                    .map(|a| garder(a.trim().to_lowercase()))
                    .collect::<Vec<_>>()
                    .into_boxed_slice(),
            ),
        };
        v.push(i);
        Langage::Appris(i.id)
    }

    /// Langage d'après son identifiant (`python`, `rust` ou un langage appris).
    pub fn depuis_id(id: &str) -> Option<Langage> {
        match id {
            "python" => Some(Langage::Python),
            "rust" => Some(Langage::Rust),
            _ => info(id).map(|i| Langage::Appris(i.id)),
        }
    }

    /// Tous les langages connus en ce moment (d'office + appris).
    pub fn tous() -> Vec<Langage> {
        let mut v = vec![Langage::Python, Langage::Rust];
        v.extend(
            APPRIS
                .lock()
                .expect("langages appris")
                .iter()
                .map(|i| Langage::Appris(i.id)),
        );
        v
    }

    /// Identifiant (aussi étiquette des blocs de code Markdown).
    pub fn id(self) -> &'static str {
        match self {
            Langage::Python => "python",
            Langage::Rust => "rust",
            Langage::Appris(id) => id,
        }
    }

    /// Nom lisible.
    pub fn nom(self) -> &'static str {
        match self {
            Langage::Python => "Python",
            Langage::Rust => "Rust",
            Langage::Appris(id) => info(id).map(|i| i.nom).unwrap_or(id),
        }
    }

    /// Domaine (et expert) correspondant.
    pub fn domaine(self) -> &'static str {
        match self {
            Langage::Python => DOMAINE_PYTHON,
            Langage::Rust => DOMAINE_RUST,
            Langage::Appris(id) => info(id).map(|i| i.domaine).unwrap_or("code-inconnu"),
        }
    }

    /// Langage d'un domaine de code.
    pub fn du_domaine(d: &str) -> Option<Self> {
        Self::tous().into_iter().find(|l| l.domaine() == d)
    }

    /// Étiquette des blocs de code Markdown.
    pub fn bloc(self) -> &'static str {
        self.id()
    }

    /// Étiquettes de blocs de code acceptées pour ce langage.
    pub fn etiquettes(self) -> Vec<&'static str> {
        match self {
            Langage::Python => vec!["python", "py", "python3"],
            Langage::Rust => vec!["rust", "rs"],
            Langage::Appris(id) => {
                let mut v = vec![id];
                if let Some(i) = info(id) {
                    v.extend(i.alias.iter().copied());
                }
                v
            }
        }
    }

    /// Invite système des exercices de ce langage.
    pub fn systeme(self) -> &'static str {
        match self {
            Langage::Python => SYSTEME_CODE,
            Langage::Rust => SYSTEME_RUST,
            Langage::Appris(id) => info(id).map(|i| i.systeme).unwrap_or(SYSTEME_CODE),
        }
    }
}

impl Serialize for Langage {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(self.id())
    }
}

impl<'de> Deserialize<'de> for Langage {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let id = String::deserialize(d)?;
        Ok(Langage::depuis_id(&id).unwrap_or_else(|| Langage::appris(&id, "", &[])))
    }
}

/// Invite système des exercices (aussi utilisée à l'entraînement, pour que l'expert
/// garde ce format de réponse seulement quand on le lui demande).
pub const SYSTEME_CODE: &str = "Tu es Embryon, un excellent programmeur. Réponds par un seul bloc \
de code Python complet (```python … ```), sans explication autour. N'utilise que la bibliothèque \
standard et n'appelle pas input().";

/// Invite système des exercices Rust.
pub const SYSTEME_RUST: &str = "Tu es Embryon, un excellent programmeur. Réponds par un seul bloc \
de code Rust complet (```rust … ```) contenant la fonction demandée (et ses `use`), sans `main` et \
sans explication autour. N'utilise que la bibliothèque standard.";

/// D'où vient un exercice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Mbpp,
    HumanEval,
    /// MultiPL-E (Northeastern University, licences de MBPP et HumanEval) : les mêmes
    /// problèmes traduits dans d'autres langages, avec leurs tests.
    MultiplE,
    /// CRUXEval (Meta, MIT) : 800 fonctions courtes, « que renvoie f(x) ? ».
    CruxEval,
    /// Fabriqué par Embryon (bug glissé dans un long fichier qui passait ses tests).
    Genere,
    /// Exercice ajouté à la main (ou par Jérémie) dans `exercices/perso.jsonl`.
    Perso,
    /// TACO-verified (MIT) : programmation compétitive, tests d'entrée / sortie.
    Taco,
    /// rStar-Coder (Microsoft, CC BY 4.0) : problèmes synthétiques aux tests vérifiés.
    RStarCoder,
}

impl Source {
    /// Problème à tests d'entrée / sortie ([`crate::concours`]).
    pub fn concours(self) -> bool {
        matches!(self, Source::Taco | Source::RStarCoder)
    }
}

/// Ce que demande un exercice.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Genre {
    /// Écrire une fonction qui passe les tests.
    #[default]
    Ecrire,
    /// Lire du code et prédire ce qu'il renvoie (`entete` = code, `enonce` = appel).
    PredireSortie,
    /// Retrouver et corriger le bug glissé dans un long fichier (`entete` = fichier,
    /// `enonce` = nom de la fonction abîmée, jamais montré au modèle).
    TrouverBug,
}

/// Partie du jeu à laquelle appartient un exercice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Partie {
    /// Sert à apprendre.
    Entrainement,
    /// Sert à mesurer ; jamais appris.
    Banc,
    /// Ni l'un ni l'autre (exemples de l'article MBPP, validation).
    Reserve,
    /// Examen final, tenu par le fil « tests exigeants » (HumanEval, MBPP 11-510…) :
    /// jamais appris, et jamais utilisé non plus pour décider la nuit (sinon Embryon
    /// finirait choisie pour le réussir).
    Examen,
}

/// Un exercice de programmation avec ses tests.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Exercice {
    /// « mbpp-612 », « humaneval-3 », « rust-humaneval-3 »…
    pub id: String,
    pub source: Source,
    #[serde(default)]
    pub langage: Langage,
    #[serde(default)]
    pub genre: Genre,
    /// Solution de référence (MBPP, HumanEval) : sert à fabriquer les exercices de
    /// lecture, **jamais** d'exemple d'entraînement.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub solution: String,
    pub partie: Partie,
    /// Énoncé montré au modèle.
    pub enonce: String,
    /// Code à compléter (HumanEval : signature + docstring), sinon vide.
    #[serde(default)]
    pub entete: String,
    /// Code exécuté avant la solution (MBPP `test_setup_code`).
    #[serde(default)]
    pub preparation: String,
    /// Tests (Python), exécutés après la solution.
    pub tests: String,
    /// Test montré dans l'énoncé (MBPP : le premier assert, qui donne le nom de la fonction).
    #[serde(default)]
    pub exemple_test: String,
}

impl Exercice {
    /// Message envoyé au modèle.
    pub fn consigne(&self) -> String {
        match self.genre {
            Genre::PredireSortie => {
                return format!(
                "Lis ce code Python sans l'exécuter :\n\n```python\n{}\n```\n\nQue renvoie `{}` ? \
                     Réponds uniquement par la valeur Python exacte, dans un bloc ```python.",
                self.entete.trim_end(),
                self.enonce
            )
            }
            Genre::TrouverBug => {
                let mut c = format!(
                    "Voici un programme Python de {} lignes. Une seule petite erreur s'y est glissée : \
                     une des fonctions ne fait plus ce que son nom et sa logique laissent attendre. \
                     Trouve-la et renvoie UNIQUEMENT cette fonction, corrigée et entière, dans un bloc ```python.\n\n```python\n{}\n```",
                    self.entete.lines().count(),
                    self.entete.trim_end()
                );
                if !self.exemple_test.is_empty() {
                    c.push_str(&format!(
                        "\n\nUn test échoue :\n```\n{}\n```",
                        self.exemple_test.trim()
                    ));
                }
                return c;
            }
            Genre::Ecrire => {}
        }
        if self.source.concours() {
            return crate::concours::consigne(self);
        }
        if let Langage::Appris(id) = self.langage {
            return format!(
                "Complète cette fonction {} (renvoie la fonction entière, avec ses imports) :\n\n```{id}\n{}```",
                self.langage.nom(),
                self.entete
            );
        }
        if self.langage == Langage::Rust {
            return format!(
                "Complète cette fonction Rust (renvoie la fonction entière, avec ses `use`) :\n\n```rust\n{}```",
                self.entete
            );
        }
        match self.source {
            Source::HumanEval => format!(
                "Complète cette fonction Python (renvoie la fonction entière, avec ses imports) :\n\n```python\n{}```",
                self.entete
            ),
            _ => {
                let mut s = format!("Tâche : {}\n", self.enonce.trim());
                if !self.exemple_test.is_empty() {
                    s.push_str(&format!(
                        "\nTon code doit passer ce test :\n```python\n{}\n```",
                        self.exemple_test.trim()
                    ));
                }
                s
            }
        }
    }

    /// Programme complet à exécuter pour juger une réponse du modèle.
    pub fn programme(&self, reponse: &str) -> String {
        match self.genre {
            Genre::PredireSortie => {
                let mut v = extraire_code(reponse).trim().to_owned();
                // « f(x) == 3 » : on garde la valeur.
                if let Some((_, droite)) = v.rsplit_once("==") {
                    v = droite.trim().to_owned();
                }
                // Une **valeur** seulement (audit E14 : recopier l'appel suffisait) : la
                // prédiction est lue par `ast.literal_eval`, qui refuse tout calcul.
                return format!(
                    "{}\n\nimport ast as __ast\n__prediction = __ast.literal_eval({:?})\n\
                     assert {} == __prediction, 'mauvaise prédiction'\n",
                    self.entete, v, self.enonce
                );
            }
            Genre::TrouverBug => {
                let code = extraire_code(reponse);
                let fichier = crate::comprehension::remplacer_fonction(&self.entete, &code)
                    .unwrap_or_else(|| self.entete.clone());
                return format!("{fichier}\n\n{}\n", self.tests);
            }
            Genre::Ecrire => {}
        }
        if self.source.concours() {
            return crate::concours::programme(self, &extraire_code(reponse));
        }
        if self.langage == Langage::Rust {
            return self.programme_rust(reponse);
        }
        if let Langage::Appris(_) = self.langage {
            return self.programme_multiple(reponse);
        }
        let mut code = extraire_code(reponse);
        if self.source == Source::HumanEval {
            // Le modèle a pu ne renvoyer que le corps, ou oublier les imports de l'entête.
            let nom = point_entree(&self.entete);
            if !nom.is_empty() && !code.contains(&format!("def {nom}")) {
                code = format!("{}{}", self.entete, code);
            } else {
                code = format!("{}\n{}", imports(&self.entete), code);
            }
        }
        let mut p = String::new();
        if !self.preparation.trim().is_empty() {
            p.push_str(&self.preparation);
            p.push('\n');
        }
        p.push_str(&code);
        p.push_str("\n\n");
        let mut tests = self.tests.clone();
        if self.source == Source::HumanEval {
            tests.push_str(&format!("\n\ncheck({})\n", point_entree(&self.entete)));
        }
        p.push_str(&tests_stricts(&tests));
        p.push('\n');
        p
    }

    /// MultiPL-E Rust : l'entête ouvre la fonction, les tests commencent par la `}`
    /// qui la ferme, puis `fn main() { … assert_eq!(…) }`.
    fn programme_rust(&self, reponse: &str) -> String {
        let code = extraire_code(reponse);
        let nom = self
            .entete
            .lines()
            .filter_map(|l| l.trim_start().strip_prefix("fn "))
            .next_back()
            .and_then(|l| l.split(['(', '<']).next())
            .unwrap_or("")
            .trim()
            .to_owned();
        let complet = !nom.is_empty() && code.contains(&format!("fn {nom}"));
        let mut p = String::new();
        if complet {
            // Les `use` de l'entête absents de la réponse.
            for l in self
                .entete
                .lines()
                .filter(|l| l.trim_start().starts_with("use "))
            {
                if !code.contains(l.trim()) {
                    p.push_str(l.trim());
                    p.push('\n');
                }
            }
            p.push_str(&code);
            p.push('\n');
            // Les tests sans la `}` qui fermait l'entête.
            let t = self.tests.trim_start();
            p.push_str(t.strip_prefix('}').unwrap_or(t));
        } else {
            p.push_str(&self.entete);
            p.push_str(&code);
            p.push('\n');
            p.push_str(&self.tests);
        }
        p.push('\n');
        // Les tests appellent souvent la fonction sous un autre nom : avertissements tus.
        format!("#![allow(unused, dead_code)]\n{p}")
    }

    /// MultiPL-E, autre langage : l'entête ouvre la fonction, les tests la ferment
    /// (`}` ou `end`) puis l'appellent. Si la réponse redonne la fonction entière, on
    /// garde de l'entête ce qui manque (imports) et on retire la fermeture des tests.
    fn programme_multiple(&self, reponse: &str) -> String {
        let code = extraire_code(reponse);
        let lignes: Vec<&str> = self.entete.lines().collect();
        let i_sig = lignes.iter().rposition(|l| !l.trim().is_empty());
        let sig = i_sig
            .map(|i| lignes[i].trim().trim_end_matches('{').trim())
            .unwrap_or("");
        let complet = !sig.is_empty() && code.contains(sig);
        let mut p = String::new();
        if complet {
            for l in &lignes[..i_sig.unwrap_or(0)] {
                let t = l.trim();
                if !t.is_empty() && !code.lines().any(|c| c.trim() == t) {
                    p.push_str(l);
                    p.push('\n');
                }
            }
            p.push_str(&code);
            p.push('\n');
            let mut t = self.tests.trim_start();
            let premiere = t.lines().next().unwrap_or("").trim();
            if matches!(premiere, "}" | "end" | "};" | "end;") {
                t = &t[t.find(premiere).unwrap_or(0) + premiere.len()..];
            }
            p.push_str(t);
        } else {
            p.push_str(&self.entete);
            p.push_str(&code);
            p.push('\n');
            p.push_str(&self.tests);
        }
        p.push('\n');
        p
    }

    /// Invite système de l'exercice.
    pub fn systeme(&self) -> &'static str {
        self.langage.systeme()
    }

    /// Exemple « apprendre à se corriger » : le dialogue (consigne, code faux, erreur…)
    /// suivi du code corrigé, qui a passé les tests.
    pub fn exemple_correction(&self, dialogue: &[Message], corrige: &str, date: &str) -> Exemple {
        let mut messages = vec![Message::system(self.systeme())];
        messages.extend(dialogue.iter().cloned());
        messages.push(Message::assistant(format!(
            "```{}\n{}\n```",
            self.langage.bloc(),
            extract_trim(corrige)
        )));
        Exemple {
            domaine: self.langage.domaine().into(),
            messages,
            verification: Verification::Tests,
            origine: format!("{}#correction", self.id),
            date: date.into(),
        }
    }

    /// Exemple d'entraînement tiré d'une réponse qui a passé les tests.
    pub fn exemple(&self, reponse: &str, date: &str) -> Exemple {
        let code = extraire_code(reponse);
        Exemple {
            domaine: self.langage.domaine().into(),
            messages: vec![
                Message::system(self.systeme()),
                Message::user(self.consigne()),
                Message::assistant(format!(
                    "```{}\n{}\n```",
                    self.langage.bloc(),
                    code.trim_end()
                )),
            ],
            verification: Verification::Tests,
            origine: self.id.clone(),
            date: date.into(),
        }
    }
}

fn extract_trim(reponse: &str) -> String {
    extraire_code(reponse).trim_end().to_owned()
}

/// Nom de la fonction à tester dans un entête HumanEval (le dernier `def` de premier niveau).
fn point_entree(entete: &str) -> String {
    entete
        .lines()
        .filter_map(|l| l.strip_prefix("def "))
        .next_back()
        .and_then(|l| l.split('(').next())
        .map(|s| s.trim().to_owned())
        .unwrap_or_default()
}

/// Lignes d'import d'un entête.
fn imports(entete: &str) -> String {
    entete
        .lines()
        .filter(|l| l.starts_with("import ") || l.starts_with("from "))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Extrait le code d'une réponse : le premier bloc ```python (ou ```), sinon la réponse
/// entière. Retire le bloc `if __name__ == "__main__":` (démonstrations, appels à input()).
pub fn extraire_code(reponse: &str) -> String {
    let mut code = None;
    let mut reste = reponse;
    while let Some(debut) = reste.find("```") {
        let apres = &reste[debut + 3..];
        let fin_ligne = apres.find('\n').unwrap_or(apres.len());
        let langage = apres[..fin_ligne].trim().to_lowercase();
        let corps = &apres[(fin_ligne + 1).min(apres.len())..];
        let fin = corps.find("```").unwrap_or(corps.len());
        if langage.is_empty()
            || Langage::tous()
                .into_iter()
                .any(|l| l.etiquettes().contains(&langage.as_str()))
        {
            code = Some(corps[..fin].to_owned());
            break;
        }
        reste = &corps[(fin + 3).min(corps.len())..];
    }
    let code = code.unwrap_or_else(|| reponse.to_owned());
    sans_main(&code)
}

fn sans_main(code: &str) -> String {
    let mut out = Vec::new();
    let mut dans_main = false;
    for l in code.lines() {
        let t = l.trim_end();
        if t.starts_with("if __name__") {
            dans_main = true;
            continue;
        }
        if dans_main {
            if t.is_empty() || l.starts_with(' ') || l.starts_with('\t') {
                continue;
            }
            dans_main = false;
        }
        out.push(l);
    }
    let mut s = out.join("\n");
    while s.ends_with('\n') {
        s.pop();
    }
    s
}

/// Résultat de l'exécution d'un programme de test.
#[derive(Debug, Clone, Default)]
pub struct Issue {
    pub reussi: bool,
    /// Fin de la sortie d'erreur (pour corriger une solution).
    pub erreur: String,
    /// Sortie standard (début), où [`juger`] cherche la marque de fin des tests.
    pub sortie: String,
}

/// Ce qui exécute un programme de test.
pub trait Verificateur {
    fn executer(&self, langage: Langage, programme: &str, limite: Duration) -> Result<Issue>;

    /// Langages que ce vérificateur sait exécuter.
    fn langages(&self) -> Vec<Langage>;

    /// Instruction qui affiche `texte` dans `langage` (pour la marque de fin des tests).
    /// Python et Rust sont connus de [`juger`] ; un langage appris la donne par sa recette.
    fn afficher(&self, _langage: Langage, _texte: &str) -> Option<String> {
        None
    }
}

/// Le bac à sable d'Embryon (CPython WASI dans wasmtime).
impl Verificateur for embryon_sandbox::Python {
    fn langages(&self) -> Vec<Langage> {
        vec![Langage::Python]
    }

    fn executer(&self, langage: Langage, programme: &str, limite: Duration) -> Result<Issue> {
        if langage != Langage::Python {
            anyhow::bail!("ce bac à sable n'exécute que Python");
        }
        let l = embryon_sandbox::Limites {
            temps: limite,
            memoire: 256 << 20,
            sortie: 16 << 10,
        };
        let r = embryon_sandbox::Python::executer(self, programme, &l)?;
        let erreur = if r.temps_depasse {
            "temps dépassé".to_owned()
        } else {
            fin(&r.erreurs, 1500)
        };
        Ok(Issue {
            reussi: r.code == Some(0) && !r.temps_depasse,
            erreur,
            sortie: r.sortie,
        })
    }
}

/// Garde la fin d'un texte (la ligne d'erreur utile est à la fin d'une trace Python).
pub(crate) fn fin(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_owned();
    }
    let mut i = s.len() - max;
    while !s.is_char_boundary(i) {
        i += 1;
    }
    format!("…{}", &s[i..])
}

/// Juge une réponse.
///
/// Un code de sortie nul ne suffit pas : un programme qui s'arrête avant les tests
/// (`sys.exit(0)`, `os._exit(0)`, `std::process::exit(0)`…) en a un aussi (audit E13 :
/// 58 tricheries sur 58 acceptées). Une **marque** tirée au hasard est donc affichée
/// après le dernier test, et la réponse n'est juste que si elle apparaît.
pub fn juger(v: &dyn Verificateur, ex: &Exercice, reponse: &str) -> Result<Issue> {
    let marque = marque_fin();
    let programme = ex.programme(reponse);
    let (programme, verifiee) = match avec_marque(v, ex.langage, &programme, &marque) {
        Some(p) => (p, true),
        None => (programme, false),
    };
    let mut issue = v.executer(ex.langage, &programme, Duration::from_secs(10))?;
    if verifiee && issue.reussi && !issue.sortie.contains(&marque) {
        issue.reussi = false;
        issue.erreur = "le programme s'est arrêté avant la fin des tests".into();
    }
    Ok(issue)
}

/// Tests Python exécutés avec des comparaisons **strictes** : `assert a == b` et
/// `assert a` deviennent des appels qui refusent un objet fabriqué pour être « égal à
/// tout » (`__eq__` qui renvoie toujours vrai, `__bool__` toujours vrai) quand la valeur
/// attendue est une valeur Python ordinaire (signalé par le fil des tests exigeants, 25/12).
pub fn tests_stricts(tests: &str) -> String {
    format!(
        "{STRICT}\n__executer_tests({})\n",
        serde_json::to_string(tests).unwrap_or_else(|_| "\"\"".into())
    )
}

/// Comparaisons strictes et réécriture des `assert` (module `ast` de Python).
pub(crate) const STRICT: &str = r#"import ast as _embryon_ast

__SIMPLES = (int, float, complex, bool, str, bytes, type(None))

def __ordinaire(b):
    if type(b) in __SIMPLES:
        return True
    if type(b) in (list, tuple, set, frozenset):
        return all(__ordinaire(x) for x in b)
    if type(b) is dict:
        return all(__ordinaire(k) and __ordinaire(v) for k, v in b.items())
    return False

def __sur(a):
    # Valeur sans comportement fabriqué : types de base, ou conteneurs de la bibliothèque standard.
    t = type(a)
    if t in __SIMPLES:
        return True
    if isinstance(a, (list, tuple, set, frozenset, dict)) and t.__module__ in ("builtins", "collections"):
        if isinstance(a, dict):
            return all(__sur(k) and __sur(v) for k, v in a.items())
        return all(__sur(x) for x in a)
    return False

def __egal_strict(a, b):
    if __ordinaire(b) and not __sur(a):
        raise AssertionError("valeur renvoyée de type %s, attendu %s" % (type(a).__name__, type(b).__name__))
    if __ordinaire(a) and not __sur(b):
        raise AssertionError("valeur renvoyée de type %s, attendu %s" % (type(b).__name__, type(a).__name__))
    return a == b

def __vrai_strict(a):
    if not __sur(a):
        raise AssertionError("valeur renvoyée de type %s" % type(a).__name__)
    return bool(a)

class __Strict(_embryon_ast.NodeTransformer):
    def visit_Assert(self, n):
        self.generic_visit(n)
        t = n.test
        if isinstance(t, _embryon_ast.Compare) and len(t.ops) == 1 and isinstance(t.ops[0], _embryon_ast.Eq):
            n.test = _embryon_ast.Call(_embryon_ast.Name("__egal_strict", _embryon_ast.Load()), [t.left, t.comparators[0]], [])
        elif not isinstance(t, _embryon_ast.Compare):
            neg = isinstance(t, _embryon_ast.UnaryOp) and isinstance(t.op, _embryon_ast.Not)
            v = _embryon_ast.Call(_embryon_ast.Name("__vrai_strict", _embryon_ast.Load()), [t.operand if neg else t], [])
            n.test = _embryon_ast.UnaryOp(_embryon_ast.Not(), v) if neg else v
        return n

def __executer_tests(source):
    arbre = _embryon_ast.fix_missing_locations(__Strict().visit(_embryon_ast.parse(source)))
    exec(compile(arbre, "<tests>", "exec"), globals())
"#;

/// Marque imprévisible pour le modèle (changée à chaque exécution).
fn marque_fin() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut h = RandomState::new().build_hasher();
    h.write_u64(N.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    if let Ok(d) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        h.write_u128(d.as_nanos());
    }
    format!("EMBRYON-FIN-{:016x}", h.finish())
}

/// Ajoute l'affichage de la marque après le dernier test. `None` si on ne sait pas
/// l'afficher dans ce langage (le code de sortie seul compte alors).
fn avec_marque(
    v: &dyn Verificateur,
    langage: Langage,
    programme: &str,
    marque: &str,
) -> Option<String> {
    match langage {
        Langage::Python => Some(format!(
            "{programme}
print({marque:?}, flush=True)
"
        )),
        Langage::Rust => {
            // Les tests sont dans `fn main() { … }`, à la fin : la marque avant sa `}`.
            let debut = programme.rfind("fn main()")?;
            let fin = programme.rfind('}')?;
            (fin > debut).then(|| {
                format!(
                    "{}    println!({marque:?});\n}}{}",
                    &programme[..fin],
                    &programme[fin + 1..]
                )
            })
        }
        Langage::Appris(_) => v.afficher(langage, marque).map(|l| {
            format!(
                "{programme}
{l}
"
            )
        }),
    }
}

// ---------------------------------------------------------------- chargement

#[derive(Deserialize)]
struct LigneMbpp {
    task_id: u32,
    #[serde(default)]
    code: String,
    text: String,
    #[serde(default)]
    test_setup_code: String,
    test_list: Vec<String>,
    #[serde(default)]
    challenge_test_list: Vec<String>,
}

/// Lit `mbpp.jsonl` (format du dépôt google-research).
pub fn charger_mbpp(texte: &str) -> Result<Vec<Exercice>> {
    let mut v = Vec::new();
    for l in texte.lines().filter(|l| !l.trim().is_empty()) {
        let m: LigneMbpp = serde_json::from_str(l).context("ligne MBPP invalide")?;
        let solution = m.code.replace('\r', "");
        let partie = match m.task_id {
            // Tests qui utilisent une classe absente de l'énoncé : insolubles.
            367 | 927 => Partie::Reserve,
            11..=510 => Partie::Examen,
            601.. => Partie::Entrainement,
            _ => Partie::Reserve,
        };
        let mut tests: Vec<String> = m.test_list.clone();
        tests.extend(m.challenge_test_list.iter().cloned());
        v.push(Exercice {
            id: format!("mbpp-{}", m.task_id),
            source: Source::Mbpp,
            langage: Langage::Python,
            genre: Genre::Ecrire,
            solution,
            partie,
            enonce: m.text,
            entete: String::new(),
            preparation: m.test_setup_code,
            tests: tests.join("\n").replace('\r', ""),
            exemple_test: m.test_list.first().cloned().unwrap_or_default(),
        });
    }
    Ok(v)
}

#[derive(Deserialize)]
struct LigneHumanEval {
    task_id: String,
    prompt: String,
    test: String,
    #[serde(default)]
    canonical_solution: String,
}

/// Lit `HumanEval.jsonl.gz` (ou sa version décompressée).
pub fn charger_humaneval(octets: &[u8]) -> Result<Vec<Exercice>> {
    let texte = if octets.starts_with(&[0x1f, 0x8b]) {
        let mut s = String::new();
        flate2::read::GzDecoder::new(octets)
            .read_to_string(&mut s)
            .context("décompression de HumanEval")?;
        s
    } else {
        String::from_utf8(octets.to_vec())?
    };
    let mut v = Vec::new();
    for l in texte.lines().filter(|l| !l.trim().is_empty()) {
        let h: LigneHumanEval = serde_json::from_str(l).context("ligne HumanEval invalide")?;
        let n = h.task_id.rsplit('/').next().unwrap_or("?").to_owned();
        v.push(Exercice {
            id: format!("humaneval-{n}"),
            source: Source::HumanEval,
            langage: Langage::Python,
            genre: Genre::Ecrire,
            solution: format!("{}{}", h.prompt, h.canonical_solution),
            partie: Partie::Examen,
            enonce: String::new(),
            entete: h.prompt,
            preparation: String::new(),
            tests: h.test,
            exemple_test: String::new(),
        });
    }
    Ok(v)
}

#[derive(Deserialize)]
struct LigneMultiplE {
    name: String,
    prompt: String,
    tests: String,
}

/// Lit un fichier MultiPL-E (une ligne JSON par problème, champs `name`, `prompt`,
/// `tests` ; éventuellement enveloppée dans `{"row": …}` comme le renvoie l'API de
/// Hugging Face). Noms : `HumanEval_0_has_close_elements`, `mbpp_3_is_not_prime`.
pub fn charger_multiple(texte: &str, langage: Langage) -> Result<Vec<Exercice>> {
    let mut v = Vec::new();
    for l in texte.lines().filter(|l| !l.trim().is_empty()) {
        let mut j: serde_json::Value =
            serde_json::from_str(l).context("ligne MultiPL-E invalide")?;
        if let Some(r) = j.get_mut("row") {
            j = r.take();
        }
        let m: LigneMultiplE = serde_json::from_value(j).context("ligne MultiPL-E incomplète")?;
        let mut morceaux = m.name.split('_');
        let jeu = morceaux.next().unwrap_or("").to_lowercase();
        let n: u32 = morceaux.next().and_then(|n| n.parse().ok()).unwrap_or(0);
        let partie = match (jeu.as_str(), n) {
            ("humaneval", _) => Partie::Examen,
            ("mbpp", 11..=510) => Partie::Examen,
            ("mbpp", 601..) => Partie::Entrainement,
            _ => Partie::Reserve,
        };
        v.push(Exercice {
            id: format!("{}-{jeu}-{n}", langage.bloc()),
            source: Source::MultiplE,
            langage,
            genre: Genre::Ecrire,
            solution: String::new(),
            partie,
            enonce: String::new(),
            entete: m.prompt,
            preparation: String::new(),
            tests: m.tests,
            exemple_test: String::new(),
        });
    }
    Ok(v)
}

/// Charge tous les exercices présents dans un dossier : `mbpp.jsonl`,
/// `HumanEval.jsonl.gz`, et `perso.jsonl` (lignes [`Exercice`]).
pub fn charger_dossier(dossier: &Path) -> Result<Vec<Exercice>> {
    let mut v = Vec::new();
    let mbpp = dossier.join("mbpp.jsonl");
    if mbpp.is_file() {
        v.extend(charger_mbpp(&std::fs::read_to_string(&mbpp)?)?);
    }
    let he = dossier.join("HumanEval.jsonl.gz");
    if he.is_file() {
        v.extend(charger_humaneval(&std::fs::read(&he)?)?);
    }
    let crux = dossier.join("cruxeval.jsonl");
    if crux.is_file() {
        v.extend(crate::comprehension::charger_cruxeval(
            &std::fs::read_to_string(&crux)?,
        )?);
    }
    for f in ["multipl-e-humaneval-rs.jsonl", "multipl-e-mbpp-rs.jsonl"] {
        let f = dossier.join(f);
        if f.is_file() {
            v.extend(charger_multiple(
                &std::fs::read_to_string(&f)?,
                Langage::Rust,
            )?);
        }
    }
    // Langages appris : `multipl-e-<jeu>-<langage>.jsonl` (ex. humaneval-js), rangés
    // par la recette qui les a téléchargés.
    for l in Langage::tous() {
        if let Langage::Appris(id) = l {
            for f in crate::langages::fichiers_exercices(dossier, id) {
                v.extend(charger_multiple(&std::fs::read_to_string(&f)?, l)?);
            }
        }
    }
    // Programmation compétitive (TACO-verified, rStar-Coder), rangée par evolution.ps1.
    let taco = dossier.join("taco-verified.jsonl");
    if taco.is_file() {
        v.extend(crate::concours::charger_fichier(
            &taco,
            crate::concours::ligne_taco,
        )?);
    }
    let rstar = dossier.join("rstar-coder.jsonl");
    if rstar.is_file() {
        v.extend(crate::concours::charger_fichier(
            &rstar,
            crate::concours::ligne_rstar,
        )?);
    }
    let perso = dossier.join("perso.jsonl");
    if perso.is_file() {
        for l in std::fs::read_to_string(&perso)?.lines() {
            if !l.trim().is_empty() {
                v.push(serde_json::from_str(l).context("ligne de perso.jsonl invalide")?);
            }
        }
    }
    // Rien qui ressemble à l'examen final (13 mots d'affilée) n'est appris ni mesuré.
    let ecartes = crate::decontamination::appliquer(&mut v, &dossier.join("examen"))?;
    if ecartes > 0 {
        tracing::info!("{ecartes} exercices écartés : trop proches de l'examen final");
    }
    Ok(v)
}

/// Tirage de `n` exercices **renouvelé chaque nuit** (audit E16 : avec toujours les
/// mêmes, Embryon finirait choisie pour réussir ceux-là). Le même `graine` donne le même
/// tirage : la version en service et la nouvelle sont mesurées sur les mêmes exercices.
pub fn tirage(v: &[Exercice], n: usize, graine: u64) -> Vec<Exercice> {
    let cle = |id: &str| {
        id.bytes().fold(graine ^ 0x9E37_79B9_7F4A_7C15, |h, c| {
            (h ^ c as u64).wrapping_mul(0x0100_0000_01B3)
        })
    };
    let mut t: Vec<&Exercice> = v.iter().collect();
    t.sort_by_key(|e| cle(&e.id));
    t.into_iter().take(n).cloned().collect()
}

/// Prend `n` éléments répartis régulièrement (toujours les mêmes : bancs comparables
/// d'une nuit à l'autre).
pub fn echantillon<T: Clone>(v: &[T], n: usize) -> Vec<T> {
    if n >= v.len() {
        return v.to_vec();
    }
    (0..n).map(|i| v[i * v.len() / n].clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MBPP: &str = r#"{"text": "Write a function to add two numbers.", "code": "def add(a, b):\r\n  return a + b", "task_id": 700, "test_setup_code": "", "test_list": ["assert add(1, 2) == 3", "assert add(0, 0) == 0"], "challenge_test_list": []}
{"text": "Write a function to double.", "code": "x", "task_id": 20, "test_setup_code": "", "test_list": ["assert dbl(2) == 4"], "challenge_test_list": []}"#;

    struct Rien;
    impl Verificateur for Rien {
        fn executer(&self, _: Langage, _: &str, _: Duration) -> Result<Issue> {
            unreachable!()
        }
        fn langages(&self) -> Vec<Langage> {
            vec![]
        }
    }

    #[test]
    fn marque_de_fin() {
        let rs = avec_marque(
            &Rien,
            Langage::Rust,
            "fn f() {}\nfn main() {\n    assert_eq!(1, 1);\n}\n",
            "M",
        )
        .unwrap();
        assert!(
            rs.ends_with("    assert_eq!(1, 1);\n    println!(\"M\");\n}\n"),
            "{rs}"
        );
        let py = avec_marque(&Rien, Langage::Python, "assert True", "M").unwrap();
        assert!(py.ends_with("print(\"M\", flush=True)\n"));
        assert!(avec_marque(&Rien, Langage::Appris("js"), "x", "M").is_none());
        assert_ne!(marque_fin(), marque_fin());
    }

    #[test]
    fn tirage_renouvele() {
        let v = charger_mbpp(MBPP).unwrap();
        let mut tous = Vec::new();
        for i in 0..50 {
            let mut e = v[0].clone();
            e.id = format!("e{i}");
            tous.push(e);
        }
        let a = tirage(&tous, 10, 1);
        assert_eq!(a, tirage(&tous, 10, 1));
        assert_ne!(a, tirage(&tous, 10, 2));
        assert_eq!(a.len(), 10);
    }

    #[test]
    fn mbpp_parties_et_programme() {
        let v = charger_mbpp(MBPP).unwrap();
        assert_eq!(v[0].partie, Partie::Entrainement);
        assert_eq!(v[1].partie, Partie::Examen);
        assert!(v[0].consigne().contains("assert add(1, 2) == 3"));
        let rep = "Voici :\n```python\ndef add(a, b):\n    return a + b\n\nif __name__ == \"__main__\":\n    print(add(int(input()), 2))\n```\nVoilà.";
        let p = v[0].programme(rep);
        assert!(p.starts_with("def add(a, b):\n    return a + b\n\nimport ast as _embryon_ast"));
        assert!(p.contains("__executer_tests(\"assert add(1, 2) == 3"));
        assert!(!p.contains("input"));
    }

    #[test]
    fn humaneval_entete_complete() {
        let ex = Exercice {
            id: "humaneval-0".into(),
            source: Source::HumanEval,
            langage: Langage::Python,
            genre: Genre::Ecrire,
            solution: String::new(),
            partie: Partie::Banc,
            enonce: String::new(),
            entete: "from typing import List\n\ndef f(x: List[int]) -> int:\n    \"\"\"doc\"\"\"\n"
                .into(),
            preparation: String::new(),
            tests: "def check(c):\n    assert c([1]) == 1\n".into(),
            exemple_test: String::new(),
        };
        // Corps seul : l'entête est ajouté.
        let p = ex.programme("```python\n    return sum(x)\n```");
        assert!(p.starts_with("from typing import List\n\ndef f("));
        assert!(p.contains("check(f)\\n\")"), "{p}");
        // Fonction entière sans import : les imports de l'entête sont ajoutés.
        let p = ex.programme("```python\ndef f(x: List[int]) -> int:\n    return sum(x)\n```");
        assert!(p.starts_with("from typing import List\ndef f("));
    }

    #[test]
    fn programme_rust() {
        let v = charger_multiple(
            r#"{"row": {"name": "HumanEval_0_has_close_elements", "prompt": "use std::collections::HashMap;\n/// doc\nfn has_close_elements(numbers: Vec<f64>, threshold: f64) -> bool {\n", "tests": "}\n\nfn main() {\n    let candidate = has_close_elements;\n    assert_eq!(candidate(vec![1.0, 2.0], 0.5), false);\n}\n"}}
{"name": "mbpp_700_add", "prompt": "fn add(a: isize) -> isize {\n", "tests": "}\nfn main() {}\n"}"#,
            Langage::Rust,
        )
        .unwrap();
        assert_eq!(v[0].id, "rust-humaneval-0");
        assert_eq!(v[0].partie, Partie::Examen);
        assert_eq!(v[1].partie, Partie::Entrainement);
        // Fonction entière : le `use` est ajouté, la `}` des tests retirée.
        let p = v[0].programme("```rust\nfn has_close_elements(numbers: Vec<f64>, threshold: f64) -> bool {\n    false\n}\n```");
        assert!(p.contains("use std::collections::HashMap;\nfn has_close_elements"));
        assert!(p.contains("}\n\n\nfn main()") || p.contains("}\n\nfn main()"));
        assert_eq!(p.matches('{').count(), p.matches('}').count());
        // Corps seul : entête + corps + tests.
        let p = v[1].programme("```rust\n    a + 1\n```");
        assert!(p.contains("fn add(a: isize) -> isize {\n    a + 1\n}"));
        assert_eq!(p.matches('{').count(), p.matches('}').count());
    }

    #[test]
    fn extraction() {
        assert_eq!(extraire_code("```py\nprint(1)\n```"), "print(1)");
        assert_eq!(
            extraire_code("```bash\nls\n```\n```python\nx = 1\n```"),
            "x = 1"
        );
        assert_eq!(extraire_code("x = 2\n"), "x = 2");
    }

    #[test]
    fn echantillon_regulier() {
        let v: Vec<u32> = (0..10).collect();
        assert_eq!(echantillon(&v, 3), vec![0, 3, 6]);
        assert_eq!(echantillon(&v, 20).len(), 10);
    }
}
