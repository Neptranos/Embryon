//! L'agent Embryon sur son propre fil d'exécution.
//!
//! L'interface (Tauri) lui envoie des [`Request`] et reçoit des [`Event`] : le
//! moteur llama.cpp, la mémoire et la conversation vivent tous sur ce fil, ce qui
//! évite tout partage de modèles entre fils.

use std::cell::Cell;
use std::collections::{BTreeSet, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use embryon_core::{Config, ModelSpec};
use embryon_evolution::aiguilleur::Aiguilleur;
use embryon_evolution::registre::{aujourdhui, Registre};
use embryon_llm::{
    ChatSession, ContextePlein, Engine, ExpertsRam, ImageInput, LlamaLoraAdapter, LoadOptions,
    Poids, SessionOptions, Vision, COUCHES_MAX,
};
use embryon_memory::{KdfParams, Memory, MemoryItem, MemoryKind, UnlockError, Vault};
use serde::{Deserialize, Serialize};

use crate::contexte::{self, Fil};
use crate::index::{load_embedder_model, prepare_index, sens};
use crate::naissance::Eveil;
use crate::outils::{ToolBox, ToolOutput, MAX_ETAPES};
use crate::{docs, souvenirs};

/// Demandes envoyées à l'agent.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    /// Ouvrir le coffre existant.
    Unlock { password: String },
    /// Créer le coffre (premier lancement).
    Create {
        password: String,
        /// Embryon va naître dans ce coffre (docs/NAISSANCE.md).
        #[serde(default)]
        naissance: bool,
    },
    /// Nouvelle naissance : la vie actuelle est mise de côté, entière, et un coffre neuf
    /// prend sa place avec le même mot de passe.
    NouvelleNaissance {
        password: String,
        /// Une fois le coffre neuf vérifié, effacer les souvenirs de l'ancien pour de bon.
        #[serde(default)]
        oublier: bool,
    },
    /// Mot de passe oublié : code de secours + nouveau mot de passe.
    Recover { code: String, new_password: String },
    /// Message de l'utilisateur, avec éventuellement une image (octets PNG/JPEG…).
    Send {
        text: String,
        #[serde(default, deserialize_with = "crate::octets::lire_option")]
        image: Option<Vec<u8>>,
        /// Numéro choisi par l'appelant, repris par [`Event::Debut`] et [`Event::Answer`].
        #[serde(default)]
        id: u64,
        /// Notes pour cette réponse seulement (humeur, avatar, vision) : ni gardées dans la
        /// conversation, ni apprises.
        #[serde(default)]
        contexte: Option<String>,
    },
    /// Arrêter la réponse en cours (et celles des messages déjà envoyés).
    Stop,
    /// Commencer une nouvelle discussion (les souvenirs restent).
    Reset,
    /// Conversations passées, ou celles qui contiennent ce texte.
    ListConversations {
        #[serde(default)]
        query: Option<String>,
    },
    /// Rouvrir une conversation passée et la continuer.
    OpenConversation { id: i64 },
    /// Effacer une conversation passée (les souvenirs qui en viennent restent).
    DeleteConversation { id: i64 },
    /// Ce qu'Embryon a : documents, tâches de fond, experts, charte.
    ListSavoir,
    /// Retirer un document de la base de savoir.
    DeleteDocument { id: i64 },
    /// Arrêter une tâche de fond.
    AnnulerTache { id: u32 },
    /// Copier le coffre maintenant.
    Sauvegarder,
    /// Lister (ou chercher) les souvenirs.
    ListMemories {
        #[serde(default)]
        query: Option<String>,
    },
    /// Oublier un souvenir.
    Forget { id: i64 },
    /// Retenir un texte.
    Remember { text: String },
    /// Ajouter un document (texte, code, PDF) à la base de savoir.
    AddDocument {
        name: String,
        #[serde(deserialize_with = "crate::octets::lire")]
        bytes: Vec<u8>,
    },
    /// Noter une ligne dans le journal d'activité chiffré (navigation, capteurs…).
    Journal { genre: String, detail: String },
    /// Lire le journal d'activité.
    ListJournal {
        #[serde(default)]
        genre: Option<String>,
    },
    /// Avis de l'utilisateur sur une réponse (👍 / 👎 et correction) : seules les réponses
    /// notées servent à l'évolution autonome.
    Avis {
        question: String,
        reponse: String,
        bon: bool,
        #[serde(default)]
        correction: Option<String>,
    },
    /// Lancer une séance d'évolution tout de suite (sinon : seule, la nuit).
    Evoluer,
    /// Lire une valeur réservée du coffre (empreinte vocale…). Jamais envoyé par l'interface web.
    #[serde(skip_deserializing)]
    Meta { key: String },
    /// Écrire une valeur réservée du coffre (habitudes de Jérémie pour l'humeur…).
    /// Jamais envoyé par l'interface web.
    #[serde(skip_deserializing)]
    SetMeta { key: String, value: String },
    /// Ce qu'elle vient de percevoir (un bruit autour de Jérémie…) : pris en compte par son
    /// état d'esprit, qui choisit d'y réagir ou non. Jamais envoyé par l'interface web.
    #[serde(skip_deserializing)]
    Facteur {
        source: String,
        texte: String,
        valable_min: i64,
        evenement: bool,
    },
    /// Coup d'œil de l'avatar : l'écran (JPEG) et la consigne, lus dans une session à
    /// part (la conversation n'en garde rien). Jamais envoyé par l'interface web.
    #[serde(skip_deserializing)]
    CoupDOeil { image: Vec<u8>, consigne: String },
    /// Ce que Jérémie a dit ou écrit jusqu'ici d'un message qu'il n'a pas fini : lu
    /// d'avance, et Embryon peut intervenir ([`Event::Intervention`]). Vide : abandonné.
    Brouillon {
        texte: String,
        #[serde(default)]
        voix: bool,
    },
    /// Fermer : relire la conversation, puis arrêter.
    Quit,
}

/// Un expert appris, pour l'affichage.
#[derive(Debug, Clone, Serialize)]
pub struct ExpertInfo {
    pub id: String,
    pub domaine: String,
    pub versions: usize,
    pub utilisations: u64,
}

/// Événements émis par l'agent.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// État initial : un coffre existe-t-il ?
    Status { vault_exists: bool },
    /// Coffre ouvert. `recovery_code` n'est présent qu'à la création.
    Unlocked {
        recovery_code: Option<String>,
        memories: i64,
    },
    /// Étape en cours (chargement…).
    Progress { message: String },
    /// Prêt à discuter.
    Ready {
        model: String,
        vision: bool,
        embeddings: bool,
    },
    /// Où en est sa naissance (rien pour un coffre d'avant).
    Naissance { phase: embryon_naissance::Phase },
    /// Embryon commence à répondre au message de ce numéro. Suivi de [`Event::Answer`] ou
    /// d'[`Event::Echec`].
    Debut { id: u64 },
    /// Embryon va parler d'elle-même, à la suite d'un travail terminé : même déroulé que
    /// [`Event::Debut`], sans message de Jérémie.
    Suite { id: u64 },
    /// Embryon réfléchit avant de répondre (sa réflexion n'est pas montrée).
    Reflexion,
    /// Morceau de réponse.
    Token { text: String },
    /// Réponse terminée.
    Answer {
        text: String,
        /// Tokens du nouveau message. Bien plus : toute la conversation a été relue.
        prompt_tokens: usize,
        prompt_tps: f64,
        gen_tps: f64,
        ctx_used: usize,
        ctx_max: u32,
        memories_used: usize,
        extracts_used: usize,
        /// Message de l'utilisateur auquel répond cette réponse (pour l'avis 👍 / 👎).
        question: String,
        /// Expert (adaptateur LoRA) choisi par l'aiguilleur, s'il y en a un.
        expert: Option<String>,
        /// Numéro du message.
        id: u64,
        /// Arrêtée par l'utilisateur : le texte est incomplet.
        interrompue: bool,
    },
    /// Pas de réponse au message de ce numéro.
    Echec { id: u64, message: String },
    /// Liste de souvenirs.
    Memories { items: Vec<MemoryItem> },
    /// Conversations passées, la plus récente d'abord.
    Conversations {
        items: Vec<embryon_memory::ConversationInfo>,
        /// Celle qui est ouverte.
        courante: i64,
    },
    /// Une conversation rouverte, avec ses messages.
    Conversation {
        id: i64,
        messages: Vec<embryon_memory::StoredMessage>,
        /// Éléments posés dans la discussion, à leur place.
        elements: Vec<crate::contexte::Pose>,
    },
    /// Réponse à [`Request::ListSavoir`].
    Savoir {
        documents: Vec<embryon_memory::DocumentInfo>,
        taches: Vec<embryon_evolution::taches::Tache>,
        experts: Vec<ExpertInfo>,
        charte: String,
    },
    /// Embryon utilise un outil.
    ToolCall {
        name: String,
        args: serde_json::Value,
    },
    /// Outil terminé.
    ToolDone {
        name: String,
        ok: bool,
        resume: String,
    },
    /// Journal d'activité.
    Journal {
        items: Vec<embryon_memory::JournalLine>,
    },
    /// Valeur réservée du coffre (réponse à `Request::Meta`, à ne pas transmettre à l'interface web).
    Meta { key: String, value: Option<String> },
    /// Réponse à un coup d'œil de l'avatar (à ne pas transmettre à la page telle quelle).
    CoupDOeil { reponse: String },
    /// Son humeur de fond, pour l'avatar : valence (-1 à 1) et énergie (0 à 1). `None` : rien
    /// de choisi.
    Humeur { fond: Option<(f32, f32)> },
    /// Embryon intervient avant la fin d'un message ; `voix` : à dire, il parle encore.
    Intervention { texte: String, voix: bool },
    /// Information à afficher.
    Info { message: String },
    /// Erreur (l'agent continue).
    Error { message: String },
    /// Agent arrêté ; souvenirs retenus de la conversation.
    Closed { retained: Vec<String> },
}

/// Les signaux qui passent avant la file des demandes : les messages de Jérémie ont
/// toujours la priorité sur le travail de fond.
#[derive(Default)]
struct Signaux {
    /// Arrête au plus tôt le travail de fond (tâche, relecture, évolution).
    arret: Arc<AtomicBool>,
    /// Arrête la réponse en cours.
    stop: Arc<AtomicBool>,
    /// Demandes de l'utilisateur envoyées, puis reçues par l'agent.
    envoyees: AtomicU64,
    recues: AtomicU64,
    /// « Stop » vaut pour toutes les demandes envoyées jusqu'à celle-ci.
    stop_jusqua: AtomicU64,
    /// Débuts de message envoyés et reçus : seul le dernier vaut d'être lu.
    brouillons: AtomicU64,
    brouillons_recus: AtomicU64,
}

impl Signaux {
    /// Demande de l'utilisateur, à servir avant tout travail de fond ?
    fn prioritaire(req: &Request) -> bool {
        !matches!(
            req,
            Request::Stop
                | Request::Evoluer
                | Request::Journal { .. }
                | Request::Meta { .. }
                | Request::SetMeta { .. }
                | Request::Facteur { .. }
                | Request::CoupDOeil { .. }
                | Request::Brouillon { .. }
        )
    }

    /// Avant la mise en file.
    fn envoi(&self, req: &Request) {
        if matches!(req, Request::Brouillon { .. }) {
            self.brouillons.fetch_add(1, Ordering::SeqCst);
        }
        if Self::prioritaire(req) {
            self.envoyees.fetch_add(1, Ordering::SeqCst);
            self.arret.store(true, Ordering::SeqCst);
        }
        if matches!(req, Request::Stop | Request::Quit) {
            self.stop_jusqua
                .store(self.envoyees.load(Ordering::SeqCst), Ordering::SeqCst);
            self.stop.store(true, Ordering::SeqCst);
        }
    }

    /// À la réception. Rend vrai si cette demande a déjà été annulée par un « Stop », ou
    /// remplacée par un début de message plus complet.
    fn recue(&self, req: &Request) -> bool {
        if matches!(req, Request::Brouillon { .. }) {
            let n = self.brouillons_recus.fetch_add(1, Ordering::SeqCst) + 1;
            return n < self.brouillons.load(Ordering::SeqCst);
        }
        if !Self::prioritaire(req) {
            return false;
        }
        let n = self.recues.fetch_add(1, Ordering::SeqCst) + 1;
        // Dans cet ordre : un « Stop » envoyé entre les deux n'est pas perdu.
        self.stop.store(false, Ordering::SeqCst);
        n <= self.stop_jusqua.load(Ordering::SeqCst)
    }

    /// Une demande de l'utilisateur attend-elle ?
    fn en_attente(&self) -> bool {
        self.envoyees.load(Ordering::SeqCst) > self.recues.load(Ordering::SeqCst)
    }

    /// Avant un travail de fond : faux si l'utilisateur attend (ne pas commencer).
    fn debut_fond(&self) -> bool {
        self.arret.store(false, Ordering::SeqCst);
        if self.en_attente() {
            self.arret.store(true, Ordering::SeqCst);
            return false;
        }
        // Un « Stop » arrivé après la dernière réponse ne vise pas ce travail.
        self.stop.store(false, Ordering::SeqCst);
        true
    }
}

/// Poignée pour parler à l'agent.
#[derive(Clone)]
pub struct AgentHandle {
    tx: Sender<Request>,
    signaux: Arc<Signaux>,
}

impl AgentHandle {
    /// Envoie une demande (ignorée si l'agent est arrêté).
    pub fn send(&self, req: Request) {
        self.signaux.envoi(&req);
        let _ = self.tx.send(req);
    }
}

/// Démarre l'agent. `emit` est appelé depuis le fil de l'agent pour chaque événement.
pub fn spawn(cfg: Config, use_reflex: bool, emit: impl Fn(Event) + Send + 'static) -> AgentHandle {
    spawn_with_tools(cfg, use_reflex, None, emit)
}

/// Comme [`spawn`], avec des outils (perception, navigateur…).
pub fn spawn_with_tools(
    cfg: Config,
    use_reflex: bool,
    tools: Option<Box<dyn ToolBox>>,
    emit: impl Fn(Event) + Send + 'static,
) -> AgentHandle {
    let (tx, rx) = channel();
    let signaux = Arc::new(Signaux::default());
    let s = Arc::clone(&signaux);
    std::thread::Builder::new()
        .name("embryon-agent".into())
        .spawn(move || {
            if let Err(e) = run(&cfg, use_reflex, tools, &rx, &s, &emit) {
                emit(Event::Error {
                    message: format!("{e:#}"),
                });
                emit(Event::Closed {
                    retained: Vec::new(),
                });
            }
        })
        .expect("création du fil de l'agent");
    AgentHandle { tx, signaux }
}

fn unlock_loop(
    cfg: &Config,
    rx: &Receiver<Request>,
    signaux: &Signaux,
    emit: &dyn Fn(Event),
) -> Option<Memory> {
    let dir = cfg.vault_dir();
    emit(Event::Status {
        vault_exists: Vault::exists(&dir),
    });
    while let Ok(req) = rx.recv() {
        signaux.recue(&req);
        let result: Result<(Memory, Option<String>)> = match req {
            Request::Unlock { password } => match Vault::open(&dir, &password) {
                Ok(v) => Memory::open(&v).map(|m| (m, None)),
                Err(UnlockError::WrongSecret) => Err(anyhow::anyhow!("mot de passe incorrect")),
                Err(e) => Err(e.into()),
            },
            Request::Create {
                password,
                naissance,
            } => crate::naissance::creer_coffre(&dir, &password, naissance),
            Request::NouvelleNaissance { password, oublier } => {
                crate::naissance::renaitre(cfg, &password, oublier, &|message| {
                    emit(Event::Info { message })
                })
            }
            Request::Recover { code, new_password } => Vault::open_with_recovery(&dir, &code)
                .map_err(anyhow::Error::from)
                .and_then(|mut v| {
                    v.change_password(&new_password, KdfParams::default())?;
                    Memory::open(&v).map(|m| (m, None))
                }),
            Request::Quit => return None,
            Request::Journal { .. }
            | Request::Facteur { .. }
            | Request::CoupDOeil { .. }
            | Request::Brouillon { .. }
            | Request::Stop => continue,
            _ => Err(anyhow::anyhow!("le coffre est verrouillé")),
        };
        match result {
            Ok((memory, recovery_code)) => {
                emit(Event::Unlocked {
                    recovery_code,
                    memories: memory.count_memories().unwrap_or(0),
                });
                return Some(memory);
            }
            Err(e) => emit(Event::Error {
                message: format!("{e:#}"),
            }),
        }
    }
    None
}

