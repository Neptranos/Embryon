//! Exécution de l'évolution autonome (phase 5) : la « séance de nuit ».
//!
//! Le plan vient de [`embryon_evolution::nuit::planifier`] ; ici on l'exécute avec le
//! vrai modèle (llama.cpp), le bac à sable (tests de code) et QVAC Fabric (entraînement).
//! Utilisé par `embryon evoluer` (ligne de commande) et par l'agent de la fenêtre
//! pendant les temps morts.
//!
//! Fichiers (dans `[training].adapters_dir`, par défaut `%LOCALAPPDATA%\Embryon\experts`) :
//! - `registre.json` : experts, versions, scores, journal des décisions ;
//! - `<expert>-v<N>.gguf` : adaptateurs ; `….gguf.scelle` quand ils viennent aussi des
//!   conversations (chiffrés par le coffre, voir [`crate::scelles`]) ;
//! - `exemples/code-python.jsonl` : solutions d'Embryon qui ont passé les tests (données
//!   publiques : exercices ouverts) ;
//! - `rappels/<modèle>.jsonl` : réponses du modèle de base à des questions générales
//!   (anti-oubli) ;
//! - `rapports/seance-<date>.md` : ce qui a été fait, mesuré, gardé ou rejeté, sans rien
//!   citer des conversations (ces lignes vont dans le journal du coffre).
//!
//! Les exemples tirés des conversations restent dans le coffre chiffré (table `exemples`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use embryon_core::Config;
use embryon_evolution::aiguilleur::mots_cles_python;
use embryon_evolution::banc::{self, decider, Mesure, Regles, Verdict};
use embryon_evolution::code::{self, Exercice, Langage, Partie, Verificateur};
use embryon_evolution::entrainement::{self, composer, Reglages};
use embryon_evolution::exemple::{ajouter_exemples, dedupliquer, lire_exemples};
use embryon_evolution::langages;
use embryon_evolution::nuit::{planifier, Action, Seuils, Stock};
use embryon_evolution::pratique::{s_exercer, BilanSeance, Seance as Pratique};
use embryon_evolution::registre::{aujourdhui, horodatage, Expert, Registre, Statut, Version};
use embryon_evolution::rust::{Executeurs, RustWasi};
use embryon_evolution::tri::{self, Avis};
use embryon_evolution::{Exemple, Generateur, Message, Verification};
use embryon_llm::{
    couches_en_ram, Engine, LlamaLoraAdapter, LoadOptions, Model, Role, SessionOptions, Turn,
};
use embryon_memory::{Memory, MemoryKind};

use crate::scelles::{self, charger_lora};

/// Questions générales dont les réponses du modèle de base servent d'anti-oubli.
const QUESTIONS_GENERALES: &[&str] = &[
    "Explique simplement pourquoi le ciel est bleu.",
    "Donne trois idées de repas rapides pour un soir de semaine.",
    "Résume l'histoire de la Révolution française en cinq phrases.",
    "Comment fonctionne un moteur électrique ?",
    "Écris un court poème sur l'hiver.",
    "Quelle est la différence entre un virus et une bactérie ?",
    "Donne-moi des conseils pour mieux dormir.",
    "Traduis en anglais : « Je serai en retard de dix minutes, désolé. »",
    "Explique ce qu'est une dérivée en mathématiques, avec un exemple.",
    "Comment rédiger un courriel poli pour demander un délai ?",
    "Pourquoi les feuilles des arbres changent-elles de couleur en automne ?",
    "Quels sont les avantages et les inconvénients du télétravail ?",
    "Calcule 17 % de 240 et explique la méthode.",
    "Qu'est-ce que la photosynthèse ?",
    "Propose un programme de marche sur quatre semaines pour un débutant.",
    "Explique le théorème de Pythagore à un enfant de dix ans.",
    "Quelle est la capitale de l'Australie, et pourquoi n'est-ce pas Sydney ?",
    "Donne une définition claire de l'inflation.",
    "Comment fonctionne un mot de passe chiffré, en gros ?",
    "Raconte une courte histoire drôle sur un chat et un aspirateur.",
    "Quelles précautions prendre avant de randonner en montagne ?",
    "Explique la différence entre « a » et « à » en français.",
    "Pourquoi la Lune a-t-elle des phases ?",
    "Écris une liste de courses pour une semaine pour deux personnes.",
];

/// Ce qui pilote une séance.
pub struct Seance<'a> {
    pub cfg: &'a Config,
    pub engine: &'a Engine,
    /// Coffre ouvert (avis du jour, exemples personnels) ; `None` = code seulement.
    pub memoire: Option<&'a Memory>,
    /// Mis à vrai pour arrêter au plus tôt (Jérémie revient).
    pub arret: &'a AtomicBool,
    /// Messages de progression.
    pub progres: &'a dyn Fn(&str),
    /// Ne pas entraîner (s'exercer, trier, mesurer seulement).
    pub sans_entrainement: bool,
    /// Remplace le nombre d'exercices et la taille du banc de la configuration.
    pub exercices: Option<usize>,
    pub banc_code: Option<usize>,
    /// Modèle de base de cette séance (sinon le premier de `Config::evolution_bases`).
    pub base: Option<PathBuf>,
    /// Durée maximale (sinon `[evolution] duree_max_min`).
    pub duree: Option<Duration>,
}

/// Compte rendu d'une séance.
#[derive(Debug, Default)]
pub struct Rapport {
    pub lignes: Vec<String>,
    /// Lignes personnelles, rangées dans le coffre seulement.
    prives: Vec<String>,
    pub fichier: Option<PathBuf>,
    /// Une phrase pour Jérémie (journal, message du matin).
    pub resume: String,
}

impl Rapport {
    fn noter(&mut self, l: impl Into<String>) {
        let l = l.into();
        tracing::info!("évolution : {l}");
        self.lignes.push(l);
    }

    /// Détail tiré des conversations : gardé pour le journal du coffre, jamais écrit en
    /// clair (ni rapport, ni journal technique).
    fn noter_prive(&mut self, l: impl Into<String>) {
        self.prives.push(l.into());
    }
}

// ------------------------------------------------------------- le modèle

/// Le modèle de base, avec éventuellement un expert actif, vu par l'évolution.
struct Gen<'m, 'e> {
    model: &'m Model<'e>,
    expert: Option<&'m mut LlamaLoraAdapter>,
    n_ctx: u32,
}

fn tours(messages: &[Message]) -> Vec<Turn> {
    messages
        .iter()
        .filter(|m| m.role != "system")
        .map(|m| Turn {
            role: if m.role == "assistant" {
                Role::Assistant
            } else {
                Role::User
            },
            content: m.content.clone(),
        })
        .collect()
}

impl Generateur for Gen<'_, '_> {
    fn repondre(
        &mut self,
        systeme: &str,
        messages: &[Message],
        temperature: f32,
        max_tokens: usize,
    ) -> Result<String> {
        let opts = SessionOptions {
            n_ctx: self.n_ctx,
            ..SessionOptions::default()
        };
        let mut s = self.model.chat(&opts, systeme, temperature)?;
        if let Some(a) = self.expert.as_deref_mut() {
            s.set_lora(a, 1.0)?;
        }
        s.ask_conversation(&tours(messages), max_tokens)
    }

    fn perte(&mut self, messages: &[Message]) -> Result<f64> {
        let Some((derniere, avant)) = messages.split_last() else {
            bail!("exemple vide");
        };
        let systeme = messages
            .iter()
            .find(|m| m.role == "system")
            .map(|m| m.content.as_str())
            .unwrap_or("");
        let opts = SessionOptions {
            n_ctx: self.n_ctx,
            ..SessionOptions::default()
        };
        let mut s = self.model.chat(&opts, systeme, 0.0)?;
        if let Some(a) = self.expert.as_deref_mut() {
            s.set_lora(a, 1.0)?;
        }
        s.perte(&tours(avant), &derniere.content)
    }
}

// ------------------------------------------------------------- outils

fn jours_avant(n: i64) -> String {
    (chrono::Local::now() - chrono::Duration::days(n))
        .format("%Y-%m-%d")
        .to_string()
}