/// Place sur la carte : tout le cœur dessus si possible, sinon quelques couches d'experts en
/// RAM (`min` au moins). Choisi de nouveau à chaque chargement.
fn placer_couches(engine: &Engine, chemin: &Path, spec: &ModelSpec, min: u32) -> u32 {
    spec.moe_couches_ram.unwrap_or_else(|| {
        Poids::lire(chemin)
            .unwrap_or_default()
            .couches_en_ram(engine.gpu_free_memory(), embryon_llm::ram_libre())
            .max(min)
    })
}

/// Charge un modèle, en réessayant : juste après une création d'image ou une séance, la
/// carte graphique peut mettre quelques secondes à rendre sa mémoire.
fn charger_modele<'e>(
    engine: &'e Engine,
    chemin: &Path,
    spec: &ModelSpec,
    couches_ram: u32,
) -> Result<embryon_llm::Model<'e>> {
    let mut essai = 0;
    loop {
        essai += 1;
        match engine.load(
            chemin,
            &LoadOptions {
                experts_ram: if spec.moe_on_cpu {
                    ExpertsRam::Toutes
                } else {
                    ExpertsRam::Couches(couches_ram)
                },
                ..crate::options_chargement(spec)
            },
        ) {
            Ok(m) => return Ok(m),
            Err(e) if essai >= 3 || !chemin.is_file() => return Err(e),
            Err(e) => {
                tracing::warn!("chargement du modèle, essai {essai} : {e:#}");
                std::thread::sleep(Duration::from_secs(2 * essai));
            }
        }
    }
}

// Place réelle, telle que Windows la compte (voir `embryon_core::carte`).

/// Place libre qu'il faut sur la carte pour brancher l'assistant : il prend ~400 Mo (30/12), et
/// il doit en rester plus que `PLACE_IMAGE`, sinon il serait débranché aussitôt.
const PLACE_ASSISTANT: usize = 1_500 << 20;
/// En dessous, l'assistant est rendu : une pointe (calculs, autres programmes) de 400 Mo
/// remplirait presque la carte.
const PLACE_JUSTE: usize = 850 << 20;
/// Avant de charger le lecteur d'images : ~200 Mo de plus sur la carte, même quand il travaille
/// sur le processeur (30/12).
const PLACE_IMAGE: usize = 1_050 << 20;
/// Pour un palier de contexte en plus, en restant loin de `PLACE_SERREE`.
const PLACE_CONTEXTE: usize = 950 << 20;
/// En dessous, il faut rendre de la place : le contexte d'abord, s'il suffit. Un autre programme
/// prend parfois 200 Mo d'un coup (30/12), et une carte pleine fait tomber le pilote.
const PLACE_SERREE: usize = 750 << 20;
/// Après une réponse, on n'attend pas deux minutes de calme en dessous de cette place.
const PLACE_URGENTE: usize = 700 << 20;
/// Place à retrouver quand des experts partent en mémoire vive : de quoi rouvrir tout le
/// contexte et rester loin de `PLACE_SERREE`.
const PLACE_VOULUE: usize = 1_300 << 20;
/// Ce que rend un palier de contexte (90 Mo mesurés de 32K à 24K, le 30/12).
const GAIN_PALIER: usize = 90 << 20;
/// Minutes de suite où la place doit être là avant de la reprendre.
const MINUTES_ASSISTANT: u32 = 3;
const MINUTES_REPRISE: u32 = 10;

/// Tailles du contexte, d'un palier à l'autre : rien n'est coupé en deux d'un coup.
const PALIERS: [u32; 4] = [8_192, 16_384, 24_576, 32_768];

/// Taille du contexte selon la place libre du moment (`None` : garder celle-ci). `pleine` et
/// `aise` : minutes de suite passées avec trop peu, ou assez de place.
fn contexte_adapte(n: u32, libre: usize, pleine: u32, aise: u32) -> Option<u32> {
    if libre < PLACE_SERREE && pleine >= 2 {
        if !paliers_suffisent(n, libre) {
            return None;
        }
        PALIERS.into_iter().rev().find(|p| *p < n)
    } else if (8_192..32_768).contains(&n) && libre >= PLACE_CONTEXTE && aise >= MINUTES_REPRISE {
        PALIERS.into_iter().find(|p| *p > n)
    } else {
        None
    }
}

/// Couches d'experts à laisser en mémoire vive pour rendre `manque` octets de plus à la carte.
fn couches_pour(poids: &Poids, deja: u32, manque: usize) -> u32 {
    let avant = poids.experts_des_couches(deja);
    (deja + 1..COUCHES_MAX)
        .find(|n| poids.experts_des_couches(*n) - avant >= manque)
        .unwrap_or(COUCHES_MAX)
}

/// Raccourcir le contexte rendrait-il assez de place ? Sinon, le couper ne servirait à rien : des
/// experts vont en mémoire vive, ce qui rend bien plus de place, mais ralentit l'écriture.
fn paliers_suffisent(n: u32, libre: usize) -> bool {
    let restants = PALIERS.into_iter().filter(|p| *p < n).count();
    libre + restants * GAIN_PALIER >= PLACE_SERREE
}

/// Le contexte passe avant l'assistant : celui-ci attend que la discussion ait toute sa place.
fn contexte_entier(regle: u32, n: u32) -> bool {
    regle > 0 || n >= 32_768
}

/// Branche le petit modèle qui fait écrire plus vite, s'il est là et si la carte a la place.
fn brancher_assistant<'m>(
    engine: &'m Engine,
    cfg: &Config,
    spec: &ModelSpec,
    session: &mut ChatSession<'m>,
) {
    let Some(chemin) = spec.assistant.as_ref().map(|a| cfg.model_path(a)) else {
        return;
    };
    let place = engine
        .gpu_free_memory()
        .is_none_or(|l| l >= PLACE_ASSISTANT);
    if session.acceleree() || !place || !chemin.is_file() {
        return;
    }
    let options = LoadOptions {
        n_gpu_layers: spec.n_gpu_layers,
        ..LoadOptions::default()
    };
    match engine
        .load(&chemin, &options)
        .and_then(|a| session.accelerer(a))
    {
        Ok(()) => tracing::info!("assistant branché : écriture plus rapide"),
        Err(e) => tracing::warn!("assistant non branché : {e:#}"),
    }
}

/// Reste-t-il assez de mémoire vive pour le second niveau, sans gêner le reste du PC ?
fn place_pour_second(chemin: &Path) -> bool {
    let besoin = Poids::lire(chemin).map_or(0, |p| p.ram_sur_processeur()) + (1 << 30);
    let libre = embryon_llm::ram_libre();
    let ok = libre.is_none_or(|l| l as u64 >= besoin);
    if !ok {
        tracing::info!("second niveau : {libre:?} octets libres, il en faut {besoin}");
    }
    ok
}

/// Ouvre la session, avec un contexte plus petit si la carte n'a pas la place.
fn ouvrir_session<'m>(
    model: &'m embryon_llm::Model<'_>,
    n_ctx: &mut u32,
) -> Result<ChatSession<'m>> {
    loop {
        let opts = SessionOptions {
            n_ctx: *n_ctx,
            ..SessionOptions::default()
        };
        match model.chat(&opts, "", 1.0) {
            Ok(s) => return Ok(s),
            Err(e) if *n_ctx <= 4096 => return Err(e),
            Err(e) => {
                tracing::warn!("contexte de {n_ctx} tokens impossible : {e:#}");
                *n_ctx /= 2;
            }
        }
    }
}

/// La discussion en cours : le fil en clair, les outils chargés, et de quoi remettre
/// le contexte du modèle dans cet état.
struct Discussion {
    cfg: Config,
    charte: String,
    /// L'ordinateur où elle vit, en une ligne.
    ordinateur: String,
    reflexion: usize,
    fil: Fil,
    groupes: BTreeSet<&'static str>,
    /// Éléments posés pendant la réponse en cours, à ranger avec la conversation.
    poses: Vec<serde_json::Value>,
    /// Coffre né d'une naissance : ce qu'elle y sait d'elle-même et de l'utilisateur.
    eveil: Option<Eveil>,
    /// Elle parle d'elle-même (création finie) : n'avoir rien à ajouter est permis.
    silence_permis: bool,
    /// Levé quand Jérémie écrit pendant ce qu'elle fait d'elle-même : elle s'arrête là.
    ceder: Option<Arc<AtomicBool>>,
}

/// Copie du coffre, si la dernière date de plus de 20 h, et deuxième copie sur un autre
/// disque si elle est réglée. Un échec n'empêche pas de discuter.
fn sauvegarder(cfg: &Config, memory: &Memory, emit: &dyn Fn(Event)) {
    if let Err(e) =
        memory.sauvegarder_et_copier(&cfg.vault_dir(), cfg.memory.copie_sauvegardes.as_deref())
    {
        tracing::warn!("sauvegarde du coffre : {e:#}");
        emit(Event::Info {
            message: format!("Je n'ai pas pu sauvegarder mon coffre : {e:#}"),
        });
    }
}

/// Ouvre une application comme Jérémie l'a accepté, et le lui dit.
fn ouvrir_par_habitude(
    tools: &mut dyn ToolBox,
    application: &str,
    pourquoi: &str,
    emit: &dyn Fn(Event),
) {
    let mut args = serde_json::Map::new();
    args.insert("action".into(), "lancer".into());
    args.insert("application".into(), application.into());
    let out = tools.call(&embryon_llm::ToolCall {
        name: "agir_application".into(),
        args,
    });
    emit(Event::Info {
        message: if out.ok {
            format!("J'ai ouvert {application} : {pourquoi}.")
        } else {
            format!(
                "Je voulais ouvrir {application}, sans succès : {}",
                out.resume
            )
        },
    });
}

/// Lit l'invite d'avance ; en cas d'échec, elle sera lue avec le prochain message.
fn prechauffer(session: &mut ChatSession<'_>) {
    if let Err(e) = session.prechauffer() {
        tracing::warn!("invite non lue d'avance : {e:#}");
        session.reset();
    }
}

/// Limite d'une réponse, en tokens (la place restante limite aussi).
pub const REPONSE_MAX: usize = 8192;
/// Nombre de fois où elle continue seule une réponse coupée.
const SUITES_MAX: usize = 2;

impl Discussion {
    fn systeme(&self, tools: Option<&dyn ToolBox>) -> String {
        if let Some(naissance) = self.eveil.as_ref().and_then(Eveil::invite) {
            return naissance.to_owned();
        }
        let mut s = format!(
            "{}\n\nTu tournes sur l'ordinateur de Jérémie : {}. S'il demande où tu tournes ou \
             avec quel matériel, dis-le précisément.",
            self.charte, self.ordinateur
        );
        if let Some(t) = tools {
            s.push_str("\n\n");
            s.push_str(&t.consignes());
            for g in &self.groupes {
                let c = t.consignes_groupe(g);
                if !c.is_empty() {
                    s.push('\n');
                    s.push_str(&c);
                }
            }
        }
        if let Some(e) = &self.eveil {
            s = e.consigne(&s);
        }
        s
    }

    /// La charte, ou ce qui en tient lieu pendant la naissance.
    fn charte(&self) -> String {
        match &self.eveil {
            Some(e) => e.charte(&self.charte),
            None => self.charte.clone(),
        }
    }

    /// Une note du programme, avec le prénom tel qu'elle le connaît.
    fn consigne(&self, texte: &str) -> String {
        match &self.eveil {
            Some(e) => e.consigne(texte),
            None => texte.to_owned(),
        }
    }

    fn outils(&self, tools: Option<&dyn ToolBox>) -> Vec<embryon_llm::ToolSpec> {
        let Some(t) = tools else { return Vec::new() };
        let mut tous = t.specs();
        tous.extend(crate::outils_agent::specs());
        let v = contexte::outils_declares(&tous, &self.groupes);
        match &self.eveil {
            Some(e) => e.outils(v),
            None => v,
        }
    }

    /// Charge un groupe d'outils sans relire la conversation (une dizaine de secondes) : ils
    /// sont annoncés avec le prochain message.
    fn ajouter_groupe(
        &mut self,
        session: &mut ChatSession<'_>,
        tools: Option<&dyn ToolBox>,
        nom: &'static str,
    ) {
        let (Some(t), true) = (tools, self.groupes.insert(nom)) else {
            return;
        };
        let mut tous = t.specs();
        tous.extend(crate::outils_agent::specs());
        let mut nouveaux = contexte::outils_du_groupe(&tous, nom);
        if let Some(e) = &self.eveil {
            nouveaux = e.adapter(nouveaux);
        }
        session.ajouter_outils(
            &self.consigne(&format!(
                "Nouveaux outils, à ta disposition dès maintenant.\n{}",
                t.consignes_groupe(nom)
            )),
            &nouveaux,
        );
    }

    /// Prépare une session dont l'état va être restauré (rien n'est rejoué).
    fn declarer(&self, session: &mut ChatSession<'_>, tools: Option<&dyn ToolBox>) {
        session.preparer(
            &self.systeme(tools),
            &self.outils(tools),
            Vec::new(),
            self.reflexion,
        );
    }

    /// Remet le contexte à neuf : invite, outils, résumé du début si le fil est trop
    /// long, puis les derniers échanges mot pour mot.
    fn reconstruire(
        &mut self,
        session: &mut ChatSession<'_>,
        tools: Option<&dyn ToolBox>,
        emit: &dyn Fn(Event),
    ) {
        // Relire coûte cher (de 1 170 tokens/s au début à 130 vers 32 000) : on borne.
        let budget = (session.n_ctx() / 4).min(6144);
        let n = self.fil.a_resumer(budget, &|t| session.compter(t));
        if n > 0 {
            emit(Event::Progress {
                message: "Je résume le début de notre conversation…".into(),
            });
            let place = (session.n_ctx() / 2).min(8192);
            let texte = self.fil.a_lire(n, place, &|t| session.compter(t));
            session.preparer(contexte::SYSTEME_RESUME, &[], Vec::new(), 0);
            let resume = match session.ask(&texte, 500, |_| {}) {
                Ok((r, stats)) if !stats.interrompue => r,
                Ok(_) => String::new(),
                Err(e) => {
                    tracing::warn!("résumé de la conversation : {e:#}");
                    String::new()
                }
            };
            let max = (session.n_ctx() / 12).clamp(64, 1024);
            self.fil.resumer(n, &resume, max, &|t| session.compter(t));
        }
        let amorce = self.fil.amorce(budget, &|t| session.compter(t));
        session.preparer(
            &self.systeme(tools),
            &self.outils(tools),
            amorce,
            self.reflexion,
        );
    }

    /// Suite d'une réponse coupée en plein texte : dans le même contexte s'il reste de la
    /// place, sinon dans un contexte résumé où ce début est repris au mot près.
    fn suite_de(
        &mut self,
        session: &mut ChatSession<'_>,
        prompt: &str,
        acquis: &[String],
        texte: &str,
        tools: &Option<Box<dyn ToolBox>>,
        emit: &dyn Fn(Event),
    ) -> Result<(String, embryon_llm::GenStats)> {
        let on_token = |piece: &str| {
            emit(Event::Token {
                text: piece.to_owned(),
            })
        };
        if let Some(r) = session.poursuivre(REPONSE_MAX, on_token)? {
            return Ok(r);
        }
        self.reconstruire(session, tools.as_deref(), emit);
        let demande = if acquis.is_empty() {
            prompt.to_owned()
        } else {
            reprise(prompt, acquis)
        };
        let max = session.n_ctx() / 4;
        let demande = contexte::couper(&demande, max, &|t| session.compter(t));
        let debut = fin_de(texte, max, &|t| session.compter(t));
        session.continuer(&demande, debut, REPONSE_MAX, on_token)
    }