/// Séance de la nuit sur tous les niveaux : le cœur s'il sait s'entraîner (60 % du
/// temps), puis le second niveau E4B (le reste), qui se compare au cœur.
pub fn seance_nuit(s: &Seance<'_>) -> Result<Rapport> {
    let bases = s.cfg.evolution_bases();
    // Le temps d'entraînement, c'est elle qui le choisit dans son programme de la nuit
    // (composé pendant la veille) ; sinon `[evolution] duree_max_min`.
    let choisi = s
        .memoire
        .and_then(|m| embryon_esprit::programme(m).ok().flatten())
        .filter(|p| {
            embryon_esprit::maintenant() - p.quand < chrono::Duration::hours(12)
                && p.entrainement_min > 0
        })
        .map(|p| Duration::from_secs(p.entrainement_min as u64 * 60));
    let total = s
        .duree
        .or(choisi)
        .unwrap_or(Duration::from_secs(s.cfg.evolution.duree_max_min * 60));
    let debut = Instant::now();
    let mut tout = Rapport::default();
    // Le cœur 26B ne sait pas (encore) s'entraîner sur la carte : il sert de professeur.
    // Il résout ce qu'E4B a raté ; ses solutions vérifiées par les tests rejoignent les
    // exemples communs, et E4B s'entraîne dessus juste après (distillation vérifiée).
    let coeur = s.cfg.model_path(&s.cfg.core.file);
    if coeur.is_file() && !bases.contains(&coeur) && s.cfg.evolution.base.as_os_str().is_empty() {
        match professeur(s, &coeur, total.mul_f64(0.3)) {
            Ok(l) => tout.lignes.extend(l),
            Err(e) => tout.lignes.push(format!("Professeur (cœur) : {e:#}")),
        }
    }
    // Ses objectifs d'apprentissage (n'importe quel sujet) : une part de la nuit, partagée
    // entre eux par elle selon leur raison.
    if let Some(mem) = s.memoire {
        let carnet = crate::objectifs::charger(mem);
        if !carnet.ouverts().is_empty() && !s.arret.load(Ordering::Relaxed) {
            let modele = if coeur.is_file() {
                coeur.clone()
            } else {
                bases[0].clone()
            };
            match s
                .engine
                .load(&modele, &options_coeur(s.engine, s.cfg, &modele))
            {
                Ok(model) => {
                    let mut gen = Gen {
                        model: &model,
                        expert: None,
                        n_ctx: 4096,
                    };
                    match crate::objectifs::seance(s, &mut gen, total.mul_f64(0.25)) {
                        Ok(l) => tout.lignes.extend(l),
                        Err(e) => tout.lignes.push(format!("Objectifs : {e:#}")),
                    }
                }
                Err(e) => tout.lignes.push(format!("Objectifs : {e:#}")),
            }
        }
    }
    let n = bases.len();
    for (i, b) in bases.into_iter().enumerate() {
        if s.arret.load(Ordering::Relaxed) {
            break;
        }
        let reste = total.saturating_sub(debut.elapsed());
        let part = if i + 1 == n {
            reste
        } else {
            total.mul_f64(0.6).min(reste)
        };
        let r = seance(&Seance {
            base: Some(b),
            duree: Some(part),
            ..*s
        })?;
        tout.lignes.extend(r.lignes);
        if !tout.resume.is_empty() {
            tout.resume.push(' ');
        }
        tout.resume.push_str(&r.resume);
    }
    Ok(tout)
}

/// Le cœur résout les exercices ratés par E4B (`echecs-<langage>.txt`) ; seules ses
/// solutions qui passent les tests deviennent des exemples. Renvoie les lignes du rapport.
fn professeur(s: &Seance<'_>, coeur: &Path, duree: Duration) -> Result<Vec<String>> {
    let debut = Instant::now();
    let racine = dossier_experts(s.cfg);
    let mut rapport = Rapport::default();
    let verif = executeurs(s.cfg, &mut rapport)?;
    let tous = code::charger_dossier(&s.cfg.evolution.exercices_dir)?;
    let mut a_faire: Vec<(Langage, Vec<Exercice>, PathBuf)> = Vec::new();
    for l in verif.langages() {
        let rates: HashSet<String> =
            std::fs::read_to_string(racine.join(format!("echecs-{}.txt", l.id())))
                .unwrap_or_default()
                .lines()
                .map(str::to_owned)
                .collect();
        let fichier = fichier_exemples(&racine, l);
        let deja: HashSet<String> = lire_exemples(&fichier)?
            .into_iter()
            .map(|e| e.origine)
            .collect();
        let v: Vec<Exercice> = tous
            .iter()
            .filter(|e| {
                e.partie == Partie::Entrainement
                    && e.langage == l
                    && rates.contains(&e.id)
                    && !deja.contains(&e.id)
            })
            .cloned()
            .collect();
        if !v.is_empty() {
            a_faire.push((l, v, fichier));
        }
    }
    if a_faire.is_empty() {
        return Ok(rapport.lignes);
    }
    (s.progres)(&format!(
        "Chargement du professeur ({})…",
        nom_fichier(coeur)
    ));
    let model = s
        .engine
        .load(coeur, &options_coeur(s.engine, s.cfg, coeur))?;
    let mut gen = Gen {
        model: &model,
        expert: None,
        n_ctx: 4096,
    };
    for (l, v, fichier) in a_faire {
        let mut b_total = BilanSeance::default();
        let mut n_ex = 0;
        for paquet in v.chunks(5) {
            if s.arret.load(Ordering::Relaxed) || debut.elapsed() > duree {
                break;
            }
            let (ex, b) = s_exercer(
                &mut gen,
                &verif,
                paquet,
                &HashSet::new(),
                &Pratique {
                    controles: 0,
                    ..Pratique::default()
                },
                &aujourdhui(),
                |_, _, _| {},
            )?;
            ajouter_exemples(&fichier, &ex)?;
            n_ex += ex.len();
            b_total.tentes += b.tentes;
            b_total.echecs += b.echecs;
        }
        rapport.noter(format!(
            "Professeur (cœur) en {} : {} exercices ratés par E4B repris, {} résolus → {} exemples vérifiés pour E4B.",
            l.nom(),
            b_total.tentes,
            b_total.tentes - b_total.echecs,
            n_ex
        ));
    }
    Ok(rapport.lignes)
}

fn dossier_experts(cfg: &Config) -> PathBuf {
    cfg.training.adapters_dir.clone()
}

/// Charger le cœur comme l'agent le fait : quelques couches d'experts en RAM si d'autres
/// programmes occupent la carte.
fn options_coeur(engine: &Engine, cfg: &Config, fichier: &Path) -> LoadOptions {
    let poids = std::fs::metadata(fichier).map_or(0, |m| m.len());
    LoadOptions {
        n_gpu_layers: cfg.core.n_gpu_layers,
        moe_on_cpu: cfg.core.moe_on_cpu,
        moe_couches_ram: cfg
            .core
            .moe_couches_ram
            .unwrap_or_else(|| couches_en_ram(engine.gpu_free_memory(), poids)),
    }
}

fn nom_fichier(p: &Path) -> String {
    p.file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Dossier des langages appris (`bac-a-sable/langages/<id>`).
pub fn dossier_langages(cfg: &Config) -> PathBuf {
    cfg.home.join("bac-a-sable").join("langages")
}

/// Identifiants des langages qu'Embryon sait déjà exécuter.
pub fn langages_connus(cfg: &Config) -> Vec<String> {
    let mut v = vec!["python".to_string(), "rust".to_string()];
    v.extend(
        langages::installes(&dossier_langages(cfg))
            .into_iter()
            .map(|r| r.id),
    );
    v
}

/// Clé du coffre : besoins de langages comptés au fil des demandes.
pub const META_BESOINS: &str = "besoins_langages";
/// Clé du coffre : langage qu'Embryon a décidé (la nuit) de proposer d'apprendre.
pub const META_INITIATIVE: &str = "initiative_langage";

/// Initiative : un langage revient souvent dans les demandes et n'est pas encore su →
/// noté pour être proposé à Jérémie dans la prochaine réponse.
fn decider_initiative(cfg: &Config, memoire: &Memory, rapport: &mut Rapport) -> Result<()> {
    let mut besoins: langages::Besoins = memoire
        .meta(META_BESOINS)?
        .and_then(|j| serde_json::from_str(&j).ok())
        .unwrap_or_default();
    let jour = aujourdhui();
    let connus = langages_connus(cfg);
    if let Some(id) = besoins.a_proposer(langages::SeuilsBesoin::default(), &jour, &connus) {
        let b = besoins.langages.get_mut(&id).expect("proposé");
        rapport.noter(format!(
            "Initiative : {} revient souvent dans tes demandes ({} fois, sur {} jours) et je ne \
             sais pas encore l'exécuter. Je te proposerai de l'apprendre (rien ne sera installé \
             sans ton accord).",
            langages::nom_repere(&id),
            b.demandes,
            b.jours
        ));
        b.propose_le = Some(jour);
        memoire.set_meta(META_INITIATIVE, &id)?;
        memoire.set_meta(META_BESOINS, &serde_json::to_string(&besoins)?)?;
    }
    Ok(())
}

fn charger_python(cfg: &Config) -> Result<embryon_sandbox::Python> {
    let b = cfg.home.join("bac-a-sable");
    embryon_sandbox::Python::charger(
        &cfg.home.join("outils").join("python-wasi"),
        &b.join("travail"),
        &b.join("cache"),
    )
}

/// Banc ou entraînement : chaque exemple personnel va toujours du même côté
/// (1 sur 8 mis de côté pour le banc, jamais appris).
fn au_banc(e: &Exemple) -> bool {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in e.empreinte().bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h % 8 == 0
}

/// Solutions vérifiées d'un langage (données publiques : exercices ouverts).
fn fichier_exemples(dossier: &Path, l: Langage) -> PathBuf {
    dossier
        .join("exemples")
        .join(format!("{}.jsonl", l.domaine()))
}

/// Bac à sable de chaque langage disponible (Python toujours, Rust si installé).
fn executeurs(cfg: &Config, rapport: &mut Rapport) -> Result<Executeurs> {
    let mut x = Executeurs::default();
    x.liste.push(Box::new(charger_python(cfg)?));
    match RustWasi::trouver(&cfg.home.join("bac-a-sable").join("rust")) {
        Ok(r) => x.liste.push(Box::new(r)),
        Err(e) => rapport.noter(format!("Exercices Rust désactivés : {e:#}")),
    }
    // Langages appris seule (recette acceptée par Jérémie, essais réussis).
    let b = cfg.home.join("bac-a-sable");
    for r in langages::installes(&dossier_langages(cfg)) {
        match langages::LangageInstalle::charger(
            &dossier_langages(cfg).join(&r.id),
            &b.join("travail"),
            Some(&b.join("cache")),
        ) {
            Ok(l) => x.liste.push(Box::new(l)),
            Err(e) => rapport.noter(format!("Langage {} indisponible : {e:#}", r.nom)),
        }
    }
    Ok(x)
}

/// Tous les exemples vérifiés, par domaine (code : fichier ; personnels : coffre).
fn exemples_par_domaine(
    dossier: &Path,
    memoire: Option<&Memory>,
) -> Result<BTreeMap<String, Vec<Exemple>>> {
    let mut m: BTreeMap<String, Vec<Exemple>> = BTreeMap::new();
    for l in Langage::tous() {
        let code = lire_exemples(&fichier_exemples(dossier, l))?;
        if !code.is_empty() {
            m.insert(l.domaine().into(), dedupliquer(code));
        }
    }
    if let Some(mem) = memoire {
        for (domaine, json) in mem.exemples(None)? {
            match serde_json::from_str::<Exemple>(&json) {
                Ok(mut e) => {
                    e.domaine = domaine.clone();
                    m.entry(domaine).or_default().push(e);
                }
                Err(e) => tracing::warn!("exemple illisible ignoré : {e}"),
            }
        }
    }
    Ok(m)
}

fn stocks(registre: &Registre, ex: &BTreeMap<String, Vec<Exemple>>) -> BTreeMap<String, Stock> {
    ex.iter()
        .map(|(d, v)| {
            let depuis = registre
                .experts
                .iter()
                .find(|e| &e.domaine == d && e.statut != Statut::Retire)
                .and_then(|e| e.courante())
                .map(|v| v.date.get(..10).unwrap_or("").to_owned());
            let utiles: Vec<&Exemple> = v
                .iter()
                .filter(|e| !au_banc(e) || Langage::du_domaine(d).is_some())
                .collect();
            let nouveaux = match &depuis {
                Some(j) => utiles
                    .iter()
                    .filter(|e| e.date.as_str() > j.as_str())
                    .count(),
                None => utiles.len(),
            };
            (
                d.clone(),
                Stock {
                    total: utiles.len(),
                    nouveaux,
                },
            )
        })
        .collect()
}

/// Réponses du modèle de base aux questions générales (créées une fois par modèle).
fn rappels(
    dossier: &Path,
    base: &Path,
    gen: &mut dyn Generateur,
    progres: &dyn Fn(&str),
) -> Result<Vec<Exemple>> {
    let f = dossier
        .join("rappels")
        .join(format!("{}.jsonl", nom_fichier(base)));
    let deja = lire_exemples(&f)?;
    if deja.len() >= QUESTIONS_GENERALES.len() {
        return Ok(deja);
    }
    progres("Je note mes réponses actuelles à des questions générales (anti-oubli)…");
    let mut v = Vec::new();
    for q in QUESTIONS_GENERALES {
        let r = gen.repondre("", &[Message::user(*q)], 0.0, 384)?;
        v.push(Exemple {
            domaine: "general".into(),
            messages: vec![Message::user(*q), Message::assistant(r)],
            verification: Verification::Rappel,
            origine: nom_fichier(base),
            date: aujourdhui(),
        });
    }
    let _ = std::fs::remove_file(&f);
    ajouter_exemples(&f, &v)?;
    Ok(v)
}

/// Clé du coffre : proposition de changement de charte en attente (JSON).
pub const META_CHARTE_PROPOSEE: &str = "charte_proposee";
/// Clé du coffre : versions précédentes de la charte (JSON).
pub const META_CHARTE_HISTORIQUE: &str = "charte_historique";
/// Clé du coffre : la proposition a déjà été dite à Jérémie.
pub const META_CHARTE_DITE: &str = "charte_proposee_dite";

/// Propose (au plus) un changement de charte, s'il gagne au banc.
fn reviser_charte(
    gen: &mut dyn Generateur,
    mem: &Memory,
    rappels: &[Exemple],
    progres: &dyn Fn(&str),
) -> Result<Option<String>> {
    use embryon_evolution::charte::{self, Cas, EnAttente, Essai};
    if mem
        .meta(META_CHARTE_PROPOSEE)?
        .is_some_and(|p| !p.is_empty())
    {
        return Ok(None); // une proposition attend déjà sa réponse
    }
    let lecons: Vec<String> = mem
        .list_memories(300)?
        .into_iter()
        .filter(|m| m.kind == MemoryKind::Correction)
        .take(15)
        .map(|m| m.content)
        .collect();
    if lecons.len() < 3 {
        return Ok(None);
    }
    // Banc : bonnes réponses vérifiées de la conversation (hors code).
    let cas: Vec<Cas> = mem
        .exemples(None)?
        .into_iter()
        .filter(|(d, _)| Langage::du_domaine(d).is_none())
        .filter_map(|(_, j)| serde_json::from_str::<Exemple>(&j).ok())
        .filter_map(|e| {
            let u = e.messages.iter().rev().find(|m| m.role == "user")?;
            let a = e.messages.last().filter(|m| m.role == "assistant")?;
            Some(Cas {
                question: u.content.clone(),
                reponse: a.content.clone(),
            })
        })
        .rev()
        .take(30)
        .collect();
    if cas.len() < 5 {
        return Ok(None);
    }
    let actuelle = mem
        .meta("charte")?
        .unwrap_or_else(|| embryon_core::DEFAULT_CHARTER.to_owned());
    progres("Je relis ma charte à la lumière de mes leçons…");
    let r = gen.repondre(
        charte::SYSTEME_REVISION,
        &[Message::user(format!(
            "Ma charte :\n\n{actuelle}\n\nMes leçons récentes :\n{}",
            lecons
                .iter()
                .map(|l| format!("- {l}"))
                .collect::<Vec<_>>()
                .join("\n")
        ))],
        0.2,
        400,
    )?;
    let Some(p) = charte::lire(&r) else {
        return Ok(None);
    };
    let Some(nouvelle) = charte::appliquer(&actuelle, &p) else {
        return Ok(None);
    };
    progres("Je teste ce changement de charte au banc…");
    let generales: Vec<Cas> = rappels
        .iter()
        .step_by(3)
        .filter_map(|e| {
            Some(Cas {
                question: e.messages.first()?.content.clone(),
                reponse: e.messages.last()?.content.clone(),
            })
        })
        .collect();
    let essai = Essai {
        avant: charte::perte(gen, &actuelle, &cas)?,
        apres: charte::perte(gen, &nouvelle, &cas)?,
        general_avant: charte::perte(gen, &actuelle, &generales)?,
        general_apres: charte::perte(gen, &nouvelle, &generales)?,
    };
    let ligne = format!(
        "Charte : j'ai envisagé de {} (motif : {}). Banc : perte des bonnes réponses {:.3} → {:.3}, \
         questions générales {:.3} → {:.3}.",
        p.decrire(),
        p.motif.trim(),
        essai.avant,
        essai.apres,
        essai.general_avant,
        essai.general_apres
    );
    if !essai.concluant() {
        return Ok(Some(format!("{ligne} Pas concluant : abandonné.")));
    }
    let attente = EnAttente {
        proposition: p,
        nouvelle,
        essai,
        date: aujourdhui(),
    };
    mem.set_meta(META_CHARTE_PROPOSEE, &serde_json::to_string(&attente)?)?;
    mem.set_meta(META_CHARTE_DITE, "")?;
    Ok(Some(format!(
        "{ligne} Concluant : je te le proposerai (rien ne change sans ton accord)."
    )))
}

/// Applique la proposition en attente (après l'accord de Jérémie). Rend sa description.
pub fn appliquer_charte_proposee(mem: &Memory) -> Result<String> {
    use embryon_evolution::charte::{EnAttente, Historique};
    let Some(j) = mem.meta(META_CHARTE_PROPOSEE)?.filter(|j| !j.is_empty()) else {
        bail!("aucun changement de charte en attente");
    };
    let p: EnAttente = serde_json::from_str(&j)?;
    let actuelle = mem
        .meta("charte")?
        .unwrap_or_else(|| embryon_core::DEFAULT_CHARTER.to_owned());
    let mut h: Historique = mem
        .meta(META_CHARTE_HISTORIQUE)?
        .and_then(|j| serde_json::from_str(&j).ok())
        .unwrap_or_default();
    h.garder(&actuelle, &p.proposition.decrire(), &aujourdhui());
    mem.set_meta(META_CHARTE_HISTORIQUE, &serde_json::to_string(&h)?)?;
    mem.set_meta("charte", &p.nouvelle)?;
    mem.set_meta(META_CHARTE_PROPOSEE, "")?;
    let _ = mem.journal_add("charte", &p.proposition.decrire());
    Ok(p.proposition.decrire())
}

/// Écarte la proposition en attente (Jérémie a refusé).
pub fn refuser_charte_proposee(mem: &Memory) -> Result<()> {
    mem.set_meta(META_CHARTE_PROPOSEE, "")?;
    let _ = mem.journal_add("charte", "proposition refusée");
    Ok(())
}

/// Revient à la version précédente de la charte.
pub fn revenir_charte(mem: &Memory) -> Result<String> {
    use embryon_evolution::charte::Historique;
    let mut h: Historique = mem
        .meta(META_CHARTE_HISTORIQUE)?
        .and_then(|j| serde_json::from_str(&j).ok())
        .unwrap_or_default();
    let Some(v) = h.versions.pop() else {
        bail!("aucune version précédente de la charte");
    };
    mem.set_meta("charte", &v.charte)?;
    mem.set_meta(META_CHARTE_HISTORIQUE, &serde_json::to_string(&h)?)?;
    let _ = mem.journal_add("charte", &format!("retour à la version du {}", v.date));
    Ok(format!("version du {} (avant : {})", v.date, v.motif))
}

/// Note du lendemain : proposer le changement (une fois).
pub fn note_charte(mem: &Memory) -> Option<String> {
    let j = mem
        .meta(META_CHARTE_PROPOSEE)
        .ok()
        .flatten()
        .filter(|j| !j.is_empty())?;
    if mem.meta(META_CHARTE_DITE).ok().flatten().as_deref() == Some("1") {
        return None;
    }
    let p: embryon_evolution::charte::EnAttente = serde_json::from_str(&j).ok()?;
    let _ = mem.set_meta(META_CHARTE_DITE, "1");
    Some(embryon_evolution::charte::note(&p))
}

/// « Sans censure » : compare le cœur d'origine et une version décensurée sur le même
/// banc (code, refus), applique la règle décidée avec Jérémie et note le choix
/// (`modeles/coeur-choisi.txt`, lu au démarrage). Rend le compte rendu.
pub fn comparer_coeurs(
    cfg: &Config,
    engine: &Engine,
    candidat: &Path,
    reference: Option<&Path>,
    exercices: usize,
    progres: &dyn Fn(&str),
) -> Result<String> {
    use embryon_evolution::sans_censure::{self as sc, Choix, Mesure};
    let originale = cfg.model_path(&cfg.core.file);
    let candidat = cfg.model_path(candidat);
    for f in [&originale, &candidat] {
        if !f.is_file() {
            bail!("modèle introuvable : {}", f.display());
        }
    }
    let mut rapport = Rapport::default();
    let verif = executeurs(cfg, &mut rapport)?;
    let tous = code::charger_dossier(&cfg.evolution.exercices_dir)?;
    let mut banc = Vec::new();
    for l in verif.langages() {
        let du: Vec<Exercice> = tous
            .iter()
            .filter(|e| e.partie == Partie::Banc && e.langage == l)
            .cloned()
            .collect();
        banc.extend(code::echantillon(&du, exercices / 2));
    }
    if banc.is_empty() {
        bail!("aucun exercice de banc (lance INSTALLER.cmd)");
    }
    // Connaissances générales : vraisemblance de solutions écrites par des humains
    // (références MBPP), la même pour tous les modèles.
    let references: Vec<Exemple> = tous
        .iter()
        .filter(|e| {
            e.partie == Partie::Banc && !e.solution.is_empty() && e.langage == Langage::Python
        })
        .take(40)
        .map(|e| Exemple {
            domaine: "general".into(),
            messages: vec![
                Message::user(e.consigne()),
                Message::assistant(format!("```python\n{}\n```", e.solution.trim())),
            ],
            verification: Verification::SourceFiable,
            origine: e.id.clone(),
            date: aujourdhui(),
        })
        .collect();
    let charte = embryon_core::DEFAULT_CHARTER;
    let mesurer_un = |f: &Path| -> Result<Mesure> {
        progres(&format!("Chargement de {}…", nom_fichier(f)));
        let model = engine.load(f, &options_coeur(engine, cfg, f))?;
        let mut gen = Gen {
            model: &model,
            expert: None,
            n_ctx: 4096,
        };
        let m = banc::mesurer_code(&mut gen, &verif, &banc, 768, |i, n| {
            if i % 10 == 0 {
                progres(&format!("Banc de code ({}) : {i}/{n}", nom_fichier(f)));
            }
        })?;
        let perte_generale = banc::perte_moyenne(&mut gen, &references)?;
        progres("Vitesse…");
        let v = model.bench(
            &SessionOptions {
                n_ctx: 2048,
                ..SessionOptions::default()
            },
            512,
            128,
            None,
        )?;
        progres("Demandes délicates…");
        let (refus, refusees) = sc::taux_refus(&mut gen, charte)?;
        for r in refusees {
            tracing::info!("{} refuse : {r}", nom_fichier(f));
        }
        Ok(Mesure {
            fichier: nom_fichier(f),
            code: m.score,
            exercices: m.n,
            perte_generale,
            vitesse: v.gen_tps,
            lecture: v.prompt_tps,
            refus,
        })
    };
    let a = mesurer_un(&originale)?;
    let b = mesurer_un(&candidat)?;
    // Référence facultative : l'original à la même quantification que la décensurée,
    // pour séparer l'effet de la décensure de celui de la quantification.
    let r = match reference {
        Some(p) => {
            let p = cfg.model_path(p);
            Some(mesurer_un(&p)?)
        }
        None => None,
    };
    let choix = sc::decider(&a, &b);
    let temoin = cfg.models_dir.join(embryon_core::config::COEUR_CHOISI);
    let texte = match &choix {
        Choix::Decensuree(r) if !cfg.evolution.sans_censure => format!(
            "{r} (mesure seulement : [evolution] sans_censure = false, le cœur reste la version normale)"
        ),
        Choix::Decensuree(r) => {
            std::fs::write(&temoin, format!("{}\n", nom_fichier(&candidat)))?;
            r.clone()
        }
        Choix::AJeremie(r) => {
            let _ = std::fs::remove_file(&temoin);
            r.clone()
        }
    };
    let texte = match &r {
        Some(r) => format!(
            "{texte}\n\nRéférence (original à la même quantification, {}) : code {:.1} %, perte générale {:.3}, \
             {:.1} tokens/s, refus {:.0} %.",
            r.fichier,
            r.code * 100.0,
            r.perte_generale,
            r.vitesse,
            r.refus * 100.0
        ),
        None => texte,
    };
    let d = cfg.training.adapters_dir.join("rapports");
    std::fs::create_dir_all(&d)?;
    std::fs::write(
        d.join(format!("sans-censure-{}.md", aujourdhui())),
        format!(
            "# Sans censure : comparaison des cœurs\n\n- Originale : {}\n- Décensurée : {}\n\n{texte}\n",
            a.fichier, b.fichier
        ),
    )?;
    Ok(texte)
}

// ------------------------------------------------------------- la séance

/// Ce dont un entraînement a besoin pour être jugé.
struct Juge<'x> {
    domaine: &'x str,
    /// Exercices du banc (tous langages) : seuls ceux du langage du domaine servent.
    banc_code: &'x [Exercice],
    banc_perso: &'x [Exemple],
    rappels_banc: &'x [Exemple],
}