    /// Répond à un message : appels d'outils compris, et sans jamais buter sur un
    /// contexte plein (il est alors résumé, et la demande reprise où elle en était).
    #[allow(clippy::too_many_arguments)]
    fn repondre(
        &mut self,
        session: &mut ChatSession<'_>,
        vision: &mut Option<Vision>,
        charger_vision: &dyn Fn(&mut Option<Vision>) -> Result<()>,
        tools: &mut Option<Box<dyn ToolBox>>,
        memory: &Memory,
        prompt: &str,
        image: Option<&[u8]>,
        emit: &dyn Fn(Event),
    ) -> Result<(String, embryon_llm::GenStats)> {
        let debut = Instant::now();
        let premier = Cell::new(None);
        let on_token = |piece: &str| {
            if premier.get().is_none() && !piece.trim().is_empty() {
                premier.set(Some(debut.elapsed()));
            }
            emit(Event::Token {
                text: piece.to_owned(),
            })
        };
        if let Some(t) = tools.as_mut() {
            t.debut_reponse();
        }
        let _duree = Duree {
            debut,
            premier: &premier,
        };
        let mut answer = String::new();
        let mut etapes = 0;
        let mut reprises = 0;
        let mut appels_coupes = 0;
        let mut relancee = false;
        let mut vide = false;
        let mut suites = 0;
        // Un travail se poursuivra vraiment après la réponse (création, tâche de fond).
        let mut suite_prevue = false;
        // Ce que les outils ont déjà donné, pour une reprise en contexte neuf.
        let mut acquis: Vec<String> = Vec::new();
        // Appels ratés depuis la dernière réussite : les refaire à l'identique ne sert à rien.
        let mut rates: Vec<(String, serde_json::Map<String, serde_json::Value>)> = Vec::new();
        // Dernier appel réussi, son résultat, et combien de fois de suite il n'a rien changé.
        let mut pareil: Option<(embryon_llm::ToolCall, serde_json::Value, usize)> = None;
        // Ce qu'elle a déjà perçu pour cette réponse : regarder encore n'apprend rien de plus.
        let mut percus: Vec<embryon_llm::ToolCall> = Vec::new();
        // Trop d'étapes : elle a reçu l'ordre de répondre, plus aucun outil ne part.
        let mut conclure = false;
        let mut images: Vec<Vec<u8>> = image.map(<[u8]>::to_vec).into_iter().collect();
        let mut message = prompt.to_owned();
        // `message` est une note de suivi : seule, elle ne dit pas ce que Jérémie demande.
        let mut note = false;
        'demande: loop {
            session.attendre_reponse(self.silence_permis, !answer.trim().is_empty());
            // ---------------------------------------------------- poser la demande
            let entrees: Vec<ImageInput<'_>> =
                images.iter().map(|b| ImageInput::Bytes(b)).collect();
            let r = if entrees.is_empty() {
                session.ask(&message, REPONSE_MAX, on_token)
            } else {
                if vision.is_none() {
                    session.faire_place(PLACE_IMAGE);
                }
                charger_vision(vision)?;
                session.ask_with_images(
                    vision.as_mut().expect("chargé juste avant"),
                    &entrees,
                    &message,
                    REPONSE_MAX,
                    on_token,
                )
            };
            let (mut texte, mut stats) = match r {
                Ok(r) => r,
                Err(e) if e.is::<ContextePlein>() && reprises < 3 => {
                    reprises += 1;
                    if std::mem::take(&mut note) {
                        // La demande n'était que dans le contexte qu'on va vider.
                        message = format!("{}\n\n{message}", reprise(prompt, &acquis));
                        images = image.map(<[u8]>::to_vec).into_iter().collect();
                    }
                    let max = session.n_ctx() / 3;
                    message = contexte::couper(&message, max, &|t| session.compter(t));
                    self.reconstruire(session, tools.as_deref(), emit);
                    continue;
                }
                Err(e) => return Err(e),
            };
            ajouter(&mut answer, &texte);

            // ---------------------------------------------------- outils demandés
            loop {
                if stats.interrompue {
                    return Ok((answer, stats));
                }
                if stats.appel_coupe && appels_coupes < 2 {
                    // L'appel trop long est perdu : le lui dire, plutôt que d'échouer en silence.
                    appels_coupes += 1;
                    note = true;
                    images.clear();
                    message = "[Note du système : ton appel d'outil était trop long et a été \
                               coupé, rien n'a été exécuté. Recommence en plusieurs appels plus \
                               courts, par exemple un fichier à la fois.]"
                        .into();
                    continue 'demande;
                }
                // Coupée en plein texte : elle continue seule, au mot près.
                if stats.tronquee
                    && !stats.appel_coupe
                    && !texte.is_empty()
                    && suites < SUITES_MAX
                    && !radote(&texte)
                    && !peu_de_neuf(&texte)
                {
                    suites += 1;
                    let suite = match self.suite_de(session, prompt, &acquis, &texte, tools, emit) {
                        Ok(r) => r,
                        // Ce qui est écrit reste écrit.
                        Err(e) => {
                            tracing::warn!("suite de la réponse : {e:#}");
                            return Ok((answer, stats));
                        }
                    };
                    answer.push_str(&suite.0);
                    texte.push_str(&suite.0);
                    stats = suite.1;
                    continue;
                }
                let Some(call) = session.take_tool_call() else {
                    // Jérémie ne doit jamais recevoir une réponse vide.
                    if answer.trim().is_empty() && !self.silence_permis {
                        tracing::warn!(
                            "réponse vide : {} tokens écrits, dont {} de réflexion ; {} octets \
                             effacés ; coupée : {}",
                            stats.gen_tokens,
                            stats.pensees,
                            stats.efface,
                            stats.tronquee
                        );
                        if !vide {
                            vide = true;
                            note = true;
                            images.clear();
                            session.set_direct(true);
                            message = self.consigne(
                                "[Note du système, pas écrite par Jérémie : ta réponse était \
                                 vide, il n'a rien reçu. Réponds-lui maintenant, directement, \
                                 avec ce que tu sais déjà.]",
                            );
                            continue 'demande;
                        }
                        answer = reponse_de_secours(&acquis);
                        on_token(&answer);
                        return Ok((answer, stats));
                    }
                    // « Je m'en occupe, je te dirai » : sans outil appelé, rien ne se passera.
                    if tools.is_some() && !relancee && !suite_prevue && contexte::promesse(&texte) {
                        relancee = true;
                        note = true;
                        images.clear();
                        message = self.consigne(
                            "[Note du système, pas écrite par Jérémie : tu viens \
                                   d'annoncer une action sans la faire, et tu ne pourras pas y \
                                   revenir seule. Fais-la maintenant avec l'outil qui convient, \
                                   ou dis franchement ce qui t'en empêche. Ne répète pas ce que \
                                   tu as déjà dit.]",
                        );
                        continue 'demande;
                    }
                    return Ok((answer, stats));
                };
                etapes += 1;
                if (self.ceder.as_ref()).is_some_and(|c| c.load(Ordering::SeqCst)) {
                    stats.interrompue = true;
                    return Ok((answer, stats));
                }
                if conclure {
                    // Elle rappelle un outil au lieu de répondre : le tour finit ici.
                    tracing::warn!("encore {} après la limite d'étapes : arrêt", call.name);
                    if texte.trim().is_empty() {
                        let secours = reponse_de_secours(&acquis);
                        on_token(&secours);
                        ajouter(&mut answer, &secours);
                    }
                    return Ok((answer, stats));
                }
                if etapes > MAX_ETAPES {
                    tracing::warn!("{MAX_ETAPES} étapes : elle doit répondre maintenant");
                    conclure = true;
                    session.set_direct(true);
                    session.attendre_reponse(self.silence_permis, false);
                    let ordre = self.consigne(
                        "[Note du système, pas écrite par Jérémie : tu as utilisé beaucoup \
                         d'outils pour cette demande, il n'y en aura plus. Réponds-lui maintenant \
                         avec ce que tu as trouvé, et dis franchement ce qui manque.]",
                    );
                    let r = session.ask_apres_outil(
                        &call.name,
                        &serde_json::json!({ "erreur": "trop d'étapes pour une seule réponse" }),
                        &ordre,
                        REPONSE_MAX,
                        on_token,
                    );
                    match r {
                        Ok((suite, s2)) => {
                            ajouter(&mut answer, &suite);
                            texte = suite;
                            stats = s2;
                            continue;
                        }
                        Err(e) if e.is::<ContextePlein>() && reprises < 3 => {
                            reprises += 1;
                            self.reconstruire(session, tools.as_deref(), emit);
                            images.clear();
                            message = format!("{}\n\n{ordre}", reprise(prompt, &acquis));
                            note = false;
                            continue 'demande;
                        }
                        Err(e) => return Err(e),
                    }
                }
                if call.name == contexte::OUTIL_ACTIVER {
                    let voulu = call.str("groupe").and_then(contexte::groupe);
                    if let Some(g) = voulu.filter(|g| !self.groupes.contains(g.nom)) {
                        self.ajouter_groupe(session, tools.as_deref(), g.nom);
                        session.attendre_reponse(self.silence_permis, !answer.trim().is_empty());
                        let r = session.ask_apres_outil(
                            &call.name,
                            &serde_json::json!({ "charge": g.nom }),
                            &self.consigne(
                                "[Note du système, pas écrite par Jérémie : ces outils sont \
                                 prêts. Continue sa demande avec eux, sans annoncer que tu les \
                                 as chargés.]",
                            ),
                            REPONSE_MAX,
                            on_token,
                        );
                        acquis.push(format!("outils « {} » chargés, sers-t'en", g.nom));
                        match r {
                            Ok((suite, s2)) => {
                                ajouter(&mut answer, &suite);
                                texte = suite;
                                stats = s2;
                                continue;
                            }
                            Err(e) if e.is::<ContextePlein>() && reprises < 3 => {
                                reprises += 1;
                                self.reconstruire(session, tools.as_deref(), emit);
                                images = image.map(<[u8]>::to_vec).into_iter().collect();
                                message = reprise(prompt, &acquis);
                                note = false;
                                continue 'demande;
                            }
                            Err(e) => return Err(e),
                        }
                    }
                }
                emit(Event::ToolCall {
                    name: call.name.clone(),
                    args: serde_json::Value::Object(call.args.clone()),
                });
                let debut_outil = Instant::now();
                let out = match tools.as_mut() {
                    _ if call.name == contexte::OUTIL_ACTIVER => ToolOutput::erreur(
                        "groupe inconnu, ou déjà chargé : ses outils sont prêts, sers-t'en",
                    ),
                    _ if rates
                        .iter()
                        .any(|(n, a)| *n == call.name && *a == call.args) =>
                    {
                        ToolOutput::erreur(
                            "tu viens de le faire exactement ainsi, sans succès : change \
                             d'approche, ou dis ce qui bloque",
                        )
                    }
                    _ if percus.contains(&call) => ToolOutput::ok(
                        "déjà perçu",
                        serde_json::json!({
                            "resultat": "tu viens de le percevoir, à l'instant : réponds avec ce \
                                         que tu en sais"
                        }),
                    ),
                    _ if pareil
                        .as_ref()
                        .is_some_and(|(c, _, n)| *n >= 3 && *c == call) =>
                    {
                        ToolOutput::erreur(
                            "trois fois de suite, le même appel a donné le même résultat : le \
                             refaire n'apprendra rien, réponds avec ce que tu as",
                        )
                    }
                    Some(t) => {
                        let eveil = self
                            .eveil
                            .as_ref()
                            .and_then(|e| e.appel(&call, &self.cfg, t.as_ref()));
                        eveil
                            .or_else(|| {
                                if !crate::outils_agent::est_le_mien(&call.name) {
                                    return None;
                                }
                                if let Some(refus) =
                                    crate::barriere::passer_outil(t.as_mut(), &call)
                                {
                                    return Some(refus);
                                }
                                crate::outils_agent::call(
                                    &call,
                                    &self.cfg,
                                    memory,
                                    Some(t.as_ref()),
                                )
                            })
                            .unwrap_or_else(|| t.call(&call))
                    }
                    None => ToolOutput::erreur("aucun outil disponible"),
                };
                let _ = memory.journal_add(
                    "outil",
                    &format!(
                        "{} {} → {}",
                        call.name,
                        serde_json::Value::Object(call.args.clone()),
                        out.resume
                    ),
                );
                emit(Event::ToolDone {
                    name: call.name.clone(),
                    ok: out.ok,
                    resume: out.resume.clone(),
                });
                crate::monde::noter(memory, &call, &out, debut_outil.elapsed());
                tracing::info!(
                    "étape {etapes} : {} ; puis {} ({}) en {:.1} s",
                    compte(&stats),
                    call.name,
                    if out.ok { "réussi" } else { "raté" },
                    debut_outil.elapsed().as_secs_f32(),
                );
                if out.ok {
                    rates.clear();
                    if [crate::naissance::OUTIL_REGARD, "ecouter_sons"].contains(&&*call.name) {
                        percus.push(call.clone());
                    }
                    let fois = match &pareil {
                        Some((c, r, n)) if *c == call && *r == out.response => n + 1,
                        _ => 1,
                    };
                    pareil = Some((call.clone(), out.response.clone(), fois));
                } else {
                    rates.push((call.name.clone(), call.args.clone()));
                }
                session.plafonner_reflexion(contexte::REFLEXION_APRES_OUTIL);
                let mut response =
                    contexte::borner(&out.response, session.n_ctx() / 4, &|t| session.compter(t));
                if out.ok && call.name == "afficher" {
                    self.poses.push(contexte::pose(&call.args, &out.response));
                }
                suite_prevue |= out.ok
                    && (call.name == "confier_tache"
                        || call.name.starts_with("creer_")
                        || call.name.starts_with("retoucher_"));
                if let (false, Some(o)) = (out.ok, response.as_object_mut()) {
                    o.insert(
                        "consigne".into(),
                        if rates.len() >= 3 {
                            "Trois essais ratés de suite : arrête d'essayer. Dis à Jérémie en une \
                             phrase ce que tu as tenté, la raison exacte de l'échec, et ce que tu \
                             proposes."
                        } else {
                            "Dis à Jérémie cette raison exacte et le remède indiqué, sans en \
                             supposer d'autre."
                        }
                        .into(),
                    );
                }
                if out.ok && crate::barriere::vient_d_ailleurs(&call.name) {
                    let (cle, rappel) = crate::barriere::RAPPEL;
                    let rappel = self.consigne(rappel);
                    if let Some(o) = response.as_object_mut() {
                        o.insert(cle.into(), rappel.into());
                    }
                }
                if let Some(e) = &self.eveil {
                    e.reponse(&mut response);
                }
                if vision.is_none() && !out.images.is_empty() {
                    session.faire_place(PLACE_IMAGE);
                }
                let images_ok = !out.images.is_empty()
                    && match charger_vision(vision) {
                        Ok(()) => true,
                        Err(e) => {
                            response = serde_json::json!({
                                "erreur": format!("image reçue mais illisible : {e:#}")
                            });
                            false
                        }
                    };
                let entrees: Vec<ImageInput<'_>> = if images_ok {
                    out.images.iter().map(|b| ImageInput::Bytes(b)).collect()
                } else {
                    Vec::new()
                };
                let imgs = match vision.as_mut() {
                    Some(v) if images_ok => Some((v, &entrees[..])),
                    _ => None,
                };
                session.attendre_reponse(self.silence_permis, !answer.trim().is_empty());
                let r = session.tool_response(&call.name, &response, imgs, REPONSE_MAX, on_token);
                let trace = |r: &serde_json::Value| {
                    let args = serde_json::Value::Object(call.args.clone()).to_string();
                    format!(
                        "{} {} → {r}",
                        call.name,
                        args.chars().take(200).collect::<String>()
                    )
                };
                match r {
                    Ok((suite, s2)) => {
                        ajouter(&mut answer, &suite);
                        texte = suite;
                        stats = s2;
                        // Une trace courte suffit : le détail est encore dans le contexte.
                        acquis.push(trace(&out.resume.clone().into()));
                    }
                    Err(e) if e.is::<ContextePlein>() && reprises < 3 => {
                        reprises += 1;
                        acquis.push(trace(&response));
                        images = if images_ok {
                            out.images.clone()
                        } else {
                            Vec::new()
                        };
                        self.reconstruire(session, tools.as_deref(), emit);
                        message = reprise(prompt, &acquis);
                        note = false;
                        continue 'demande;
                    }
                    Err(e) => return Err(e),
                }
            }
        }
    }
}