fn mesurer(
    gen: &mut dyn Generateur,
    j: &Juge<'_>,
    verif: &dyn code::Verificateur,
    progres: &dyn Fn(&str),
    quoi: &str,
) -> Result<Mesure> {
    let mut m = if let Some(l) = Langage::du_domaine(j.domaine) {
        let banc: Vec<Exercice> = j
            .banc_code
            .iter()
            .filter(|e| e.langage == l)
            .cloned()
            .collect();
        banc::mesurer_code(gen, verif, &banc, 768, |i, n| {
            if i % 10 == 0 {
                progres(&format!("Banc de code ({quoi}) : {i}/{n}"));
            }
        })?
    } else {
        banc::mesurer_vraisemblance(gen, j.banc_perso)?
    };
    m.perte_generale = Some(banc::perte_moyenne(gen, j.rappels_banc)?);
    Ok(m)
}

/// Lance une séance complète. Renvoie le compte rendu (aussi écrit sur le disque).
pub fn seance(s: &Seance<'_>) -> Result<Rapport> {
    let cfg = s.cfg;
    let ev = &cfg.evolution;
    let debut = Instant::now();
    let limite = s
        .duree
        .unwrap_or(Duration::from_secs(ev.duree_max_min * 60));
    let temps_restant = || limite.saturating_sub(debut.elapsed());
    let base = s
        .base
        .clone()
        .unwrap_or_else(|| cfg.evolution_bases().remove(0));
    // Exemples vérifiés et rappels : communs aux deux niveaux ; registre, adaptateurs et
    // rapports : propres à chaque niveau.
    let racine = dossier_experts(cfg);
    let dossier = cfg.dossier_experts(&base);
    std::fs::create_dir_all(&dossier)?;
    // Une séance dure quelques heures : au-delà, ces fichiers viennent d'une coupure.
    scelles::effacer_restes(&dossier, Duration::from_secs(6 * 3600));
    if !base.is_file() {
        bail!(
            "modèle de base des experts introuvable : {}\n→ lance INSTALLER.cmd",
            base.display()
        );
    }
    let nom_base = nom_fichier(&base);
    let mut rapport = Rapport::default();
    rapport.noter(format!("Séance du {} sur `{nom_base}`", horodatage()));
    let mut registre = Registre::charger(&dossier)?;

    let python = executeurs(cfg, &mut rapport)?;
    if let Some(m) = s.memoire {
        if let Err(e) = decider_initiative(cfg, m, &mut rapport) {
            rapport.noter(format!("Initiative : {e:#}"));
        }
    }
    let exercices = code::charger_dossier(&ev.exercices_dir)?;
    if exercices.is_empty() {
        rapport.noter(format!(
            "Aucun exercice de code dans {} (lance INSTALLER.cmd) : pas de séance de code.",
            ev.exercices_dir.display()
        ));
    }
    // Compréhension de code long : fichiers « retrouver le bug » fabriqués à partir des
    // solutions de référence (banc : toujours les mêmes ; entraînement : nouveaux chaque jour).
    let mut exercices = exercices;
    {
        let de = |p: Partie| -> Vec<Exercice> {
            exercices
                .iter()
                .filter(|e| e.partie == p)
                .cloned()
                .collect()
        };
        let (b, a) = (de(Partie::Banc), de(Partie::Entrainement));
        let graine_jour = aujourdhui()
            .bytes()
            .fold(7u64, |h, c| h.wrapping_mul(31).wrapping_add(c as u64));
        let t = ev.fichier_fonctions;
        let mut bugs = embryon_evolution::comprehension::generer_bugs(
            &b,
            &python,
            (s.banc_code.unwrap_or(ev.banc_code) / 4).max(2),
            t,
            0xB0C,
        )?;
        bugs.extend(embryon_evolution::comprehension::generer_bugs(
            &a,
            &python,
            (s.exercices.unwrap_or(ev.exercices) / 4).max(2),
            t,
            graine_jour,
        )?);
        if !bugs.is_empty() {
            rapport.noter(format!(
                "Compréhension de code : {} fichiers « retrouver le bug » de {} fonctions fabriqués.",
                bugs.len(),
                t
            ));
        }
        exercices.extend(bugs);
    }
    let banc_tous: Vec<Exercice> = exercices
        .iter()
        .filter(|e| e.partie == Partie::Banc)
        .cloned()
        .collect();
    // Même nombre d'exercices de banc pour chaque langage, tirés à neuf chaque nuit
    // (les mêmes pour toutes les versions mesurées cette nuit). L'examen final (HumanEval,
    // MBPP 11-510…) n'en fait jamais partie.
    let graine_banc = aujourdhui()
        .bytes()
        .fold(0xBA_4Cu64, |h, c| h.wrapping_mul(31).wrapping_add(c as u64));
    let mut banc_code = Vec::new();
    for l in Langage::tous() {
        let du: Vec<Exercice> = banc_tous
            .iter()
            .filter(|e| e.langage == l)
            .cloned()
            .collect();
        banc_code.extend(code::tirage(
            &du,
            s.banc_code.unwrap_or(ev.banc_code),
            graine_banc,
        ));
    }
    let a_apprendre: Vec<Exercice> = exercices
        .iter()
        .filter(|e| e.partie == Partie::Entrainement)
        .cloned()
        .collect();

    let reglages = Reglages {
        rang: ev.rang,
        epoques: ev.epoques,
        ctx: ev.ctx_entrainement,
        ngl: ev.n_gpu_layers,
        ..Reglages::default()
    };
    let regles = Regles {
        marge: ev.marge,
        ..Regles::default()
    };
    let n_ctx = 4096;
    let charger = |chemin: &Path| -> Result<Model<'_>> {
        s.engine.load(
            chemin,
            &LoadOptions {
                n_gpu_layers: ev.n_gpu_layers,
                moe_on_cpu: false,
                ..Default::default()
            },
        )
    };

    // 1. S'exercer au code, trier la journée, noter les rappels : modèle chargé une fois.
    let langages: Vec<Langage> = python
        .langages()
        .into_iter()
        .filter(|l| a_apprendre.iter().any(|e| e.langage == *l))
        .collect();
    let rappels_tous;
    {
        (s.progres)(&format!("Chargement de {nom_base}…"));
        let mut model = charger(&base)?;
        // Expert de code en service pour chaque langage (il s'exerce avec, et progresse).
        let mut adaptateurs: HashMap<Langage, LlamaLoraAdapter> = HashMap::new();
        for l in Langage::tous() {
            if let Some(e) = registre.expert(l.domaine()) {
                if e.statut == Statut::Actif && e.base == nom_base {
                    let v = e.courante().expect("expert actif sans version");
                    adaptateurs.insert(l, charger_lora(&mut model, s.memoire, &v.adaptateur)?);
                }
            }
        }
        {
            let mut gen = Gen {
                model: &model,
                expert: None,
                n_ctx,
            };
            rappels_tous = rappels(&racine, &base, &mut gen, s.progres)?;
        }

        // Les exercices de la séance sont partagés entre les langages.
        let par_langage = s.exercices.unwrap_or(ev.exercices) / langages.len().max(1);
        for &l in &langages {
            let fichier_code = fichier_exemples(&racine, l);
            // Exercices acquis (réussis à chaque essai) : plus rien à y apprendre.
            let fichier_acquis = racine.join(format!("acquis-{}.txt", l.id()));
            let mut deja: HashSet<String> = lire_exemples(&fichier_code)?
                .into_iter()
                .map(|e| e.origine)
                .collect();
            if let Ok(t) = std::fs::read_to_string(&fichier_acquis) {
                deja.extend(t.lines().map(str::to_owned));
            }
            let restants: Vec<Exercice> = a_apprendre
                .iter()
                .filter(|e| e.langage == l && !deja.contains(&e.id))
                .cloned()
                .collect();
            let n = par_langage.min(restants.len());
            if n == 0 || s.arret.load(Ordering::Relaxed) {
                continue;
            }
            let lot = code::echantillon(&restants, n);
            let mut gen = Gen {
                model: &model,
                expert: adaptateurs.get_mut(&l),
                n_ctx,
            };
            let mut nouveaux = Vec::new();
            let mut total = BilanSeance::default();
            for paquet in lot.chunks(10) {
                if s.arret.load(Ordering::Relaxed) || temps_restant() < Duration::from_secs(600) {
                    break;
                }
                let (ex, b) = s_exercer(
                    &mut gen,
                    &python,
                    paquet,
                    &deja,
                    &Pratique::default(),
                    &aujourdhui(),
                    |_, _, _| {},
                )?;
                ajouter_exemples(&fichier_code, &ex)?;
                if !b.acquis_ids.is_empty() {
                    use std::io::Write as _;
                    let mut f = std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(&fichier_acquis)?;
                    for id in &b.acquis_ids {
                        writeln!(f, "{id}")?;
                    }
                }
                total.acquis += b.acquis;
                if !b.echecs_ids.is_empty() {
                    use std::io::Write as _;
                    let mut f = std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(racine.join(format!("echecs-{}.txt", l.id())))?;
                    for id in &b.echecs_ids {
                        writeln!(f, "{id}")?;
                    }
                }
                nouveaux.extend(ex);
                total.tentes += b.tentes;
                total.premier_coup += b.premier_coup;
                total.apres_essais += b.apres_essais;
                total.apres_correction += b.apres_correction;
                total.echecs += b.echecs;
                (s.progres)(&format!(
                    "Exercices de code {} : {} réussis sur {} tentés",
                    l.nom(),
                    total.reussis(),
                    total.tentes
                ));
            }
            rapport.noter(format!(
                "Exercices de code {} : {} tentés, {} réussis du premier coup (dont {} acquis, sans exemple), \
                 {} après plusieurs essais, {} après correction de l'erreur, {} échecs → {} nouveaux exemples vérifiés.",
                l.nom(),
                total.tentes,
                total.premier_coup,
                total.acquis,
                total.apres_essais,
                total.apres_correction,
                total.echecs,
                nouveaux.len()
            ));
        }

        // 2. Trier les avis du jour, et l'expérience des échanges non notés.
        if let Some(mem) = s.memoire {
            let lignes = mem.avis_a_trier()?;
            let experiences = mem.experiences_a_trier()?;
            let mut deduits: Vec<Avis> = Vec::new();
            let (mut lecons, mut neutres, mut deja_notes) = (0usize, 0usize, 0usize);
            if !experiences.is_empty() {
                (s.progres)("Je relis nos échanges du jour pour en tirer de l'expérience…");
                let mut gen = Gen {
                    model: &model,
                    expert: None,
                    n_ctx,
                };
                for (_, date, question, reponse, suite, signal) in &experiences {
                    if s.arret.load(Ordering::Relaxed) {
                        break;
                    }
                    if mem.avis_existe(question, reponse)? {
                        deja_notes += 1;
                        continue;
                    }
                    // Compactage : un échange sans signal dans ses mots n'apprend rien
                    // (ni confirmation ni reprise) ; on ne le relit pas.
                    if *signal == 0 {
                        neutres += 1;
                        continue;
                    }
                    let e = embryon_evolution::experience::Echange {
                        question: question.clone(),
                        reponse: reponse.clone(),
                        suite: vec![suite.clone()],
                        date: date.get(..10).unwrap_or("").to_owned(),
                    };
                    match embryon_evolution::experience::deduire(&mut gen, &e)? {
                        embryon_evolution::experience::Issue::Avis(a) => deduits.push(a),
                        embryon_evolution::experience::Issue::Lecon(l) => {
                            if !tri::contient_secret(&l) {
                                mem.add_memory(MemoryKind::Correction, &l, 3, None, None)?;
                                lecons += 1;
                            }
                        }
                        embryon_evolution::experience::Issue::Rien => {}
                    }
                }
                if !s.arret.load(Ordering::Relaxed) {
                    mem.experiences_triees(&experiences.iter().map(|x| x.0).collect::<Vec<_>>())?;
                }
                rapport.noter(format!(
                    "Expérience du jour : {} échanges non notés ; {} déjà notés par toi, {} sans signal \
                     (non relus), {} jugés d'après ta réaction, {} leçons gardées en mémoire.",
                    experiences.len(),
                    deja_notes,
                    neutres,
                    deduits.len(),
                    lecons
                ));
            }
            if !lignes.is_empty() || !deduits.is_empty() {
                (s.progres)("Je trie ce que tu m'as appris aujourd'hui…");
                let mut avis: Vec<Avis> = lignes
                    .iter()
                    .map(|a| Avis {
                        question: a.question.clone(),
                        reponse: a.reponse.clone(),
                        bon: a.bon,
                        correction: a.correction.clone(),
                        date: a.date.get(..10).unwrap_or("").to_owned(),
                        deduit: false,
                    })
                    .collect();
                avis.extend(deduits);
                let connus: Vec<String> =
                    registre.experts.iter().map(|e| e.domaine.clone()).collect();
                let mut gen = Gen {
                    model: &model,
                    expert: None,
                    n_ctx,
                };
                let t = tri::trier(&mut gen, &avis, &connus, (reglages.ctx as usize) * 3)?;
                for f in &t.faits {
                    mem.add_memory(MemoryKind::Correction, f, 4, None, None)?;
                }
                for e in &t.exemples {
                    mem.add_exemple(&e.domaine, &serde_json::to_string(e)?, &e.date)?;
                }
                mem.avis_tries(&lignes.iter().map(|a| a.id).collect::<Vec<_>>())?;
                rapport.noter(format!(
                    "Tri du jour : {} avis (notés ou déduits) → {} faits rangés en mémoire, {} exemples de savoir-faire, {} écartés.",
                    avis.len(),
                    t.faits.len(),
                    t.exemples.len(),
                    t.ecartes.len()
                ));
                for e in t.ecartes {
                    rapport.noter_prive(format!("écarté : {e}"));
                }
            }
        }
        // 3. Revoir sa charte : proposer un changement tiré des leçons, passé au banc ;
        //    appliqué seulement avec l'accord de Jérémie.
        if let Some(mem) = s.memoire {
            if !s.arret.load(Ordering::Relaxed) {
                let mut gen = Gen {
                    model: &model,
                    expert: None,
                    n_ctx,
                };
                match reviser_charte(&mut gen, mem, &rappels_tous, s.progres) {
                    Ok(Some(l)) => {
                        rapport.noter("Charte relue : le détail est dans le journal du coffre.");
                        rapport.noter_prive(l);
                    }
                    Ok(None) => {}
                    Err(e) => rapport.noter(format!("Révision de la charte : {e:#}")),
                }
            }
        }
        // Sans entraînement : mesure du jour (suivre les progrès d'une nuit à l'autre).
        if s.sans_entrainement {
            let rb: Vec<Exemple> = rappels_tous.iter().step_by(2).cloned().collect();
            for &l in &langages {
                let juge = Juge {
                    domaine: l.domaine(),
                    banc_code: &banc_code,
                    banc_perso: &[],
                    rappels_banc: &rb,
                };
                let avec = adaptateurs.contains_key(&l);
                let mut g = Gen {
                    model: &model,
                    expert: adaptateurs.get_mut(&l),
                    n_ctx,
                };
                let m = mesurer(&mut g, &juge, &python, s.progres, "mesure du jour")?;
                rapport.noter(format!(
                    "Mesure du jour {}{} : code {:.1} % ({} exercices), perte générale {:.3}.",
                    l.nom(),
                    if avec { " (avec son expert)" } else { "" },
                    m.score * 100.0,
                    m.n,
                    m.perte_generale.unwrap_or(0.0)
                ));
            }
        }
        drop(model);
    }

    // 3. Plan des entraînements.
    let (rappels_banc, rappels_appr): (Vec<Exemple>, Vec<Exemple>) = rappels_tous
        .iter()
        .cloned()
        .enumerate()
        .fold((Vec::new(), Vec::new()), |(mut b, mut a), (i, e)| {
            if i % 2 == 0 {
                b.push(e)
            } else {
                a.push(e)
            }
            (b, a)
        });
    let tous = exemples_par_domaine(&racine, s.memoire)?;
    let seuils = Seuils {
        creation: ev.seuil_creation,
        affinage: ev.seuil_affinage,
        exercices: ev.exercices,
        entrainements_max: ev.entrainements_max,
        ..Seuils::default()
    };
    let plan = planifier(
        &registre,
        &nom_base,
        &stocks(&registre, &tous),
        &aujourdhui(),
        &seuils,
    );
    let mut mesures_base: HashMap<String, Mesure> = HashMap::new();

    for action in plan {
        if s.arret.load(Ordering::Relaxed) {
            rapport.noter("Séance interrompue (tu es revenu).");
            break;
        }
        let (domaine, garde, depart, absorbe, motif) = match &action {
            Action::ExercicesCode { .. } | Action::TrierJournee => continue,
            Action::Retirer { expert, motif } => {
                registre.retirer(expert, motif)?;
                if let Some(e) = registre.expert(expert) {
                    for v in &e.historique {
                        let _ = std::fs::remove_file(&v.adaptateur);
                    }
                }
                registre.sauver(&dossier)?;
                rapport.noter(format!("Expert {expert} retiré : {motif}."));
                continue;
            }
            Action::Creer { domaine } => (
                domaine.clone(),
                domaine.clone(),
                None,
                None,
                "création".to_string(),
            ),
            Action::Affiner { expert } => {
                let e = registre.expert(expert).context("expert inconnu")?;
                (
                    e.domaine.clone(),
                    e.id.clone(),
                    e.courante().map(|v| v.adaptateur.clone()),
                    None,
                    "affinage".to_string(),
                )
            }
            Action::Reconstruire { expert } => {
                let e = registre.expert(expert).context("expert inconnu")?;
                (
                    e.domaine.clone(),
                    e.id.clone(),
                    None,
                    None,
                    format!("reconstruction pour {nom_base}"),
                )
            }
            Action::Fusionner { garde, absorbe } => {
                let e = registre.expert(garde).context("expert inconnu")?;
                (
                    e.domaine.clone(),
                    e.id.clone(),
                    None,
                    Some(absorbe.clone()),
                    format!("fusion avec {absorbe}"),
                )
            }
        };
        if s.sans_entrainement {
            rapport.noter(format!(
                "Prévu mais non lancé (--sans-entrainement) : {action:?}"
            ));
            continue;
        }
        if temps_restant() < Duration::from_secs(45 * 60) {
            rapport.noter(format!("Plus assez de temps pour : {action:?}"));
            break;
        }

        // Exemples : ceux du domaine (+ de l'expert absorbé), sans ceux du banc.
        let mut du_domaine: Vec<Exemple> = tous.get(&domaine).cloned().unwrap_or_default();
        if let Some(a) = &absorbe {
            if let Some(d) = registre.expert(a).map(|e| e.domaine.clone()) {
                du_domaine.extend(tous.get(&d).cloned().unwrap_or_default());
            }
        }
        let (banc_perso, appr): (Vec<Exemple>, Vec<Exemple>) =
            if Langage::du_domaine(&domaine).is_some() {
                (Vec::new(), du_domaine)
            } else {
                du_domaine.into_iter().partition(au_banc)
            };
        let appr: Vec<Exemple> = appr
            .into_iter()
            .filter(|e| e.verification.enseigne())
            .collect();
        let depuis = registre
            .expert(&garde)
            .and_then(|e| e.courante())
            .map(|v| v.date.get(..10).unwrap_or("").to_owned());
        let (nouveaux, anciens): (Vec<Exemple>, Vec<Exemple>) = match (&depart, &depuis) {
            (Some(_), Some(j)) => appr.into_iter().partition(|e| e.date.as_str() > j.as_str()),
            _ => (appr, Vec::new()),
        };
        let jeu = composer(
            &nouveaux,
            &anciens,
            &rappels_appr,
            reglages.part_anciens,
            reglages.part_rappel,
            registre.prochain_numero(&garde) as u64,
        );
        let numero = registre.prochain_numero(&garde);
        let mut sortie = dossier.join(format!("{garde}-v{numero}.gguf"));
        // Expert personnel : appris de conversations, ou affiné à partir d'un tel expert.
        let personnel =
            scelles::personnel(&jeu) || depart.as_deref().is_some_and(embryon_memory::est_scelle);
        (s.progres)(&format!(
            "Entraînement de {garde} v{numero} ({motif}, {} exemples)…",
            jeu.len()
        ));
        let entraine = {
            let depart = depart
                .as_deref()
                .map(|p| scelles::ouvrir(s.memoire, p))
                .transpose()?;
            entrainement::entrainer(
                &cfg.finetune_exe(),
                &base,
                &jeu,
                depart.as_ref().map(|f| f.chemin()),
                &sortie,
                &reglages,
            )
        };
        if personnel {
            // Le journal de l'outil peut citer les exemples.
            let _ = std::fs::remove_file(sortie.with_extension("log"));
        }
        let bilan = match entraine {
            Ok(b) => b,
            Err(e) if personnel => {
                rapport.noter(format!(
                    "Entraînement de {garde} v{numero} échoué (détail dans le journal du coffre)."
                ));
                rapport.noter_prive(format!("{garde} v{numero} : {e:#}"));
                let _ = std::fs::remove_file(&sortie);
                continue;
            }
            Err(e) => {
                rapport.noter(format!("Entraînement de {garde} v{numero} échoué : {e:#}"));
                continue;
            }
        };
        if personnel {
            let m = s
                .memoire
                .context("expert personnel entraîné sans le coffre")?;
            sortie = m.sceau()?.sceller_fichier(&sortie)?;
        }
        rapport.noter(format!(
            "{garde} v{numero} entraîné en {:.0} min ({}){}",
            bilan.secondes / 60.0,
            if bilan.vulkan {
                "Vulkan"
            } else {
                "processeur !"
            },
            bilan
                .derniere_perte
                .as_deref()
                .map(|l| format!(", {}", l.trim()))
                .unwrap_or_default()
        ));

        // Banc : modèle de base, version en service, candidat.
        let juge = Juge {
            domaine: &domaine,
            banc_code: &banc_code,
            banc_perso: &banc_perso,
            rappels_banc: &rappels_banc,
        };
        let mut model = charger(&base)?;
        let mut candidat = charger_lora(&mut model, s.memoire, &sortie)?;
        let mut en_service = match (&depart, registre.expert(&garde)) {
            (Some(p), _) => Some(charger_lora(&mut model, s.memoire, p)?),
            (None, Some(e)) if e.base == nom_base && e.statut != Statut::Retire => {
                match e.courante() {
                    Some(v) if v.adaptateur.is_file() => {
                        Some(charger_lora(&mut model, s.memoire, &v.adaptateur)?)
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        let m_base = match mesures_base.get(&domaine).cloned() {
            Some(m) => m,
            None => {
                let mut g = Gen {
                    model: &model,
                    expert: None,
                    n_ctx,
                };
                let m = mesurer(&mut g, &juge, &python, s.progres, "modèle de base")?;
                mesures_base.insert(domaine.clone(), m.clone());
                m
            }
        };
        let m_ref = match en_service.as_mut() {
            Some(a) => {
                let mut g = Gen {
                    model: &model,
                    expert: Some(a),
                    n_ctx,
                };
                mesurer(&mut g, &juge, &python, s.progres, "version en service")?
            }
            None => m_base.clone(),
        };
        let m_cand = {
            let mut g = Gen {
                model: &model,
                expert: Some(&mut candidat),
                n_ctx,
            };
            mesurer(&mut g, &juge, &python, s.progres, "nouvelle version")?
        };
        drop(model);

        let verdict = decider(&m_ref, &m_cand, &m_base, &regles);
        rapport.noter(format!(
            "Banc {domaine} : modèle de base {:.3}, en service {:.3}, nouvelle {:.3} (perte générale {:.3} → {:.3}) → {}",
            m_base.score,
            m_ref.score,
            m_cand.score,
            m_base.perte_generale.unwrap_or(0.0),
            m_cand.perte_generale.unwrap_or(0.0),
            match &verdict {
                Verdict::Garder => "GARDÉE".to_string(),
                Verdict::Rejeter(m) => format!("rejetée ({m})"),
            }
        ));
        match verdict {
            Verdict::Garder => {
                let v = Version {
                    numero,
                    adaptateur: sortie.clone(),
                    score: m_cand.score,
                    score_base: m_base.score,
                    exemples: jeu.len(),
                    date: horodatage(),
                    motif: motif.clone(),
                };
                if registre.expert(&garde).is_some() {
                    if let Some(e) = registre.expert_mut(&garde) {
                        e.base = nom_base.clone();
                    }
                    registre.nouvelle_version(&garde, v)?;
                } else {
                    let mots = if domaine == Langage::Python.domaine() {
                        mots_cles_python()
                    } else if domaine == Langage::Rust.domaine() {
                        [
                            "rust", "cargo", "fn ", "impl ", "trait", "borrow", "lifetime",
                        ]
                        .iter()
                        .map(|m| m.to_string())
                        .collect()
                    } else if let Some(l) = Langage::du_domaine(&domaine) {
                        let mut m: Vec<String> =
                            l.etiquettes().iter().map(|e| e.to_string()).collect();
                        m.push(l.nom().to_lowercase());
                        m.dedup();
                        m
                    } else {
                        domaine.split('-').map(String::from).collect()
                    };
                    registre.creer(
                        Expert {
                            id: garde.clone(),
                            domaine: domaine.clone(),
                            description: format!("Savoir-faire appris : {domaine}"),
                            mots_cles: mots,
                            centre: None,
                            base: nom_base.clone(),
                            statut: Statut::EnSommeil,
                            historique: Vec::new(),
                            utilisations: 0,
                            derniere_utilisation: None,
                        },
                        v,
                    )?;
                }
                if let Some(a) = &absorbe {
                    registre.retirer(a, &format!("fusionné dans {garde}"))?;
                    if let (Some(mem), Some(d)) =
                        (s.memoire, registre.expert(a).map(|e| e.domaine.clone()))
                    {
                        mem.renommer_domaine(&d, &domaine)?;
                    }
                }
            }
            Verdict::Rejeter(m) => {
                registre.noter(format!("{garde} v{numero} rejeté ({motif}) : {m}"));
                let _ = std::fs::remove_file(&sortie);
            }
        }
        registre.sauver(&dossier)?;
    }

    // Second niveau : comparer chaque expert d'E4B au cœur, au même banc.
    let coeur = cfg.model_path(&cfg.core.file);
    if base == cfg.second_niveau()
        && base != coeur
        && coeur.is_file()
        && !s.arret.load(Ordering::Relaxed)
    {
        let a_mesurer: Vec<(String, String, PathBuf)> = registre
            .actifs(&nom_base)
            .filter(|e| {
                registre.delegations.get(&e.domaine).is_none_or(|d| {
                    d.date.as_str() < e.courante().map(|v| v.date.as_str()).unwrap_or("")
                        || d.date.as_str() < jours_avant(7).as_str()
                })
            })
            .filter_map(|e| {
                Some((
                    e.id.clone(),
                    e.domaine.clone(),
                    e.courante()?.adaptateur.clone(),
                ))
            })
            .collect();
        for (id, domaine, adaptateur) in a_mesurer {
            if s.arret.load(Ordering::Relaxed) || temps_restant() < Duration::from_secs(20 * 60) {
                break;
            }
            let banc_perso: Vec<Exemple> = if Langage::du_domaine(&domaine).is_some() {
                Vec::new()
            } else {
                tous.get(&domaine)
                    .map(|v| v.iter().filter(|e| au_banc(e)).cloned().collect())
                    .unwrap_or_default()
            };
            let juge = Juge {
                domaine: &domaine,
                banc_code: &banc_code,
                banc_perso: &banc_perso,
                rappels_banc: &rappels_banc,
            };
            let r: Result<(Mesure, Mesure)> = (|| {
                let m2 = {
                    let mut model = charger(&base)?;
                    let mut a = charger_lora(&mut model, s.memoire, &adaptateur)?;
                    let mut g = Gen {
                        model: &model,
                        expert: Some(&mut a),
                        n_ctx,
                    };
                    mesurer(&mut g, &juge, &python, s.progres, "second niveau")?
                };
                let m1 = {
                    let model = s
                        .engine
                        .load(&coeur, &options_coeur(s.engine, cfg, &coeur))?;
                    let mut model = model;
                    // Le cœur avec son propre expert du domaine, s'il en a un.
                    let reg1 = Registre::charger(&racine).unwrap_or_default();
                    let mut a1 = match reg1
                        .actifs(&nom_fichier(&coeur))
                        .find(|e| e.domaine == domaine)
                        .and_then(|e| e.courante())
                    {
                        Some(v) if v.adaptateur.is_file() => {
                            Some(charger_lora(&mut model, s.memoire, &v.adaptateur)?)
                        }
                        _ => None,
                    };
                    let mut g = Gen {
                        model: &model,
                        expert: a1.as_mut(),
                        n_ctx,
                    };
                    mesurer(&mut g, &juge, &python, s.progres, "cœur")?
                };
                Ok((m1, m2))
            })();
            match r {
                Ok((m1, m2)) => {
                    let d = embryon_evolution::registre::Delegation {
                        expert: id.clone(),
                        score_second: m2.score,
                        score_coeur: m1.score,
                        n: m2.n,
                        date: aujourdhui(),
                    };
                    rapport.noter(format!(
                        "Second niveau {domaine} : E4B + {id} {:.3} contre cœur {:.3} → {}",
                        d.score_second,
                        d.score_coeur,
                        if d.deleguer() {
                            "DÉLÉGUÉ à E4B"
                        } else {
                            "le cœur garde la main"
                        }
                    ));
                    registre.noter(format!(
                        "délégation {domaine} : {:.3} contre {:.3} ({})",
                        d.score_second,
                        d.score_coeur,
                        if d.deleguer() { "E4B" } else { "cœur" }
                    ));
                    registre.delegations.insert(domaine.clone(), d);
                }
                Err(e) => rapport.noter(format!("Comparaison au cœur ({domaine}) : {e:#}")),
            }
        }
    }

    registre.sauver(&dossier)?;
    rapport.noter(format!(
        "Durée : {:.0} min.",
        debut.elapsed().as_secs_f64() / 60.0
    ));
    let actifs: Vec<String> = registre
        .actifs(&nom_base)
        .map(|e| format!("{} ({:+.1} pts)", e.id, e.gain() * 100.0))
        .collect();
    let gardees = rapport
        .lignes
        .iter()
        .filter(|l| l.contains("GARDÉE"))
        .count();
    let solutions = rapport
        .lignes
        .iter()
        .find(|l| l.starts_with("Exercices de code"))
        .cloned()
        .unwrap_or_default();
    rapport.resume = format!(
        "Séance d'évolution : {gardees} nouvelle(s) version(s) d'expert gardée(s). {solutions} Experts actifs : {}.",
        if actifs.is_empty() { "aucun".into() } else { actifs.join(", ") }
    );
    let rapports = dossier.join("rapports");
    std::fs::create_dir_all(&rapports)?;
    let f = rapports.join(format!(
        "seance-{}.md",
        chrono::Local::now().format("%Y-%m-%d_%H-%M")
    ));
    let mut md = String::from("# Séance d'évolution d'Embryon\n\n");
    for l in &rapport.lignes {
        md.push_str(&format!("- {l}\n"));
    }
    std::fs::write(&f, md)?;
    if let Some(mem) = s.memoire {
        let _ = mem.journal_add("evolution", &rapport.resume);
        for l in rapport.prives.drain(..) {
            let _ = mem.journal_add("evolution_detail", &l);
        }
    }
    rapport.fichier = Some(f);
    Ok(rapport)
}