/// Note dans le journal, à la fin d'une réponse, combien Jérémie a attendu.
struct Duree<'a> {
    debut: Instant,
    premier: &'a Cell<Option<Duration>>,
}

impl Drop for Duree<'_> {
    fn drop(&mut self) {
        let premier = match self.premier.get() {
            Some(d) => format!("{:.1} s", d.as_secs_f32()),
            None => "jamais".into(),
        };
        tracing::info!(
            "réponse en {:.1} s, premier mot : {premier}",
            self.debut.elapsed().as_secs_f32()
        );
    }
}

/// Lecture et écriture d'une étape, pour le journal. Jamais le contenu : il est en clair.
fn compte(s: &embryon_llm::GenStats) -> String {
    format!(
        "{} tokens lus à {:.0}/s, {} écrits à {:.0}/s dont {} de réflexion, contexte {}",
        s.prompt_tokens, s.prompt_tps, s.gen_tokens, s.gen_tps, s.pensees, s.ctx_used
    )
}

/// Ce que Jérémie lit si le modèle n'a rien écrit, même relancé.
fn reponse_de_secours(acquis: &[String]) -> String {
    let fait = match acquis.last() {
        Some(a) => format!(
            " Ce que j'avais fait juste avant : {}.",
            a.chars().take(200).collect::<String>()
        ),
        None => String::new(),
    };
    format!(
        "Je n'ai pas réussi à écrire ma réponse, même en recommençant.{fait} Redemande-le-moi, \
         si possible avec d'autres mots."
    )
}

/// Le modèle tourne en rond : la fin de son texte y est déjà plusieurs fois.
fn radote(texte: &str) -> bool {
    let debut = texte
        .char_indices()
        .rev()
        .nth(79)
        .map_or(texte.len(), |(i, _)| i);
    let fin = &texte[debut..];
    !fin.trim().is_empty() && texte.matches(fin).count() >= 4
}

/// Ses 6 000 derniers caractères redisent presque toujours les mêmes groupes de cinq mots : il
/// tourne en rond sans se répéter exactement. Il ne sera pas poursuivi, mais reste entier.
fn peu_de_neuf(texte: &str) -> bool {
    let n = texte.chars().count();
    if n < 6000 {
        return false;
    }
    let fin: String = texte.chars().skip(n - 6000).collect();
    let mots: Vec<&str> = fin.split_whitespace().collect();
    let groupes = mots.windows(5).count();
    let neufs: std::collections::HashSet<_> = mots.windows(5).collect();
    groupes >= 200 && neufs.len() * 3 < groupes
}

/// Fin d'un texte, `max` tokens au plus.
fn fin_de<'a>(texte: &'a str, max: usize, compter: &dyn Fn(&str) -> usize) -> &'a str {
    let mut fin = texte;
    while compter(fin) > max {
        let n = fin.chars().count() / 4;
        let coupe = fin
            .char_indices()
            .nth(n.max(1))
            .map_or(fin.len(), |(i, _)| i);
        fin = &fin[coupe..];
    }
    fin
}

/// Demande reprise dans un contexte neuf, avec ce que les outils ont déjà donné.
fn reprise(prompt: &str, acquis: &[String]) -> String {
    if acquis.is_empty() {
        return prompt.to_owned();
    }
    format!(
        "{prompt}\n\n[Déjà fait pour cette demande, ne le refais pas : continue]\n- {}",
        acquis.join("\n- ")
    )
}

fn ajouter(answer: &mut String, suite: &str) {
    if !answer.is_empty() && !suite.is_empty() {
        answer.push('\n');
    }
    answer.push_str(suite);
}

fn run(
    cfg: &Config,
    use_reflex: bool,
    mut tools: Option<Box<dyn ToolBox>>,
    rx: &Receiver<Request>,
    signaux: &Signaux,
    emit: &dyn Fn(Event),
) -> Result<()> {
    let engine = Engine::new(false)?;
    let mut spec = if use_reflex { &cfg.reflex } else { &cfg.core };
    let mut path = cfg.model_path(&spec.file);
    // Les modèles se chargent pendant que Jérémie tape son mot de passe : ils n'ont rien de
    // secret, et l'attente ensuite est plus courte d'autant.
    let depart = std::thread::scope(|s| {
        let charge = s.spawn(|| {
            let sens = load_embedder_model(cfg, &engine);
            let ram = placer_couches(&engine, &path, spec, 0);
            (sens, (ram, charger_modele(&engine, &path, spec, ram)))
        });
        let Some(memory) = unlock_loop(cfg, rx, signaux, emit) else {
            // Annoncé avant la fin du chargement : la fenêtre se ferme sans l'attendre.
            emit(Event::Closed {
                retained: Vec::new(),
            });
            return None;
        };
        if !charge.is_finished() {
            emit(Event::Progress {
                message: format!(
                    "Chargement de {} (jusqu'à une minute)…",
                    spec.file.display()
                ),
            });
        }
        let charge = charge
            .join()
            .unwrap_or_else(|_| (None, (0, Err(anyhow::anyhow!("chargement interrompu")))));
        Some((memory, charge))
    });
    let Some((mut memory, (emb_model, coeur))) = depart else {
        return Ok(());
    };
    let mut coeur = Some(coeur);
    sauvegarder(cfg, &memory, emit);
    // La date va avec chaque message : elle reste juste si la fenêtre reste ouverte des jours.
    let charte = memory
        .meta("charte")?
        .unwrap_or_else(|| embryon_core::DEFAULT_CHARTER.to_owned());
    let charte = embryon_core::charte_pour(cfg.coeur, &charte);

    let mut embedder = match &emb_model {
        Some(m) => Some(m.embedder()?),
        None => None,
    };
    if let Some(e) = embedder.as_mut() {
        prepare_index(cfg, &mut memory, e)?;
    }

    let mut n_ctx: Option<u32> = None;
    // Travaux terminés dont Embryon n'a pas encore parlé.
    let mut suites: VecDeque<crate::outils::Suite> = VecDeque::new();
    let mut reactions = 0;
    let mut reactions_de_suite = 0;
    // Elle s'est interrompue pour lui laisser la place.
    let mut elle_a_cede = false;
    let mut disc = Discussion {
        cfg: cfg.clone(),
        charte,
        ordinateur: embryon_esprit::ordinateur(
            engine
                .devices()
                .into_iter()
                .find(|d| d.is_gpu)
                .map(|d| {
                    let go = (d.memory_total as f64 / (1u64 << 30) as f64).round();
                    format!("{} ({go} Go)", d.description)
                })
                .as_deref(),
        ),
        reflexion: 0,
        fil: Fil::default(),
        groupes: BTreeSet::new(),
        poses: Vec::new(),
        eveil: Eveil::lire(&memory, tools.as_deref())?,
        silence_permis: false,
        ceder: None,
    };
    // Arrêtée en pleine réponse la dernière fois : reprendre cette discussion-là.
    let coupee = recuperer_echange_coupe(&memory)?;
    let mut conversation = match coupee {
        Some(c) => c,
        None => memory.new_conversation()?,
    };
    if coupee.is_some() {
        disc.fil.tours = tours(&memory.messages(conversation)?);
    } else if disc.eveil.as_ref().is_some_and(|e| e.invite().is_some()) {
        // Sa naissance reprend là où ils en étaient : elle n'a pas à refaire connaissance.
        disc.fil.tours = derniers_tours(&memory)?;
    }
    let mut etat: Option<embryon_llm::EtatSession> = None;
    // Documents scannés en cours de lecture, une page à la fois entre deux messages.
    let mut scans: VecDeque<LectureScan> = VecDeque::new();
    let mut premier = true;
    // Message en cours d'écriture : son en-tête, déjà lu d'avance, et ce qu'elle en a dit.
    let mut entete: Option<(String, Instant)> = None;
    let mut intervenue: Option<String> = None;
    let mut derniere_activite = Instant::now();
    let mut dernier_fond = Instant::now();
    // Dernier échange (question, réponse), en attente de ce que Jérémie dira ensuite.
    let mut dernier_echange: Option<(String, String)> = None;
    // Échanges auxquels le second niveau a répondu, à montrer au cœur ensuite.
    let mut deleguees: Vec<(String, String)> = Vec::new();
    let aiguilleur = Aiguilleur::default();
    // Couches d'experts à laisser au moins en RAM au prochain chargement.
    let mut couches_min = 0u32;
    let mut esprit = crate::esprit::Suivi::new(cfg.esprit.politesse_ms);
    let mut monde = crate::monde::Suivi::default();
    let mut dernier_message: Option<Instant> = None;
    loop {
        let min = std::mem::take(&mut couches_min);
        let poids = Poids::lire(&path).unwrap_or_default();
        let (couches_ram, charge) = coeur.take().unwrap_or_else(|| {
            let ram = placer_couches(&engine, &path, spec, min);
            (ram, charger_modele(&engine, &path, spec, ram))
        });
        let mut model = match charge {
            Ok(m) => m,
            // Le cœur ne se charge pas : mieux vaut répondre avec le petit modèle que se taire.
            Err(e) if spec.file != cfg.reflex.file => {
                let secours = cfg.model_path(&cfg.reflex.file);
                let m = charger_modele(&engine, &secours, &cfg.reflex, 0).map_err(|_| e)?;
                emit(Event::Info {
                    message: format!(
                        "Je n'arrive pas à charger mon cœur ({}). Je te réponds avec mon petit \
                         modèle en attendant ; relance-moi pour réessayer.",
                        spec.file.display()
                    ),
                });
                spec = &cfg.reflex;
                path = secours;
                etat = None;
                n_ctx = None;
                m
            }
            Err(e) => return Err(e),
        };
        let nom_modele = path
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut ctx_max = n_ctx.unwrap_or_else(|| model.taille_contexte(spec.n_ctx));
        disc.reflexion = spec.reflexion as usize;

        if premier {
            emit(Event::Ready {
                model: spec.file.display().to_string(),
                vision: spec
                    .mmproj
                    .as_ref()
                    .is_some_and(|m| cfg.model_path(m).is_file()),
                embeddings: embedder.is_some(),
            });
            if let Some(e) = &disc.eveil {
                emit(Event::Naissance { phase: e.phase() });
            }

            if let Some(id) = coupee {
                emit(Event::Conversation {
                    id,
                    messages: memory.messages(id)?,
                    elements: contexte::lire_poses(&memory, id),
                });
                emit(Event::Info {
                    message: "Je me suis arrêtée brusquement pendant que je te répondais. J'ai \
                              rouvert notre discussion : dis « reprends » et je termine."
                        .into(),
                });
            }
            premier = false;
        }
        // Experts actifs faits pour ce modèle (créés par l'évolution autonome).
        let dossier_experts = cfg.dossier_experts(&path);
        let mut registre = Registre::charger(&dossier_experts).unwrap_or_default();
        // Second niveau (E4B + ses experts) : les sujets où il bat le cœur au banc.
        let chemin2 = cfg.second_niveau();
        let nom2 = chemin2
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default();
        let delegables: Vec<embryon_evolution::Expert> = if path != chemin2 && chemin2.is_file() {
            let r2 = Registre::charger(&cfg.dossier_experts(&chemin2)).unwrap_or_default();
            r2.actifs(&nom2)
                .filter(|e| {
                    r2.delegations
                        .get(&e.domaine)
                        .is_some_and(|d| d.expert == e.id && d.deleguer())
                })
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        let mut second: Option<(embryon_llm::Model<'_>, Vec<(String, LlamaLoraAdapter)>)> = None;
        let mut experts: Vec<(String, LlamaLoraAdapter)> = Vec::new();
        for e in registre.actifs(&nom_modele) {
            if let Some(v) = e.courante() {
                match crate::scelles::charger_lora(&mut model, Some(&memory), &v.adaptateur) {
                    Ok(a) => experts.push((e.id.clone(), a)),
                    Err(err) => tracing::warn!("expert {} ignoré : {err:#}", e.id),
                }
            }
        }
        let mut travaux: Vec<crate::outils::TravailGpu> = Vec::new();
        for s in &mut suites {
            if let Some(e) = s.element.take() {
                contexte::ranger_poses(&memory, conversation, vec![e])?;
            }
        }
        let mut evoluer = false;
        let mut replacer = false;
        let mut retained = Vec::new();
        {
            let mut expert_actif: Option<usize> = None;
            let mut carte_pleine = 0u32;
            let mut carte_vue = Instant::now();
            // Place à regarder tout de suite : contexte neuf, ou réponse qui vient de finir.
            let mut a_verifier = true;
            let mut depuis_ouverture = 0u32;
            let mut urgence = false;
            let minute = Duration::from_secs(60);
            let mut carte_aise = 0u32;
            let mut carte_large = 0u32;
            let mut carte_vide = 0;
            let mut session = ouvrir_session(&model, &mut ctx_max)?;
            n_ctx = Some(ctx_max);
            if contexte_entier(spec.n_ctx, ctx_max) {
                brancher_assistant(&engine, cfg, spec, &mut session);
            }
            // Pendant la naissance, elle va chercher elle-même ce qu'elle sait faire.
            let nait = disc.eveil.as_ref().is_some_and(|e| e.invite().is_some());
            if disc.fil.vide() && !nait {
                disc.groupes = contexte::groupes_de_depart(ctx_max as usize);
            }
            session.set_stop(Some(Arc::clone(&signaux.stop)));
            if let Some(e) = disc.eveil.as_mut().filter(|_| etat.is_none()) {
                if let Err(e) = e.retrouver_prenom(&mut session, &memory) {
                    tracing::warn!("prénom non relu : {e:#}");
                    session.reset();
                }
            }
            disc.declarer(&mut session, tools.as_deref());
            if let Some(e) = etat.take() {
                if let Err(err) = session.restaurer(&e) {
                    tracing::warn!("conversation à relire : {err:#}");
                    session.reset();
                    if !disc.fil.vide() {
                        disc.reconstruire(&mut session, tools.as_deref(), &|_| {});
                        prechauffer(&mut session);
                    }
                }
            } else {
                if !disc.fil.vide() {
                    disc.reconstruire(&mut session, tools.as_deref(), &|_| {});
                }
                let coffre = cfg.vault_dir();
                let prevenir = || {
                    emit(Event::Progress {
                        message: "Je me prépare : ma première réponse peut prendre quelques \
                                  secondes de plus."
                            .into(),
                    })
                };
                let r =
                    crate::preparation::ouvrir(&mut session, &memory, &coffre, &path, &prevenir);
                match r {
                    Ok(()) => {
                        crate::preparation::garder(&mut session, &memory, &coffre, &path);
                    }
                    Err(e) => {
                        tracing::warn!("invite non lue d'avance : {e:#}");
                        session.reset();
                    }
                }
            }
            // Vide seulement après un état remis : sans effet si le contexte est commencé.
            if disc.fil.vide() {
                prechauffer(&mut session);
            }
            let mut vision: Option<Vision> = None;
            let load_vision = |vision: &mut Option<Vision>| -> Result<()> {
                if vision.is_none() {
                    let mm = spec
                        .mmproj
                        .as_ref()
                        .ok_or_else(|| anyhow::anyhow!("aucun lecteur d'images configuré"))?;
                    emit(Event::Progress {
                        message: "Chargement du lecteur d'images…".into(),
                    });
                    *vision = Some(model.vision(&cfg.model_path(mm))?);
                }
                Ok(())
            };
            loop {
                // Travaux terminés : elle regarde ce qu'elle a fait, sauf si Jérémie attend.
                if let Some(i) = (suites.iter().any(|s| s.reagir) && signaux.debut_fond())
                    .then(|| suites.iter().position(|s| s.reagir))
                    .flatten()
                {
                    let s = suites.remove(i).expect("position trouvée");
                    reactions += 1;
                    let id = SUITES + reactions;
                    emit(Event::Suite { id });
                    if session.ctx_used() == 0
                        || session.ctx_used() + session.n_ctx() / 4 > session.n_ctx()
                    {
                        disc.reconstruire(&mut session, tools.as_deref(), emit);
                        deleguees.clear();
                    }
                    let note =
                        disc.consigne(&format!("(Pour toi, pas écrit par Jérémie : {})", s.note));
                    disc.silence_permis = true;
                    // Un message de Jérémie passe avant ce qu'elle fait d'elle-même.
                    disc.ceder = Some(Arc::clone(&signaux.arret));
                    session.set_stop(disc.ceder.clone());
                    let r = disc.repondre(
                        &mut session,
                        &mut vision,
                        &load_vision,
                        &mut tools,
                        &memory,
                        &format!("{}\n\n{note}", note_date()),
                        s.image.as_deref(),
                        emit,
                    );
                    disc.silence_permis = false;
                    disc.ceder = None;
                    session.set_stop(Some(Arc::clone(&signaux.stop)));
                    match r {
                        Ok((texte, stats)) => {
                            let cede = stats.interrompue && signaux.en_attente();
                            if cede {
                                tracing::info!("elle s'interrompt : Jérémie lui écrit");
                                elle_a_cede = true;
                                // Pendant sa naissance, elle choisira à nouveau quoi faire.
                                if disc.eveil.is_none() && texte.trim().is_empty() {
                                    suites.push_front(s);
                                }
                            }
                            contexte::ranger_poses(
                                &memory,
                                conversation,
                                std::mem::take(&mut disc.poses),
                            )?;
                            if let Some(e) = disc.eveil.as_mut().filter(|_| !cede) {
                                e.retenir(&memory, &texte)?;
                            }
                            if !texte.trim().is_empty() {
                                memory.add_message(conversation, "assistant", &texte)?;
                                match disc.fil.tours.last_mut() {
                                    Some((_, avant)) => {
                                        avant.push_str(&format!("\n\n{texte}"));
                                    }
                                    None => disc.fil.tours.push(("[suite]".into(), texte.clone())),
                                }
                            }
                            emit(Event::Answer {
                                text: texte,
                                prompt_tokens: stats.prompt_tokens,
                                prompt_tps: stats.prompt_tps,
                                gen_tps: stats.gen_tps,
                                ctx_used: stats.ctx_used,
                                ctx_max,
                                memories_used: 0,
                                extracts_used: 0,
                                question: String::new(),
                                expert: None,
                                id,
                                interrompue: stats.interrompue,
                            });
                        }
                        Err(e) => {
                            session.reset();
                            emit(Event::Echec {
                                id,
                                message: format!("{e:#}"),
                            });
                        }
                    }
                    if let Some(t) = tools.as_mut() {
                        travaux = t.travaux_gpu();
                        if !travaux.is_empty() {
                            etat = Some(session.sauver());
                            break;
                        }
                    }
                    continue;
                }
                if std::mem::take(&mut a_verifier) && spec.n_gpu_layers > 0 {
                    let seuil = if depuis_ouverture < 2 {
                        PLACE_SERREE
                    } else {
                        PLACE_URGENTE
                    };
                    if engine.gpu_free_memory().is_some_and(|l| l < seuil) {
                        urgence = true;
                        carte_pleine = carte_pleine.max(1);
                    }
                }
                let envie = disc.eveil.as_ref().and_then(Eveil::attente);
                let req = match rx.recv_timeout(if urgence {
                    Duration::from_secs(1)
                } else if scans.is_empty() {
                    envie.unwrap_or(minute).min(minute)
                } else {
                    Duration::from_millis(200)
                }) {
                    Ok(r) => r,
                    Err(RecvTimeoutError::Timeout) => {
                        // Temps mort : une seule chose à la fois, et tout s'arrête dès
                        // qu'une demande arrive.
                        if !signaux.debut_fond() {
                            continue;
                        }
                        if !scans.is_empty() && !urgence {
                            if let Some(i) = expert_actif.take() {
                                session.clear_lora(&mut experts[i].1)?;
                            }
                            if vision.is_none() {
                                session.faire_place(PLACE_IMAGE);
                            }
                            let fait = load_vision(&mut vision).and_then(|()| {
                                lire_scan(
                                    &mut scans[0],
                                    &mut session,
                                    vision.as_mut().expect("chargé juste avant"),
                                    &mut memory,
                                    embedder.as_mut(),
                                    &signaux.arret,
                                    emit,
                                )
                            });
                            match fait {
                                Ok(false) => {}
                                Ok(true) => {
                                    scans.pop_front();
                                }
                                Err(e) => {
                                    let nom = scans.pop_front().map(|s| s.nom).unwrap_or_default();
                                    emit(Event::Error {
                                        message: format!("« {nom} » : lecture impossible. {e:#}"),
                                    });
                                }
                            }
                            continue;
                        }
                        if let Some(e) = disc
                            .eveil
                            .as_mut()
                            .filter(|e| !urgence && e.attente().is_some_and(|a| a.is_zero()))
                        {
                            // Sa naissance : personne ne parle, elle choisit la suite.
                            let choix =
                                e.choisir(&mut session, &memory, &disc.charte, &signaux.arret)?;
                            // Il a écrit pendant qu'elle y pensait : lui d'abord.
                            if signaux.en_attente() && !choix.prenom_appris && !choix.pas.finie {
                                continue;
                            }
                            if choix.pas.actif() && !signaux.en_attente() {
                                suites.push_back(crate::outils::Suite {
                                    note: choix.pas.note(),
                                    reagir: true,
                                    ..Default::default()
                                });
                            } else if choix.pas.finie {
                                finir_naissance(
                                    &mut disc,
                                    &mut session,
                                    &memory,
                                    tools.as_deref(),
                                    embedder.as_mut(),
                                    signaux,
                                    emit,
                                );
                            }
                            if choix.prenom_appris || session.ctx_used() == 0 {
                                disc.reconstruire(&mut session, tools.as_deref(), &|_| {});
                                deleguees.clear();
                                prechauffer(&mut session);
                            }
                            // Le reste du travail de fond garde son rythme d'une fois par minute.
                            if dernier_fond.elapsed() < minute {
                                continue;
                            }
                        }
                        dernier_fond = Instant::now();
                        urgence = false;
                        let calme = derniere_activite.elapsed();
                        // Le second niveau ne garde pas sa mémoire quand on ne s'en sert plus.
                        if calme >= Duration::from_secs(5 * 60) {
                            drop(second.take());
                        }
                        // Un échec a déjà été annoncé à l'ouverture : pas de rappel chaque minute.
                        sauvegarder(cfg, &memory, &|_| {});
                        if let Some(t) = tools.as_mut() {
                            match monde.relever(&memory, t.as_ref()) {
                                Ok(Some((application, pourquoi))) => {
                                    ouvrir_par_habitude(t.as_mut(), &application, &pourquoi, emit);
                                }
                                Ok(None) => {}
                                Err(e) => tracing::warn!("habitudes : {e:#}"),
                            }
                        }
                        // Un autre programme (navigateur, jeu) remplit la carte : lui laisser de
                        // la place plutôt que de ralentir tous les deux. Deux minutes de suite,
                        // pour ne pas réagir à un pic.
                        let libre = engine.gpu_free_memory();
                        let moins_de = |place: usize| {
                            spec.n_gpu_layers > 0 && libre.is_some_and(|l| l < place)
                        };
                        let pleine = moins_de(PLACE_SERREE);
                        carte_pleine = if pleine { carte_pleine + 1 } else { 0 };
                        if moins_de(PLACE_JUSTE) && session.acceleree() {
                            tracing::info!("carte presque pleine : assistant débranché");
                            session.ralentir();
                            carte_pleine = 0;
                            continue;
                        }
                        let aise = libre.is_some_and(|l| l >= PLACE_CONTEXTE);
                        carte_aise = if aise { carte_aise + 1 } else { 0 };
                        let assez = libre.is_some_and(|l| l >= PLACE_ASSISTANT);
                        carte_large = if assez { carte_large + 1 } else { 0 };
                        if carte_large >= MINUTES_ASSISTANT && contexte_entier(spec.n_ctx, ctx_max)
                        {
                            brancher_assistant(&engine, cfg, spec, &mut session);
                        }
                        let auto = spec.moe_couches_ram.is_none()
                            && !spec.moe_on_cpu
                            && spec.file != cfg.reflex.file;
                        // Ce programme est parti : reprendre toute la carte. Dix minutes de
                        // suite, pour ne pas faire l'aller-retour.
                        let large = auto
                            && couches_ram > 0
                            && libre.is_some_and(|l| {
                                l > poids.experts_des_couches(couches_ram) + PLACE_ASSISTANT
                            });
                        carte_vide = if large { carte_vide + 1 } else { 0 };
                        if (auto
                            && carte_pleine >= 2
                            && moins_de(PLACE_SERREE)
                            && libre
                                .is_some_and(|l| spec.n_ctx > 0 || !paliers_suffisent(ctx_max, l))
                            && couches_ram < COUCHES_MAX)
                            || carte_vide >= 10
                        {
                            if !large {
                                couches_min = couches_pour(
                                    &poids,
                                    couches_ram,
                                    PLACE_VOULUE.saturating_sub(libre.unwrap_or(0)),
                                );
                            }
                            tracing::info!(
                                "place sur la carte : {libre:?} octets libres, {couches_ram} \
                                 couches en RAM ; je recharge le modèle"
                            );
                            replacer = true;
                            etat = Some(session.sauver());
                            break;
                        }
                        let nouvelle = libre
                            .filter(|_| spec.n_ctx == 0 && spec.n_gpu_layers > 0)
                            .and_then(|l| contexte_adapte(ctx_max, l, carte_pleine, carte_aise))
                            .filter(|&n| n <= model.contexte_entraine());
                        if let Some(taille) = nouvelle {
                            carte_pleine = 0;
                            carte_aise = 0;
                            if let Some(i) = expert_actif.take() {
                                session.clear_lora(&mut experts[i].1)?;
                            }
                            let copie = session.sauver();
                            drop(session);
                            ctx_max = taille;
                            a_verifier = true;
                            depuis_ouverture = 0;
                            session = ouvrir_session(&model, &mut ctx_max)?;
                            n_ctx = Some(ctx_max);
                            session.set_stop(Some(Arc::clone(&signaux.stop)));
                            disc.declarer(&mut session, tools.as_deref());
                            if session.restaurer(&copie).is_err() {
                                session.reset();
                                disc.reconstruire(&mut session, tools.as_deref(), &|_| {});
                                deleguees.clear();
                                prechauffer(&mut session);
                            }
                            tracing::info!(
                                "place sur la carte : {libre:?} octets libres, contexte de \
                                 {ctx_max} tokens"
                            );
                            continue;
                        }
                        // Contexte bientôt plein : résumer maintenant, pas quand il attendra.
                        if session.ctx_used() > session.n_ctx() * 7 / 10 {
                            disc.reconstruire(&mut session, tools.as_deref(), &|_| {});
                            deleguees.clear();
                            prechauffer(&mut session);
                        }
                        if let Some(e) = &disc.eveil {
                            if let Err(e) = e.poser_facteur(&memory) {
                                tracing::warn!("état d'esprit : {e:#}");
                            }
                        }
                        let connue = disc.eveil.as_ref().is_none_or(Eveil::connait_son_prenom);
                        // Pendant sa naissance, ses initiatives sont celles de la naissance.
                        let nait = (disc.eveil.as_ref())
                            .is_some_and(|e| e.phase() == embryon_naissance::Phase::Decouvre);
                        if cfg.esprit.actif && connue && !disc.fil.vide() {
                            if let Some(i) = expert_actif.take() {
                                session.clear_lora(&mut experts[i].1)?;
                            }
                            // Son humeur du moment, qu'elle choisit elle-même.
                            let choisie = embryon_esprit::mise_a_jour(
                                &memory,
                                &mut |invite: &str, max: usize, _: &AtomicBool| {
                                    let stop = Some(Arc::clone(&signaux.arret));
                                    session
                                        .a_part(&disc.charte, &[], 0.8, stop, |s| {
                                            s.ask(invite, max, |_| {})
                                        })
                                        .map(|(r, _)| r)
                                },
                                &signaux.arret,
                            );
                            if let Err(e) = choisie {
                                tracing::warn!("état d'esprit : {e:#}");
                            }
                            emit(Event::Humeur {
                                fond: embryon_esprit::fond_avatar(&memory)
                                    .map(|f| (f.valence, f.energie)),
                            });
                            // Puis, parfois, une initiative sans risque.
                            let idee = match tools.as_mut() {
                                Some(t)
                                    if cfg.esprit.initiatives && !nait && !signaux.en_attente() =>
                                {
                                    esprit.initiative(
                                        &mut session,
                                        &memory,
                                        t.as_mut(),
                                        &disc.fil,
                                        dernier_message.map(|t| t.elapsed()),
                                        &signaux.arret,
                                    )
                                }
                                _ => Ok(None),
                            };
                            match idee {
                                Ok(Some(i)) => {
                                    crate::veille::ranger_sources(
                                        &mut memory,
                                        embedder.as_mut(),
                                        &i.sources,
                                    );
                                    memory.add_message(conversation, "assistant", &i.texte)?;
                                    if let Some((_, avant)) = disc.fil.tours.last_mut() {
                                        avant.push_str(&format!("\n\n{}", i.texte));
                                    }
                                    // Sa réaction portera sur l'initiative, pas sur la réponse
                                    // d'avant.
                                    dernier_echange = None;
                                    reactions += 1;
                                    let id = SUITES + reactions;
                                    emit(Event::Suite { id });
                                    emit(Event::Answer {
                                        text: i.texte,
                                        prompt_tps: 0.0,
                                        prompt_tokens: 0,
                                        gen_tps: 0.0,
                                        ctx_used: session.ctx_used(),
                                        ctx_max,
                                        memories_used: 0,
                                        extracts_used: 0,
                                        question: String::new(),
                                        expert: None,
                                        id,
                                        interrompue: false,
                                    });
                                    disc.reconstruire(&mut session, tools.as_deref(), &|_| {});
                                    deleguees.clear();
                                    prechauffer(&mut session);
                                }
                                Ok(None) => {}
                                Err(e) => tracing::warn!("initiative : {e:#}"),
                            }
                        }
                        if calme >= Duration::from_secs(5 * 60) {
                            // Le travail de fond se fait avec le modèle seul, sans expert.
                            if let Some(i) = expert_actif.take() {
                                session.clear_lora(&mut experts[i].1)?;
                            }
                            // Relire ce qui a été dit, tant que c'est frais.
                            if let Some(c) = memory.conversations_to_review()?.into_iter().next() {
                                if let Err(e) = souvenirs::extract(
                                    &mut session,
                                    &memory,
                                    embedder.as_mut(),
                                    c,
                                    Some(Arc::clone(&signaux.arret)),
                                ) {
                                    tracing::warn!("relecture de la conversation {c} : {e:#}");
                                }
                            } else if let Some(e) = embedder
                                .as_mut()
                                .filter(|_| memory.a_consolider(1).is_ok_and(|v| !v.is_empty()))
                            {
                                match souvenirs::consolider(
                                    &mut session,
                                    &memory,
                                    e,
                                    Arc::clone(&signaux.arret),
                                ) {
                                    Ok(n) => tracing::info!("mémoire rangée : {n} archivés"),
                                    Err(e) => tracing::warn!("rangement de la mémoire : {e:#}"),
                                }
                            } else if let Some(t) = tools.as_mut() {
                                // Tâches de fond confiées par Jérémie, quand il ne parle pas.
                                if let Err(e) = tache_de_fond(
                                    &mut session,
                                    &mut memory,
                                    embedder.as_mut(),
                                    t.as_mut(),
                                    &signaux.arret,
                                    emit,
                                ) {
                                    tracing::warn!("tâche de fond : {e:#}");
                                }
                            }
                        }
                        if !signaux.en_attente()
                            && moment_d_evoluer(cfg, &memory, derniere_activite)
                        {
                            // Avant sa première nuit, elle garde le souvenir de sa naissance.
                            finir_naissance(
                                &mut disc,
                                &mut session,
                                &memory,
                                tools.as_deref(),
                                embedder.as_mut(),
                                signaux,
                                emit,
                            );
                            evoluer = true;
                            etat = Some(session.sauver());
                            break;
                        }
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                };
                let annulee = signaux.recue(&req);
                if matches!(req, Request::Send { .. }) {
                    derniere_activite = Instant::now();
                }
                if let Some(e) = disc.eveil.as_mut().filter(|_| !annulee) {
                    let message = matches!(req, Request::Send { .. });
                    if message || matches!(req, Request::Brouillon { .. }) {
                        // Ce qu'elle allait dire d'elle-même attend.
                        if e.il_parle(&memory, message)? {
                            emit(Event::Naissance { phase: e.phase() });
                        }
                    }
                }
                if matches!(req, Request::Evoluer) {
                    finir_naissance(
                        &mut disc,
                        &mut session,
                        &memory,
                        tools.as_deref(),
                        embedder.as_mut(),
                        signaux,
                        emit,
                    );
                    evoluer = true;
                    etat = Some(session.sauver());
                    break;
                }
                let id_message = match &req {
                    Request::Send { id, .. } => Some(*id),
                    _ => None,
                };
                let outcome: Result<()> = (|| {
                    match req {
                        Request::Send {
                            text,
                            image,
                            id,
                            contexte: notes,
                        } => {
                            emit(Event::Debut { id });
                            if let Some(t) = tools.as_mut() {
                                t.message_recu(&text);
                            }
                            // Une conversation sans pause ne passe jamais par le temps mort :
                            // rendre l'assistant ici aussi, avant que la carte soit pleine.
                            let libre = engine.gpu_free_memory();
                            if let Some(l) = libre {
                                tracing::info!(
                                    "carte : {} Mo libres, contexte de {ctx_max} tokens, \
                                     assistant : {}",
                                    l >> 20,
                                    session.acceleree()
                                );
                            }
                            a_verifier = true;
                            depuis_ouverture += 1;
                            // Quand il écrit sans pause, la carte se remplit sans temps mort pour
                            // le voir : la mesure compte ici aussi, et la place sera faite dès
                            // la première minute de calme.
                            if spec.n_gpu_layers > 0
                                && libre.is_some_and(|l| l < PLACE_SERREE)
                                && carte_vue.elapsed() >= minute
                            {
                                carte_vue = Instant::now();
                                carte_pleine += 1;
                            }
                            session.faire_place(PLACE_JUSTE);
                            if annulee {
                                // Stop demandé avant même que ce message soit lu.
                                emit(Event::Answer {
                                    text: String::new(),
                                    prompt_tokens: 0,
                                    prompt_tps: 0.0,
                                    gen_tps: 0.0,
                                    ctx_used: session.ctx_used(),
                                    ctx_max,
                                    memories_used: 0,
                                    extracts_used: 0,
                                    question: text,
                                    expert: None,
                                    id,
                                    interrompue: true,
                                });
                                return Ok(());
                            }
                            // Expérience compactée au fil de la journée : l'échange
                            // précédent + ce message, avec le signal lu dans ses mots.
                            if let Some((q, r)) = dernier_echange.take() {
                                let sig = embryon_evolution::experience::signal(
                                    std::slice::from_ref(&text),
                                );
                                let _ = memory.add_experience(&q, &r, &text, sig as i64);
                            }
                            dernier_message = Some(Instant::now());
                            let humeur = if cfg.esprit.actif {
                                if let Err(e) = esprit.message(&memory, &text, notes.as_deref()) {
                                    tracing::warn!("état d'esprit : {e:#}");
                                }
                                embryon_esprit::ligne(&memory)
                            } else {
                                None
                            };
                            // L'aiguilleur choisit l'expert (ou aucun) pour ce message.
                            let choix = aiguilleur.choisir(
                                registre.actifs(&nom_modele).chain(delegables.iter()),
                                &text,
                                None,
                            );
                            // Sujet où E4B + son expert bat le cœur : délégué (pas pour une image).
                            let delegue: Option<String> = choix
                                .as_ref()
                                .filter(|_| image.is_none())
                                .filter(|c| delegables.iter().any(|e| e.id == c.expert))
                                // Sans la mémoire qu'il lui faut, Windows passerait son temps à
                                // relire le disque : le cœur répond.
                                .filter(|_| {
                                    second.is_some()
                                        || cfg.evolution.delegation_ngl > 0
                                        || place_pour_second(&chemin2)
                                })
                                .map(|c| c.expert.clone());
                            let voulu = choix
                                .as_ref()
                                .filter(|_| delegue.is_none())
                                .and_then(|c| experts.iter().position(|(id, _)| *id == c.expert));
                            if voulu != expert_actif {
                                match voulu {
                                    Some(i) => session.set_lora(&mut experts[i].1, 1.0)?,
                                    None => {
                                        if let Some(i) = expert_actif {
                                            session.clear_lora(&mut experts[i].1)?;
                                        }
                                    }
                                }
                                expert_actif = voulu;
                            }
                            let expert = match &delegue {
                                Some(id) => Some(format!("{id} (second niveau E4B)")),
                                None => voulu.map(|i| experts[i].0.clone()),
                            };
                            if let Some(i) = voulu {
                                registre.compter_utilisation(&experts[i].0, &aujourdhui());
                                let _ = registre.sauver(&dossier_experts);
                            }
                            let sens = sens(embedder.as_mut(), &text)?;
                            let found = souvenirs::recall(cfg, &memory, sens.as_deref(), &text)?;
                            let extracts = docs::recall(
                                &memory,
                                sens.as_deref(),
                                &text,
                                3,
                                cfg.memory.max_distance,
                            )?;
                            // Un document ou une image reçus d'ailleurs peuvent cacher des ordres.
                            if image.is_some() || !extracts.is_empty() {
                                if let Some(t) = tools.as_mut() {
                                    t.contenu_joint();
                                }
                            }
                            let intervention = intervenue.take();
                            let mut prompt = format!(
                                "{}\n\n{}",
                                entete
                                    .take()
                                    .filter(|(_, t)| t.elapsed() < Duration::from_secs(180))
                                    .map_or_else(note_date, |(e, _)| e),
                                souvenirs::with_context(&text, &found, &extracts)
                            );
                            if let Some(i) = &intervention {
                                prompt.push_str(&format!(
                                    "\n\n(Pour toi : avant la fin de ce message, tu es \
                                     intervenue en disant « {i} ». Tiens-en compte, sans te \
                                     répéter.)"
                                ));
                            }
                            for s in suites.drain(..).filter(|s| !s.note.is_empty()) {
                                prompt.push_str(&format!("\n\n(Pour toi : {})", s.note));
                            }
                            reactions_de_suite = 0;
                            if std::mem::take(&mut elle_a_cede) {
                                prompt.push_str("\n\n");
                                prompt.push_str(&disc.consigne(
                                    "(Pour toi : Jérémie t'a écrit pendant que tu faisais autre \
                                     chose de toi-même. Laisse cela, réponds à ce qu'il vient \
                                     de dire.)",
                                ));
                            }
                            // Indices d'humeur, avatar, vision : pour cette réponse seulement.
                            if let Some(n) = notes.as_deref().filter(|n| !n.trim().is_empty()) {
                                prompt.push_str("\n\n");
                                prompt.push_str(&disc.consigne(n.trim()));
                            }
                            if let Some(h) = humeur {
                                prompt.push_str(&format!("\n\n(Pour toi : {h})"));
                            }
                            // Initiative : compter les langages demandés ; proposer d'en
                            // apprendre un quand la séance de la nuit l'a décidé.
                            if let Some(note) = initiative(cfg, &memory, &text) {
                                prompt.push_str(&note);
                            }
                            if let Some(note) = crate::veille::note_a_dire(&memory) {
                                prompt.push_str(&note);
                            }
                            if let Some(note) = crate::evolution::note_charte(&memory) {
                                // Accepter la proposition demande l'outil de la charte.
                                disc.ajouter_groupe(&mut session, tools.as_deref(), "charte");
                                prompt.push_str(&note);
                            }
                            let (note, habitude) = crate::monde::note_a_dire(&memory);
                            if habitude {
                                disc.ajouter_groupe(&mut session, tools.as_deref(), "monde");
                            }
                            prompt.push_str(&disc.consigne(note.as_deref().unwrap_or_default()));
                            if let Some(note) = crate::objectifs::note_a_dire(&memory) {
                                disc.ajouter_groupe(
                                    &mut session,
                                    tools.as_deref(),
                                    "apprentissage",
                                );
                                prompt.push_str(&note);
                            }
                            let said = if image.is_some() {
                                format!("[image] {text}")
                            } else {
                                text.clone()
                            };
                            // Noté avant de répondre : un arrêt brutal ne le perd pas.
                            memory.set_meta(
                                CLE_EN_COURS,
                                &serde_json::to_string(&(conversation, &said))?,
                            )?;
                            let (answer, stats) = if let Some(id) = &delegue {
                                if second.is_none() {
                                    emit(Event::Progress {
                                        message: "Chargement de mon second niveau (E4B)…".into(),
                                    });
                                    let mut m2 = engine.load(
                                        &chemin2,
                                        &LoadOptions {
                                            n_gpu_layers: cfg.evolution.delegation_ngl,
                                            sur_disque: true,
                                            ..LoadOptions::default()
                                        },
                                    )?;
                                    let mut a2 = Vec::new();
                                    for e in &delegables {
                                        if let Some(v) = e.courante() {
                                            a2.push((
                                                e.id.clone(),
                                                crate::scelles::charger_lora(
                                                    &mut m2,
                                                    Some(&memory),
                                                    &v.adaptateur,
                                                )?,
                                            ));
                                        }
                                    }
                                    second = Some((m2, a2));
                                }
                                let (m2, a2) = second.as_mut().expect("chargé ci-dessus");
                                // Le second niveau répond sans outils : la charte seule.
                                let mut s2 =
                                    m2.chat(&SessionOptions::default(), &disc.charte(), 1.0)?;
                                if let Some((_, a)) = a2.iter_mut().find(|(i, _)| i == id) {
                                    s2.set_lora(a, 1.0)?;
                                }
                                s2.set_stop(Some(Arc::clone(&signaux.stop)));
                                let amorce = disc.fil.amorce(2000, &|t| s2.compter(t));
                                s2.preparer(&disc.charte(), &[], amorce, 0);
                                let r = s2.ask(&prompt, 4096, |piece| {
                                    emit(Event::Token {
                                        text: piece.to_owned(),
                                    })
                                })?;
                                deleguees.push((text.clone(), r.0.clone()));
                                r
                            } else {
                                // Outils dont cette demande a sans doute besoin.
                                if tools.is_some() {
                                    for g in contexte::groupes_pour(&text) {
                                        disc.ajouter_groupe(&mut session, tools.as_deref(), g);
                                    }
                                }
                                // Garder de quoi répondre, sinon résumer d'abord.
                                let place = session.n_ctx() / 4;
                                let plein = session.ctx_used() + session.compter(&prompt) + place
                                    > session.n_ctx();
                                if plein || session.ctx_used() == 0 {
                                    disc.reconstruire(&mut session, tools.as_deref(), emit);
                                    deleguees.clear(); // déjà dans le fil rejoué
                                }
                                if !deleguees.is_empty() {
                                    let mut avant = String::from(
                                        "[Échanges précédents auxquels ton second niveau (E4B + un \
                                         expert) a répondu à ta place : considère que c'est toi]\n",
                                    );
                                    for (q, r) in deleguees.drain(..) {
                                        avant.push_str(&format!("Jérémie : {q}\nEmbryon : {r}\n"));
                                    }
                                    prompt = format!("{avant}\n{prompt}");
                                }
                                let oral = notes.as_ref().is_some_and(|n| {
                                    n.contains(contexte::NOTE_ORALE)
                                        || n.contains(contexte::NOTE_SONS)
                                });
                                let reflexion =
                                    contexte::reflexion_pour(&text, oral).min(disc.reflexion);
                                session.set_direct(reflexion == 0);
                                session.plafonner_reflexion(reflexion);
                                if reflexion > 0 {
                                    emit(Event::Reflexion);
                                }
                                disc.repondre(
                                    &mut session,
                                    &mut vision,
                                    &load_vision,
                                    &mut tools,
                                    &memory,
                                    &prompt,
                                    image.as_deref(),
                                    emit,
                                )?
                            };
                            contexte::ranger_poses(
                                &memory,
                                conversation,
                                std::mem::take(&mut disc.poses),
                            )?;
                            tracing::info!("dernière étape : {}", compte(&stats));
                            memory.add_message(conversation, "user", &said)?;
                            let garde = if stats.interrompue {
                                let note = disc.consigne("[réponse arrêtée par Jérémie]");
                                format!("{answer}\n{note}")
                            } else {
                                answer.clone()
                            };
                            let garde = match intervention {
                                Some(i) => {
                                    format!("*Avant la fin de ton message : {i}*\n\n{garde}")
                                }
                                None => garde,
                            };
                            memory.add_message(conversation, "assistant", &garde)?;
                            memory.set_meta(CLE_EN_COURS, "")?;
                            disc.fil.tours.push((said, garde));
                            if let Some(e) = disc.eveil.as_mut() {
                                e.elle_a_parle(&answer);
                            }
                            // Une réponse arrêtée en route n'apprend rien.
                            if !stats.interrompue {
                                dernier_echange = Some((text.clone(), answer.clone()));
                            }
                            emit(Event::Answer {
                                text: answer,
                                prompt_tokens: stats.prompt_tokens,
                                prompt_tps: stats.prompt_tps,
                                gen_tps: stats.gen_tps,
                                ctx_used: stats.ctx_used,
                                ctx_max,
                                memories_used: found.len(),
                                extracts_used: extracts.len(),
                                question: text.clone(),
                                expert,
                                id,
                                interrompue: stats.interrompue,
                            });
                            if stats.tronquee {
                                emit(Event::Info {
                                    message: "Ma réponse a été coupée, elle était trop longue : \
                                              dis « continue » et je reprends."
                                        .into(),
                                });
                            } else if stats.repetee {
                                emit(Event::Info {
                                    message: "Je me répétais sans fin : j'ai arrêté ma réponse. \
                                              Repose-moi la question si elle est incomplète."
                                        .into(),
                                });
                            }
                        }
                        // Traité à part, dès l'envoi (voir `AgentHandle::send`).
                        Request::Stop => {}
                        Request::Reset => {
                            // Nouvelle discussion : l'ancienne sera relue à un moment calme.
                            disc.fil = Fil::default();
                            suites.clear();
                            if let Some(t) = tools.as_mut() {
                                t.nouvelle_discussion();
                            }
                            disc.groupes = contexte::groupes_de_depart(session.n_ctx());
                            disc.declarer(&mut session, tools.as_deref());
                            deleguees.clear();
                            dernier_echange = None;
                            if !memory.messages(conversation)?.is_empty() {
                                conversation = memory.new_conversation()?;
                            }
                            emit(Event::Info {
                                message: "Nouvelle discussion ; mes souvenirs restent.".into(),
                            });
                            prechauffer(&mut session);
                        }
                        Request::ListConversations { query } => {
                            emit(Event::Conversations {
                                items: memory.conversations(query.as_deref().unwrap_or(""), 200)?,
                                courante: conversation,
                            });
                        }
                        Request::OpenConversation { id } => {
                            let messages = memory.messages(id)?;
                            if messages.is_empty() {
                                anyhow::bail!("cette conversation n'existe plus");
                            }
                            if id != conversation {
                                conversation = id;
                                suites.clear();
                                if let Some(t) = tools.as_mut() {
                                    t.nouvelle_discussion();
                                }
                                disc.fil = Fil {
                                    resume: String::new(),
                                    tours: tours(&messages),
                                };
                                disc.groupes = contexte::groupes_de_depart(session.n_ctx());
                                deleguees.clear();
                                dernier_echange = None;
                            }
                            emit(Event::Conversation {
                                id,
                                messages,
                                elements: contexte::lire_poses(&memory, id),
                            });
                            disc.reconstruire(&mut session, tools.as_deref(), emit);
                            prechauffer(&mut session);
                        }
                        Request::DeleteConversation { id } => {
                            if id == conversation {
                                anyhow::bail!(
                                    "c'est la conversation ouverte : commence une nouvelle \
                                     discussion d'abord"
                                );
                            }
                            memory.delete_conversation(id)?;
                            emit(Event::Conversations {
                                items: memory.conversations("", 200)?,
                                courante: conversation,
                            });
                        }
                        Request::ListSavoir => emit(savoir(&memory, &disc.charte, &registre)?),
                        Request::DeleteDocument { id } => {
                            memory.delete_document(id)?;
                            emit(savoir(&memory, &disc.charte, &registre)?);
                        }
                        Request::AnnulerTache { id } => {
                            let mut t = crate::outils_agent::lire_taches(&memory);
                            if t.annuler(id) {
                                crate::outils_agent::sauver_taches(&memory, &t)?;
                            }
                            emit(savoir(&memory, &disc.charte, &registre)?);
                        }
                        Request::Sauvegarder => {
                            let copie = memory.sauvegarder(&cfg.vault_dir())?;
                            emit(Event::Info {
                                message: format!("Coffre copié et vérifié : {}", copie.display()),
                            });
                        }
                        Request::ListMemories { query } => {
                            let items = match query.as_deref().map(str::trim) {
                                Some(q) if !q.is_empty() => memory.search_text(q, 100)?,
                                _ => memory.list_memories(200)?,
                            };
                            emit(Event::Memories { items });
                        }
                        Request::Forget { id } => {
                            memory.delete_memory(id)?;
                            emit(Event::Memories {
                                items: memory.list_memories(200)?,
                            });
                        }
                        Request::Remember { text } => {
                            let emb = match embedder.as_mut() {
                                Some(e) => Some(e.embed(&text)?),
                                None => None,
                            };
                            memory.add_memory(MemoryKind::Fait, &text, 4, None, emb.as_deref())?;
                            emit(Event::Memories {
                                items: memory.list_memories(200)?,
                            });
                        }
                        Request::AddDocument { name, bytes } => {
                            let scan =
                                crate::scan::Scan::detecter(std::path::Path::new(&name), &bytes);
                            if let Some(scan) = scan {
                                let Some((cle, empreinte)) =
                                    docs::cle_nouvelle(&memory, &name, &bytes)?
                                else {
                                    emit(Event::Info {
                                        message: format!(
                                            "« {name} » est déjà dans ma base de savoir."
                                        ),
                                    });
                                    return Ok(());
                                };
                                let n = scan.pages();
                                if n > crate::scan::PAGES_MAX {
                                    anyhow::bail!(
                                        "« {name} » est scanné et compte {n} pages : je peux en lire \
                                         {} à la fois, découpe-le",
                                        crate::scan::PAGES_MAX
                                    );
                                }
                                scans.retain(|s| s.cle != cle);
                                scans.push_back(LectureScan {
                                    nom: name.clone(),
                                    cle,
                                    empreinte,
                                    scan,
                                    page: 0,
                                    texte: String::new(),
                                    manquees: 0,
                                });
                                emit(Event::Info {
                                    message: format!(
                                        "« {name} » est un document scanné ({n} pages). Je le lis page \
                                         par page ; tu peux continuer à me parler pendant ce temps."
                                    ),
                                });
                                return Ok(());
                            }
                            let message = match docs::add_bytes(
                                &mut memory,
                                embedder.as_mut(),
                                &name,
                                &bytes,
                            )? {
                                Some(n) => {
                                    format!("« {name} » ajouté à ma base de savoir ({n} morceaux).")
                                }
                                None => format!("« {name} » est déjà dans ma base de savoir."),
                            };
                            emit(Event::Info { message });
                        }
                        Request::Journal { genre, detail } => {
                            memory.journal_add(&genre, &detail)?;
                        }
                        Request::ListJournal { genre } => {
                            emit(Event::Journal {
                                items: memory.journal(genre.as_deref(), 300)?,
                            });
                        }
                        Request::Avis {
                            question,
                            reponse,
                            bon,
                            correction,
                        } => {
                            let c = correction
                                .as_deref()
                                .map(str::trim)
                                .filter(|c| !c.is_empty());
                            memory.add_avis(&question, &reponse, bon, c)?;
                            esprit.avis(&memory, &reponse, bon)?;
                        }
                        Request::Evoluer => {}
                        Request::Brouillon { texte, voix } => {
                            if texte.trim().is_empty() {
                                // Abandonné : le prochain message sera un autre.
                                intervenue = None;
                                return Ok(());
                            }
                            // Une fois par message suffit ; un début plus complet suit déjà
                            // (`annulee`) ; une réponse déléguée manque encore au contexte.
                            if !cfg.fenetre.interventions
                                || annulee
                                || intervenue.is_some()
                                || !deleguees.is_empty()
                                || !contexte::assez_dit(&texte)
                                || !signaux.debut_fond()
                            {
                                return Ok(());
                            }
                            derniere_activite = Instant::now();
                            if entete
                                .as_ref()
                                .is_none_or(|(_, t)| t.elapsed() > Duration::from_secs(120))
                            {
                                entete = Some((note_date(), Instant::now()));
                            }
                            let debut = &entete.as_ref().expect("posé juste avant").0;
                            let t0 = Instant::now();
                            let avis = session.sonder(
                                &format!("{debut}\n\n{}", texte.trim()),
                                CONSIGNE_INTERVENIR,
                                80,
                                &signaux.arret,
                            )?;
                            tracing::debug!(
                                "début de message lu en {} ms",
                                t0.elapsed().as_millis()
                            );
                            if let Some(i) = avis.as_deref().and_then(contexte::intervention) {
                                intervenue = Some(i.clone());
                                emit(Event::Intervention { texte: i, voix });
                            }
                        }
                        Request::CoupDOeil { image, consigne } => {
                            // Un regard de l'avatar ne fait jamais attendre Jérémie.
                            if !signaux.debut_fond() {
                                emit(Event::CoupDOeil {
                                    reponse: String::new(),
                                });
                                return Ok(());
                            }
                            if vision.is_none() {
                                session.faire_place(PLACE_IMAGE);
                            }
                            load_vision(&mut vision)?;
                            let expert = expert_actif.take();
                            if let Some(i) = expert {
                                session.clear_lora(&mut experts[i].1)?;
                            }
                            let r = session.a_part(
                                &disc.charte,
                                &[],
                                0.7,
                                Some(Arc::clone(&signaux.arret)),
                                |s| {
                                    s.ask_with_images(
                                        vision.as_mut().expect("chargé juste avant"),
                                        &[ImageInput::Bytes(&image)],
                                        &consigne,
                                        300,
                                        |_| {},
                                    )
                                },
                            );
                            // Toujours répondre : l'avatar attend la fin de son regard.
                            let reponse = match r {
                                Ok((r, stats)) if !stats.interrompue => r,
                                Ok(_) => String::new(),
                                Err(e) => {
                                    tracing::warn!("coup d'œil : {e:#}");
                                    String::new()
                                }
                            };
                            emit(Event::CoupDOeil { reponse });
                        }
                        Request::Meta { key } => {
                            emit(Event::Meta {
                                value: memory.meta(&key)?,
                                key,
                            });
                        }
                        // Seuls ses habitudes, son empreinte vocale et ce qui touche à la voix
                        // et aux sons d'Embryon s'écrivent ainsi.
                        Request::SetMeta { key, value }
                            if key.starts_with("habitudes_")
                                || key.starts_with("sons_")
                                || matches!(key.as_str(), "empreinte_vocale" | "voix_allure") =>
                        {
                            memory.set_meta(&key, &value)?
                        }
                        Request::SetMeta { .. } => {}
                        Request::Facteur {
                            source,
                            texte,
                            valable_min,
                            evenement,
                        } => {
                            embryon_esprit::poser_facteur(
                                &memory,
                                &source,
                                &texte,
                                Some(valable_min),
                                evenement,
                            )?;
                        }
                        Request::Quit => return Err(anyhow::anyhow!("__quit__")),
                        Request::Unlock { .. }
                        | Request::Create { .. }
                        | Request::NouvelleNaissance { .. }
                        | Request::Recover { .. } => emit(Event::Info {
                            message: "Le coffre est déjà ouvert.".into(),
                        }),
                    }
                    Ok(())
                })();
                if let Err(e) = outcome {
                    if e.to_string() == "__quit__" {
                        // Relire ce qui ne l'a pas encore été, pour en garder les souvenirs.
                        if let Some(i) = expert_actif.take() {
                            let _ = session.clear_lora(&mut experts[i].1);
                        }
                        if memory.reviewed_until(conversation)? == 0
                            && memory.messages(conversation)?.is_empty()
                        {
                            break;
                        }
                        emit(Event::Progress {
                            message: "Je relis notre conversation pour m'en souvenir…".into(),
                        });
                        match souvenirs::extract(
                            &mut session,
                            &memory,
                            embedder.as_mut(),
                            conversation,
                            None,
                        ) {
                            Ok(r) => {
                                // Tout de suite : le PC peut être éteint avant un moment calme,
                                // et l'ancienne valeur d'un fait corrigé resterait à côté.
                                if let Some(e) = embedder.as_mut().filter(|_| !r.is_empty()) {
                                    let stop = Arc::new(AtomicBool::new(false));
                                    if let Err(e) =
                                        souvenirs::consolider(&mut session, &memory, e, stop)
                                    {
                                        tracing::warn!("rangement à la fermeture : {e:#}");
                                    }
                                }
                                retained = r;
                            }
                            // Elle reste à relire : ce sera fait au prochain moment calme.
                            Err(e) => tracing::warn!("relecture à la fermeture : {e:#}"),
                        }
                        break;
                    }
                    let message = format!("{e:#}");
                    tracing::warn!("demande en échec : {message}");
                    if id_message.is_some() {
                        memory.set_meta(CLE_EN_COURS, "")?;
                    }
                    emit(match id_message {
                        Some(id) => {
                            // Contexte peut-être à moitié écrit : refait au prochain message.
                            session.reset();
                            Event::Echec { id, message }
                        }
                        None => Event::Error { message },
                    });
                }
                // Création d'image ou de vidéo demandée : libérer la carte graphique.
                if let Some(t) = tools.as_mut() {
                    travaux = t.travaux_gpu();
                    if !travaux.is_empty() {
                        etat = Some(session.sauver());
                        break;
                    }
                }
            }
            // Veille (Embryon est curieuse) : modèle encore chargé, navigateur en lecture seule.
            if evoluer && cfg.evolution.veille && signaux.debut_fond() {
                if let Some(t) = tools.as_mut() {
                    // Sujets de la journée : jamais dans le journal technique, en clair.
                    let progres = |m: &str| tracing::trace!("{m}");
                    match crate::veille::veiller(
                        cfg,
                        &mut session,
                        &mut memory,
                        embedder.as_mut(),
                        t.as_mut(),
                        &signaux.arret,
                        &progres,
                    ) {
                        Ok(v) if !v.is_empty() => emit(Event::Info {
                            message: format!(
                                "Cette nuit, je me suis renseignée sur : {}.",
                                v.join(", ")
                            ),
                        }),
                        Ok(_) => {}
                        Err(e) => tracing::warn!("veille : {e:#}"),
                    }
                }
            }
        }

        if replacer {
            drop(second.take());
            drop(model);
            n_ctx = None;
            continue;
        }
        if evoluer {
            // Jérémie a écrit pendant la veille : lui répondre d'abord, s'entraîner plus tard.
            if !signaux.debut_fond() {
                derniere_activite = Instant::now();
                continue;
            }
            drop(second.take());
            drop(model);
            emit(Event::Info {
                message: "Je profite du calme pour m'entraîner (code, ce que tu m'as appris)… \
                          Écris-moi quand tu veux : je m'arrête dès que tu reviens."
                    .into(),
            });
            let progres = |m: &str| tracing::info!("évolution : {m}");
            let r = crate::evolution::seance_nuit(&crate::evolution::Seance {
                cfg,
                engine: &engine,
                memoire: Some(&memory),
                arret: &signaux.arret,
                progres: &progres,
                sans_entrainement: false,
                exercices: None,
                banc_code: None,
                base: None,
                duree: None,
            });
            // Interrompue ou en échec : elle reprend au prochain moment calme de la nuit.
            let finie = r.is_ok() && !signaux.arret.load(Ordering::SeqCst);
            noter_seance(&memory, finie);
            // La place sur la carte a pu changer : la taille du contexte est choisie de nouveau.
            n_ctx = None;
            // Les leçons de la séance se retrouvent dès le prochain message.
            if let Some(e) = embedder.as_mut() {
                if let Err(e) = prepare_index(cfg, &mut memory, e) {
                    tracing::warn!("index de la mémoire : {e:#}");
                }
            }
            match r {
                Ok(r) => emit(Event::Info { message: r.resume }),
                Err(e) => emit(Event::Error {
                    message: format!("séance d'évolution : {e:#}"),
                }),
            }
            derniere_activite = Instant::now();
            continue;
        }
        if travaux.is_empty() {
            emit(Event::Closed { retained });
            return Ok(());
        }
        // Carte graphique libérée : le modèle est déchargé pendant les travaux.
        drop(second.take());
        drop(model);
        emit(Event::Progress {
            message: "Carte graphique libérée pour la création…".into(),
        });
        for t in travaux {
            suites.extend(t());
        }
        // Une image à refaire, puis une autre… : elle s'arrête d'elle-même après trois
        // essais, et Jérémie juge.
        if suites.iter().any(|s| s.reagir) {
            reactions_de_suite += 1;
            if reactions_de_suite > 3 {
                suites.iter_mut().for_each(|s| s.reagir = false);
            }
        }
        emit(Event::Progress {
            message: "Je reprends ma place sur la carte graphique…".into(),
        });
    }
}

/// Ce qu'Embryon se demande devant un message inachevé.
const CONSIGNE_INTERVENIR: &str = "(Pour toi, pas écrit par Jérémie : il n'a pas fini, voilà \
seulement le début de son message. L'interrompre doit lui rendre service tout de suite : il part \
sur un malentendu ou une erreur importante, ou tu as déjà la réponse exacte à ce qu'il cherche. \
Si tu hésites, si c'est un détail ou s'il manque la suite pour comprendre, laisse-le finir. \
Réponds seulement RIEN pour le laisser finir, sinon la seule phrase, courte, à lui dire \
maintenant.)";

fn note_date() -> String {
    format!(
        "(Pour toi, pas écrit par Jérémie : nous sommes le {}, il est {}.)",
        contexte::jour(chrono::Local::now().date_naive()),
        chrono::Local::now().format("%H:%M")
    )
}

/// Numéros des réponses qu'Embryon commence d'elle-même, loin de ceux des messages.
const SUITES: u64 = 1 << 50;

/// Message auquel Embryon est en train de répondre : (conversation, texte).
const CLE_EN_COURS: &str = "message_en_cours";

/// Au lancement : range dans sa conversation le message dont la réponse a été coupée par un
/// arrêt brutal (coupure de courant, programme arrêté de force). Rend cette conversation.
fn recuperer_echange_coupe(memory: &Memory) -> Result<Option<i64>> {
    let Some(v) = memory.meta(CLE_EN_COURS)?.filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    let mut coupee = None;
    if let Ok((conversation, said)) = serde_json::from_str::<(i64, String)>(&v) {
        memory.add_message(conversation, "user", &said)?;
        memory.add_message(
            conversation,
            "assistant",
            "[réponse coupée : je me suis arrêtée brusquement]",
        )?;
        coupee = Some(conversation);
    }
    memory.set_meta(CLE_EN_COURS, "")?;
    Ok(coupee)
}

/// Fait la prochaine tâche de fond due (une à la fois), et ne prévient Jérémie que s'il
/// y a du nouveau.
fn tache_de_fond(
    session: &mut ChatSession<'_>,
    memory: &mut Memory,
    embedder: Option<&mut embryon_llm::Embedder<'_>>,
    tools: &mut dyn ToolBox,
    arret: &Arc<AtomicBool>,
    emit: &dyn Fn(Event),
) -> Result<()> {
    use embryon_evolution::taches;
    let maintenant = chrono::Local::now();
    let mut liste = crate::outils_agent::lire_taches(memory);
    let Some(t) = liste.due(maintenant) else {
        return Ok(());
    };
    let permis = crate::veille::outils_lecture(tools);
    if permis.is_empty() {
        return Ok(());
    }
    let mut embedder = embedder;
    let consigne = taches::consigne(&t);
    let trouve = session.a_part(
        embryon_evolution::veille::SYSTEME_RECHERCHE,
        &permis,
        0.3,
        Some(Arc::clone(arret)),
        |s| crate::veille::chercher(s, tools, &consigne, arret),
    );
    let trouve = match trouve {
        Ok(t) => t,
        Err(e) => {
            // Ni acharnement chaque minute, ni silence quand elle renonce.
            if liste.echouee(t.id, maintenant) {
                emit(Event::Info {
                    message: format!(
                        "Je n'arrive pas à faire la tâche n° {} ({}) : {e:#}. {}",
                        t.id,
                        t.consigne,
                        if t.frequence == taches::Frequence::UneFois {
                            "Je l'abandonne ; redemande-la-moi si elle compte encore."
                        } else {
                            "Je réessaierai à son prochain tour."
                        }
                    ),
                });
            }
            crate::outils_agent::sauver_taches(memory, &liste)?;
            return Err(e);
        }
    };
    crate::veille::ranger_sources(memory, embedder.as_deref_mut(), &trouve.sources);
    let r = trouve.reponse;
    if arret.load(Ordering::SeqCst) {
        return Ok(()); // interrompue : refaite plus tard
    }
    let cr = taches::compte_rendu(&r);
    if let Some(c) = &cr {
        emit(Event::Info {
            message: format!("Tâche n° {} ({}) :\n{c}", t.id, t.consigne),
        });
        crate::docs::add_text(
            memory,
            embedder,
            &format!("tache:{}", t.id),
            &format!("Tâche n° {} : {}", t.id, t.consigne),
            &format!(
                "{} — {}\n\n{c}",
                t.consigne,
                maintenant.format("%d/%m/%Y %H:%M")
            ),
        )?;
    }
    let _ = memory.journal_add(
        "tache",
        &format!(
            "n° {} : {}",
            t.id,
            if cr.is_some() {
                "du nouveau"
            } else {
                "rien de nouveau"
            }
        ),
    );
    liste = crate::outils_agent::lire_taches(memory);
    liste.faite(t.id, cr.as_deref().unwrap_or(""), maintenant);
    crate::outils_agent::sauver_taches(memory, &liste)
}

/// Compte les langages de programmation cités dans une demande (ceux qu'Embryon ne
/// sait pas encore exécuter) et, si la séance de la nuit a décidé d'en proposer un,
/// rend la note à ajouter à la demande (une seule fois).
fn initiative(cfg: &Config, memory: &Memory, text: &str) -> Option<String> {
    use crate::evolution::{langages_connus, META_BESOINS, META_INITIATIVE};
    use embryon_evolution::langages::{self, Besoins};
    let connus = langages_connus(cfg);
    if !langages::reperer(text).is_empty() {
        let mut b: Besoins = memory
            .meta(META_BESOINS)
            .ok()
            .flatten()
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default();
        b.noter(text, &aujourdhui(), &connus);
        if let Ok(j) = serde_json::to_string(&b) {
            let _ = memory.set_meta(META_BESOINS, &j);
        }
    }
    let id = memory
        .meta(META_INITIATIVE)
        .ok()
        .flatten()
        .filter(|i| !i.is_empty())?;
    let _ = memory.set_meta(META_INITIATIVE, "");
    if connus.contains(&id) {
        return None;
    }
    Some(format!(
        "\n\n[Note pour toi, pas de Jérémie : il te parle souvent de {} et tu ne sais pas encore \
         exécuter ce langage dans ton bac à sable. Après ta réponse, propose-lui en une phrase de \
         l'apprendre. S'il accepte, cherche toi-même sur le web un interpréteur ou compilateur open \
         source qui produit du WebAssembly WASI et ses exercices MultiPL-E, puis appelle \
         apprendre_langage : il lui montrera la recette et n'installera rien sans son accord.]",
        langages::nom_repere(&id)
    ))
}

/// Elle écrit son premier souvenir ; sans effet hors d'une naissance. En cas d'échec ou si
/// l'utilisateur revient, la naissance reste ouverte et ce sera refait.
fn finir_naissance(
    disc: &mut Discussion,
    session: &mut ChatSession<'_>,
    memory: &Memory,
    tools: Option<&dyn ToolBox>,
    embedder: Option<&mut embryon_llm::Embedder<'_>>,
    signaux: &Signaux,
    emit: &dyn Fn(Event),
) {
    let Some(e) = disc.eveil.as_mut() else { return };
    let finie = match e.raconter(session, memory, embedder, &disc.charte, &signaux.arret) {
        Ok(finie) => finie,
        Err(err) => {
            tracing::warn!("premier souvenir : {err:#}");
            false
        }
    };
    if finie {
        emit(Event::Naissance { phase: e.phase() });
    }
    // L'invite ne parle plus de naissance, ou y penser a vidé le contexte.
    if finie || (session.ctx_used() == 0 && !disc.fil.vide()) {
        disc.reconstruire(session, tools, &|_| {});
    }
}

/// Leurs derniers échanges, toutes conversations confondues.
fn derniers_tours(memory: &Memory) -> Result<Vec<(String, String)>> {
    let mut messages = Vec::new();
    for c in memory.messages_depuis(0)?.into_iter().rev().take(12).rev() {
        if messages.last() != Some(&c.1) {
            messages.push(c.1);
        }
    }
    let mut v = Vec::new();
    for c in messages {
        v.extend(tours(&memory.messages(c)?));
    }
    Ok(v.split_off(v.len().saturating_sub(6)))
}

/// Échanges (Jérémie, Embryon) d'une conversation enregistrée.
fn tours(messages: &[embryon_memory::StoredMessage]) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = Vec::new();
    for m in messages {
        match m.role.as_str() {
            "user" => v.push((m.content.clone(), String::new())),
            "assistant" => match v.last_mut() {
                Some((_, r)) if r.is_empty() => r.clone_from(&m.content),
                // Elle a parlé d'elle-même ensuite (image regardée…).
                Some((_, r)) => r.push_str(&format!("\n\n{}", m.content)),
                None => {}
            },
            _ => {}
        }
    }
    // Un message resté sans réponse (panne) casserait l'alternance.
    v.retain(|(_, r)| !r.is_empty());
    v
}

/// Ce qu'Embryon a appris et ce dont elle s'occupe.
fn savoir(memory: &Memory, charte: &str, registre: &Registre) -> Result<Event> {
    Ok(Event::Savoir {
        documents: memory.list_documents()?,
        taches: crate::outils_agent::lire_taches(memory).liste,
        experts: registre
            .experts
            .iter()
            .filter(|e| e.courante().is_some())
            .map(|e| ExpertInfo {
                id: e.id.clone(),
                domaine: e.domaine.clone(),
                versions: e.historique.len(),
                utilisations: e.utilisations,
            })
            .collect(),
        charte: charte.to_owned(),
    })
}

/// Séances commencées au plus dans une même nuit.
const SEANCES_MAX: u32 = 3;

/// Note la séance de cette nuit : finie, ou à reprendre (trois essais au plus).
fn noter_seance(memory: &Memory, finie: bool) {
    let jour = aujourdhui();
    let essais = memory
        .meta("evolution_essais")
        .ok()
        .flatten()
        .and_then(|v| v.strip_prefix(&format!("{jour}:"))?.parse::<u32>().ok())
        .unwrap_or(0)
        + 1;
    let _ = memory.set_meta("evolution_essais", &format!("{jour}:{essais}"));
    if finie || essais >= SEANCES_MAX {
        let _ = memory.set_meta("evolution_derniere", &jour);
    }
}

/// Un document scanné en cours de lecture.
struct LectureScan {
    nom: String,
    cle: String,
    empreinte: String,
    scan: crate::scan::Scan,
    /// Prochaine page à lire.
    page: usize,
    texte: String,
    /// Pages dont l'image n'a pas pu être lue.
    manquees: usize,
}

/// Lit la page suivante d'un document scanné. Rend vrai quand il est fini et rangé.
fn lire_scan(
    l: &mut LectureScan,
    session: &mut ChatSession<'_>,
    vision: &mut Vision,
    memory: &mut Memory,
    embedder: Option<&mut embryon_llm::Embedder<'_>>,
    arret: &Arc<AtomicBool>,
    emit: &dyn Fn(Event),
) -> Result<bool> {
    let total = l.scan.pages();
    if l.page < total {
        emit(Event::Progress {
            message: format!("Je lis « {} » : page {} sur {total}…", l.nom, l.page + 1),
        });
        match l.scan.lire(l.page, session, vision, Arc::clone(arret)) {
            Ok(None) => return Ok(false), // Jérémie parle : cette page sera relue ensuite.
            Ok(Some(t)) => {
                if !t.trim().is_empty() {
                    l.texte
                        .push_str(&format!("[Page {}]\n{}\n\n", l.page + 1, t.trim()));
                }
            }
            Err(e) => {
                tracing::warn!("page {} du document scanné : {e:#}", l.page + 1);
                l.manquees += 1;
                if l.manquees == total {
                    return Err(e);
                }
            }
        }
        l.page += 1;
        if l.page < total {
            return Ok(false);
        }
    }
    if l.texte.is_empty() {
        anyhow::bail!("je n'y vois aucun texte");
    }
    let n = docs::store(memory, embedder, &l.cle, &l.nom, &l.empreinte, &l.texte)?;
    let reste = match l.manquees {
        0 => String::new(),
        m => format!(" {m} page(s) sont restées illisibles."),
    };
    emit(Event::Info {
        message: format!(
            "J'ai lu « {} » en entier et je l'ai ajouté à ma base de savoir ({n} morceaux).{reste}",
            l.nom
        ),
    });
    Ok(true)
}

/// Vrai si c'est le moment d'une séance d'évolution : activée, la nuit (heures
/// réglables), personne depuis un moment, et pas déjà faite aujourd'hui.
fn moment_d_evoluer(cfg: &Config, memory: &Memory, derniere_activite: Instant) -> bool {
    let ev = &cfg.evolution;
    if !ev.active || derniere_activite.elapsed() < Duration::from_secs(ev.inactivite_min * 60) {
        return false;
    }
    let heure = chrono::Timelike::hour(&chrono::Local::now());
    if !dans_la_nuit(heure, ev.nuit_debut, ev.nuit_fin) {
        return false;
    }
    memory.meta("evolution_derniere").ok().flatten().as_deref() != Some(aujourdhui().as_str())
}

/// L'heure est-elle dans [debut, fin) ? (gère les plages qui passent minuit : 22 → 6).
fn dans_la_nuit(heure: u32, debut: u32, fin: u32) -> bool {
    if debut <= fin {
        heure >= debut && heure < fin
    } else {
        heure >= debut || heure < fin
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_texte_qui_n_avance_plus_n_est_pas_poursuivi() {
        // Presque pareil à chaque fois : jamais répété exactement.
        let rond: String = (0..200)
            .map(|i| {
                format!("Je regarde encore une fois la page de la bibliothèque pour y lire la même chose, essai {i}. ")
            })
            .collect();
        assert!(peu_de_neuf(&rond));
        let table: String = (1..900)
            .map(|i| format!("{i} fois 7 font {}\n", i * 7))
            .collect();
        assert!(!peu_de_neuf(&table));
        let suite: String = (0..2000)
            .map(|i| format!("mot{} ", i * 37 % 1009))
            .collect();
        assert!(!peu_de_neuf(&suite));
    }

    #[test]
    fn le_contexte_suit_la_place_libre() {
        const MO: usize = 1 << 20;
        // Une pointe d'une minute ne change rien ; deux minutes de suite, si.
        assert_eq!(contexte_adapte(32_768, 650 * MO, 1, 0), None);
        assert_eq!(contexte_adapte(32_768, 650 * MO, 2, 0), Some(24_576));
        assert_eq!(contexte_adapte(24_576, 700 * MO, 2, 0), Some(16_384));
        assert_eq!(contexte_adapte(8_192, 0, 9, 0), None);
        // Les paliers ne rendraient pas assez : le contexte reste entier, des experts partent.
        assert_eq!(contexte_adapte(32_768, 450 * MO, 9, 0), None);
        assert!(!paliers_suffisent(16_384, 600 * MO) && paliers_suffisent(32_768, 600 * MO));
        // La place revient : il reprend sa taille, par paliers.
        assert_eq!(contexte_adapte(8_192, 1_300 * MO, 0, 9), None);
        assert_eq!(contexte_adapte(8_192, 1_300 * MO, 0, 10), Some(16_384));
        assert_eq!(contexte_adapte(16_384, 1_300 * MO, 0, 10), Some(24_576));
        assert_eq!(contexte_adapte(24_576, 1_300 * MO, 0, 10), Some(32_768));
        assert_eq!(contexte_adapte(32_768, 9_000 * MO, 0, 99), None);
        // L'assistant attend le contexte entier, et ne repart pas dès qu'une image arrive.
        assert!(!contexte_entier(0, 16_384) && contexte_entier(0, 32_768));
        const { assert!(PLACE_ASSISTANT - (400 << 20) > PLACE_IMAGE) };
        // Un palier de plus ne le fait pas raccourcir ensuite.
        const { assert!(PLACE_CONTEXTE - GAIN_PALIER > PLACE_SERREE) };
        // Entre les deux seuils, rien ne bouge : pas d'aller-retour.
        assert_eq!(contexte_adapte(16_384, 850 * MO, 9, 0), None);
    }

    fn message() -> Request {
        Request::Send {
            text: "a".into(),
            image: None,
            id: 1,
            contexte: None,
        }
    }

    #[test]
    fn message_coupe_par_un_arret_retrouve() {
        let d = tempfile::tempdir().unwrap();
        let kdf = embryon_memory::KdfParams::insecure_for_tests();
        let (v, _) = Vault::create(d.path(), "mot de passe", kdf).unwrap();
        let m = Memory::open(&v).unwrap();
        let c = m.new_conversation().unwrap();
        m.set_meta(
            CLE_EN_COURS,
            &serde_json::to_string(&(c, "Bonjour")).unwrap(),
        )
        .unwrap();
        recuperer_echange_coupe(&m).unwrap();
        recuperer_echange_coupe(&m).unwrap();
        let messages = m.messages(c).unwrap();
        assert_eq!(messages.len(), 2, "une seule fois");
        assert_eq!(messages[0].content, "Bonjour");
    }

    #[test]
    fn un_message_en_attente_passe_avant_le_travail_de_fond() {
        let s = Signaux::default();
        assert!(s.debut_fond());
        s.envoi(&message());
        assert!(s.arret.load(Ordering::SeqCst));
        assert!(!s.debut_fond(), "le signal ne doit pas être effacé");
        assert!(s.arret.load(Ordering::SeqCst));
        assert!(!s.recue(&message()));
        assert!(s.debut_fond());
        // Le journal et l'avatar n'interrompent rien.
        s.envoi(&Request::Meta { key: "x".into() });
        assert!(s.debut_fond());
    }

    #[test]
    fn stop_vaut_pour_ce_qui_est_deja_envoye() {
        let s = Signaux::default();
        s.envoi(&message());
        s.envoi(&message());
        s.envoi(&Request::Stop);
        s.envoi(&message());
        assert!(s.recue(&message()));
        assert!(s.recue(&message()));
        assert!(!s.recue(&message()));
        assert!(!s.stop.load(Ordering::SeqCst));
    }

    #[test]
    fn plages_horaires() {
        assert!(dans_la_nuit(3, 1, 6));
        assert!(!dans_la_nuit(6, 1, 6));
        assert!(dans_la_nuit(23, 22, 6));
        assert!(dans_la_nuit(2, 22, 6));
        assert!(!dans_la_nuit(12, 22, 6));
    }
}
