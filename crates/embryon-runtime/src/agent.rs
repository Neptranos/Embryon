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

use anyhow::{Context, Result};
use embryon_core::{Config, ModelSpec};
use embryon_evolution::aiguilleur::Aiguilleur;
use embryon_evolution::registre::{aujourdhui, Registre};
use embryon_llm::{
    ChatSession, ContextePlein, Engine, ExpertsRam, ImageInput, LlamaLoraAdapter, LoadOptions,
    Poids, SessionOptions, Vision, COUCHES_MAX,
};
use embryon_memory::{KdfParams, Memory, MemoryKind, UnlockError, Vault};

use crate::contexte::{self, Fil};
use crate::index::{load_embedder_model, prepare_index, sens};
use crate::naissance::Eveil;
use crate::notes::{self, Notes};
use crate::outils::{ToolBox, ToolOutput, MAX_ETAPES};
use crate::{docs, souvenirs};

mod deja_donne;
mod discussion;
mod fond;
mod messages;
mod place;
mod signaux;

use discussion::*;
use fond::*;
pub use messages::{Event, ExpertInfo, Request};
use place::*;
use signaux::*;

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
    // Partagé avec la garde de la chaleur, qui parle pendant un calcul.
    let partage = Arc::new(std::sync::Mutex::new(emit));
    let faible = Arc::downgrade(&partage);
    let emit = move |e: Event| (partage.lock().unwrap_or_else(|p| p.into_inner()))(e);
    std::thread::Builder::new()
        .name("embryon-agent".into())
        .spawn(move || {
            embryon_llm::chaleur::surveiller(move |etat| {
                if let Some(f) = faible.upgrade() {
                    f.lock().unwrap_or_else(|p| p.into_inner())(Event::Chaleur { etat });
                }
            });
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
            | Request::Present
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

/// Copie du coffre, si la dernière date de plus de 20 h, et deuxième copie sur un autre
/// disque si elle est réglée. Un échec n'empêche pas de discuter.
fn sauvegarder(cfg: &Config, memory: &Memory, emit: &dyn Fn(Event)) {
    if let Err(e) =
        memory.sauvegarder_et_copier(&cfg.vault_dir(), cfg.memory.copie_sauvegardes.as_deref())
    {
        tracing::warn!("sauvegarde du coffre : {e:#}");
        emit(Event::Info {
            // Dit ce qui manque : la copie du coffre, ou seulement la deuxième.
            message: format!("Sauvegarde de mon coffre : {e:#}"),
        });
    }
}

/// Silence avant d'écrire la note d'un échange : s'il enchaîne, elle ne fait rien.
const AVANT_NOTE: Duration = Duration::from_secs(4);

/// La seconde copie peut viser un disque en ligne qui ne répond plus : la fermeture n'attend pas
/// davantage. Une copie coupée n'est jamais prise pour bonne ; elle est refaite à l'ouverture.
const COPIE_MAX: Duration = Duration::from_secs(10);
/// Entre deux copies pendant la naissance.
const COPIE_EVEIL: Duration = Duration::from_secs(5 * 60);

/// Copie du coffre s'il a changé depuis la dernière : à la fermeture et à la fin de la naissance.
/// Sans cela, la copie du premier jour daterait d'avant le premier message.
fn sauvegarder_changements(cfg: &Config, memory: &Memory, attendre: Duration) {
    let debut = Instant::now();
    match memory.sauvegarder_si_change(&cfg.vault_dir()) {
        Ok(None) => return,
        Ok(Some(_)) => {}
        Err(e) => {
            tracing::warn!("sauvegarde du coffre : {e:#}");
            return;
        }
    }
    if let Some(d) = cfg.memory.copie_sauvegardes.clone() {
        let coffre = cfg.vault_dir();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let r = embryon_memory::sauvegarde::copier(&coffre, &d);
            if let Err(e) = &r {
                tracing::warn!("deuxième copie du coffre : {e:#}");
            }
            let _ = tx.send(());
            drop(r);
        });
        if !attendre.is_zero() && rx.recv_timeout(attendre).is_err() {
            tracing::warn!("deuxième copie du coffre : trop longue, remise à plus tard");
        }
    }
    tracing::info!(
        "coffre sauvegardé en {:.1} s",
        debut.elapsed().as_secs_f32()
    );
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

/// Née sans que son prénom ait été dit : elle le lui demande, une fois.
fn demander_prenom(disc: &Discussion, suites: &mut VecDeque<crate::outils::Suite>) {
    let inconnu = (disc.eveil.as_ref())
        .is_some_and(|e| e.phase() == embryon_naissance::Phase::Nee && !e.connait_son_prenom());
    if inconnu {
        suites.push_back(crate::outils::Suite {
            note: "tu ne sais pas encore comment s'appelle la personne qui est là. \
                   Demande-lui son prénom, simplement, à ta façon."
                .into(),
            reagir: true,
            ..Default::default()
        });
    }
}

/// Lit l'invite d'avance ; en cas d'échec, elle sera lue avec le prochain message.
fn prechauffer(session: &mut ChatSession<'_>) {
    if let Err(e) = session.prechauffer() {
        tracing::warn!("invite non lue d'avance : {e:#}");
        session.reset();
    }
}

/// Tokens à garder libres pour répondre à un message ; s'il en reste moins, on résume d'abord.
fn garder_pour_repondre(n_ctx: usize) -> usize {
    n_ctx / 4
}

/// Limite d'une réponse, en tokens (la place restante limite aussi).
pub const REPONSE_MAX: usize = 8192;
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
            let ram = placer_couches(&engine, cfg, &path, spec, 0);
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
    // Sa vitesse d'écriture à la dernière réponse, en tokens par seconde (0 : inconnue).
    let mut vitesse = 0.0;
    // Dernier échange dont elle a tenté la note : une seule fois.
    let mut note_essayee: Option<u64> = None;
    // Dernier silence où la conversation a été reprise d'avance : une fois par silence.
    let mut repris_au: Option<Instant> = None;
    let mut reactions_de_suite = 0;
    // Calculs refusés par la carte depuis sa dernière réponse, et panne à simuler pour un essai :
    // nombre de calculs après le début de son premier message.
    let mut pannes = 0u32;
    let mut panne_simulee: Option<i32> = std::env::var("EMBRYON_PANNE")
        .ok()
        .and_then(|v| v.parse().ok());
    // Elle s'est interrompue pour lui laisser la place.
    let mut elle_a_cede = false;
    // Sa phrase remplacée par la suivante avant d'être lue : « Fais plutôt… » « …en une phrase ».
    let mut pas_lue: Option<(Instant, String)> = None;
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
        dit: String::new(),
        empreintes: Default::default(),
        adresses: Default::default(),
        notes: (cfg.memory.notes_par_echange).then(|| Notes::lire(&memory)),
        groupes: BTreeSet::new(),
        poses: Vec::new(),
        eveil: Eveil::lire(&memory, tools.as_deref())?,
        silence_permis: false,
        sons: false,
        ceder: None,
        a_basculer: false,
        donne: deja_donne::DejaDonne::new(),
    };
    // Arrêtée en pleine réponse la dernière fois : reprendre cette discussion-là.
    let coupee = recuperer_echange_coupe(&memory, "")?;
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
    // Ses programmes occupent la carte : elle leur garde de la place (`mode_travail`).
    let mut travail = false;
    // Ses programmes fermés : quand reprendre la carte.
    let mut retour = Retour::default();
    // Dernier signe de lui (un mot tapé ou dit, un message), ou fin de sa réponse à elle.
    let mut presence = Instant::now();
    let mut esprit = crate::esprit::Suivi::new(cfg.esprit.politesse_ms);
    let mut monde = crate::monde::Suivi::default();
    let mut dernier_message: Option<Instant> = None;
    loop {
        let min = std::mem::take(&mut couches_min);
        let poids = Poids::lire(&path).unwrap_or_default();
        let (couches_ram, charge) = coeur.take().unwrap_or_else(|| {
            let ram = placer_couches(&engine, cfg, &path, spec, min);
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
        // Notée en fermant l'ancien contexte : déjà réparée.
        embryon_llm::panne::prendre();

        if premier {
            emit(Event::Ready {
                model: spec.file.display().to_string(),
                vision: spec
                    .mmproj
                    .as_ref()
                    .is_some_and(|m| cfg.model_path(m).is_file()),
                embeddings: embedder.is_some(),
            });
            let sur_carte = engine.gpu_free_memory().is_some();
            if cfg!(windows) && sur_carte && !embryon_llm::chaleur::lisible() {
                emit(Event::Info {
                    message: "Je n'arrive pas à lire la température de ta carte graphique : si \
                              elle chauffe trop, je ne pourrai ni ralentir ni te prévenir."
                        .into(),
                });
            }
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
            let mut a_servi = false;
            let mut depuis_ouverture = 0u32;
            let mut urgence = false;
            let mut veille = Veille::default();
            let minute = Duration::from_secs(60);
            let mut copie_eveil = Instant::now();
            let mut carte_aise = 0u32;
            let mut carte_large = 0u32;
            let mut sans_assistant = 0;
            let mut session = ouvrir_session(&model, &mut ctx_max)?;
            n_ctx = Some(ctx_max);
            if contexte_entier(spec.n_ctx, ctx_max) && !travail {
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
                // Étalée tant qu'il n'a rien demandé : 10 721 tokens d'une traite montaient à 93 °C.
                session.sans_attente(signaux.debut_fond());
                let r =
                    crate::preparation::ouvrir(&mut session, &memory, &coffre, &path, &prevenir);
                session.sans_attente(false);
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
                if embryon_llm::panne::prendre() {
                    pannes += 1;
                    tracing::warn!("carte pleine pendant un calcul : je recharge le modèle");
                    // Encore pleine juste après un rechargement : lui laisser le temps de se vider.
                    std::thread::sleep(Duration::from_secs(10 * u64::from((pannes - 1).min(3))));
                    replacer = true;
                    break;
                }
                // La limite de sa naissance ne dépend ni d'un silence, ni d'un bilan, ni d'un prénom.
                if (disc.eveil.as_ref()).is_some_and(|e| e.doit_finir(signaux.en_attente())) {
                    finir_naissance(
                        &mut disc,
                        &mut session,
                        &memory,
                        tools.as_deref(),
                        embedder.as_mut(),
                        None,
                        emit,
                    );
                    demander_prenom(&disc, &mut suites);
                    if signaux.debut_fond() {
                        session.sans_attente(true);
                        disc.basculer(&mut session, tools.as_deref(), &signaux.arret);
                        session.sans_attente(false);
                        garder_preparation(&disc, &mut session, &memory, &path);
                    }
                }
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
                    // Pendant sa naissance, ce qu'elle dit d'elle-même se dit aussi à voix haute.
                    let decouvre = (disc.eveil.as_ref())
                        .is_some_and(|e| e.phase() == embryon_naissance::Phase::Decouvre);
                    let sons = if decouvre && disc.sons {
                        format!(" {}", contexte::RAPPEL_SONS)
                    } else {
                        String::new()
                    };
                    let note = disc.consigne(&format!(
                        "(Pour toi, pas écrit par Jérémie : {}{sons})",
                        s.note
                    ));
                    disc.silence_permis = true;
                    // Un message de Jérémie passe avant ce qu'elle fait d'elle-même.
                    disc.ceder = Some(Arc::clone(&signaux.arret));
                    session.set_stop(disc.ceder.clone());
                    disc.dit.clear();
                    session.sans_attente(true);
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
                    session.sans_attente(false);
                    session.set_stop(Some(Arc::clone(&signaux.stop)));
                    match r {
                        Ok((texte, stats)) => {
                            let texte = disc.au_propre(&texte);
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
                if std::mem::take(&mut a_servi) {
                    presence = Instant::now();
                }
                let envie = disc.eveil.as_ref().and_then(Eveil::attente);
                // Le second niveau a répondu à sa place : cet échange n'est pas dans le contexte.
                let a_noter = (deleguees.is_empty() && session.ctx_used() > 0)
                    .then(|| disc.note_due(&session))
                    .flatten()
                    .filter(|n| note_essayee != Some(*n));
                // Presque pleine : le prochain message pourrait devoir attendre un résumé.
                let reprise = Duration::from_secs(cfg.memory.reprise_au_calme_s);
                let a_reprendre = !reprise.is_zero()
                    && session.ctx_used()
                        + garder_pour_repondre(session.n_ctx())
                        + session.n_ctx() / 16
                        > session.n_ctx()
                    && deleguees.is_empty()
                    && expert_actif.is_none()
                    && disc.eveil.as_ref().and_then(Eveil::attente).is_none()
                    && repris_au != Some(derniere_activite);
                let duree = if urgence || disc.a_basculer {
                    Duration::from_secs(1)
                } else if scans.is_empty() {
                    let note =
                        a_noter.map(|_| AVANT_NOTE.saturating_sub(derniere_activite.elapsed()));
                    envie
                        .unwrap_or(minute)
                        .min(note.unwrap_or(minute))
                        .min(if a_reprendre {
                            reprise.saturating_sub(derniere_activite.elapsed())
                        } else {
                            minute
                        })
                        .min(minute)
                } else {
                    Duration::from_millis(200)
                };
                let regarder = || {
                    (spec.n_gpu_layers > 0)
                        .then(|| engine.gpu_free_memory())
                        .flatten()
                };
                let branche = session.acceleree() && assistant_force().is_none();
                veille.travail = (travail_permis(spec) && !travail).then_some(PLACE_TRAVAIL);
                let auto = spec.moe_couches_ram.is_none()
                    && couches_forcees().is_none()
                    && !spec.moe_on_cpu
                    && spec.file != cfg.reflex.file;
                let permis = auto && envie.is_none() && !retour.vain(couches_ram, Instant::now());
                let mut revenir = None;
                let acceleree = session.acceleree();
                let revenue = |libre: usize| {
                    let n = permis
                        .then(|| {
                            let plancher = plancher(spec);
                            couches_de_retour(
                                &poids,
                                couches_ram,
                                plancher,
                                libre,
                                acceleree,
                                travail,
                            )
                        })
                        .flatten();
                    let maintenant = Instant::now();
                    if let Some(n) = n.filter(|_| retour.voir(n, maintenant)) {
                        tracing::info!(
                            "place revenue : {n} couches en RAM suffiraient au lieu de \
                             {couches_ram}, si cela dure"
                        );
                    }
                    revenir = n.filter(|_| retour.pret(presence.elapsed(), maintenant));
                    revenir.is_some()
                };
                let (recu, serree) = veille.attendre(rx, duree, branche, regarder, revenue);
                if let Some(n) = revenir.filter(|_| {
                    recu.is_err() && scans.is_empty() && !disc.a_basculer && !signaux.en_attente()
                }) {
                    tracing::info!(
                        "ses programmes sont fermés : {n} couches en RAM au lieu de \
                         {couches_ram} ; je recharge le modèle"
                    );
                    couches_min = n;
                    travail = false;
                    retour.fait(couches_ram, Instant::now());
                    replacer = true;
                    etat = Some(session.sauver());
                    break;
                }
                if serree {
                    urgence = true;
                    carte_pleine = carte_pleine.max(1);
                }
                // Le lecteur d'images garde ~1,1 Go de mémoire vive, et se recharge en une seconde.
                if recu.is_err()
                    && vision.is_some()
                    && scans.is_empty()
                    && rendre_lecteur(
                        embryon_llm::ram_libre(),
                        serree,
                        derniere_activite.elapsed(),
                    )
                {
                    vision = None;
                    tracing::info!("lecteur d'images rendu : la mémoire manque");
                }
                // Temps mort : relire ou ranger peut prendre son temps.
                session.sans_attente(recu.is_err());
                let req = match recu {
                    Ok(r) => r,
                    Err(RecvTimeoutError::Timeout) => {
                        // Temps mort : une seule chose à la fois, et tout s'arrête dès
                        // qu'une demande arrive.
                        if !signaux.debut_fond() {
                            continue;
                        }
                        if disc.a_basculer {
                            disc.basculer(&mut session, tools.as_deref(), &signaux.arret);
                            garder_preparation(&disc, &mut session, &memory, &path);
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
                        if a_noter.is_some()
                            && !urgence
                            && derniere_activite.elapsed() >= AVANT_NOTE
                        {
                            if let Err(e) = disc.noter(&mut session, &memory, &signaux.arret) {
                                tracing::warn!("note d'un échange : {e:#}");
                                session.reset();
                                disc.reconstruire(&mut session, tools.as_deref(), &|_| {});
                            }
                            // Interrompue par un message : elle réessaiera au prochain calme.
                            if !signaux.en_attente() {
                                note_essayee = a_noter;
                            }
                            if dernier_fond.elapsed() < minute {
                                continue;
                            }
                        }
                        if a_reprendre && !urgence && derniere_activite.elapsed() >= reprise {
                            repris_au = Some(derniere_activite);
                            if let Err(e) = disc.refaire_au_calme(
                                &mut session,
                                tools.as_deref(),
                                &signaux.arret,
                            ) {
                                tracing::warn!("conversation à reprendre : {e:#}");
                                session.reset();
                                disc.reconstruire(&mut session, tools.as_deref(), &|_| {});
                            }
                            if signaux.en_attente() || dernier_fond.elapsed() < minute {
                                continue;
                            }
                        }
                        // Ses premiers instants ne se revivront pas : une copie régulière.
                        if envie.is_some() && !urgence && copie_eveil.elapsed() >= COPIE_EVEIL {
                            sauvegarder_changements(cfg, &memory, Duration::ZERO);
                            copie_eveil = Instant::now();
                        }
                        if let Some(e) = disc
                            .eveil
                            .as_mut()
                            .filter(|e| !urgence && e.attente().is_some_and(|a| a.is_zero()))
                        {
                            // Sa naissance : personne ne parle, elle choisit la suite.
                            let choix = match e.choisir(
                                &mut session,
                                &memory,
                                tools.as_deref(),
                                &disc.charte,
                                &signaux.arret,
                            ) {
                                Ok(c) => c,
                                Err(err) => {
                                    tracing::warn!("naissance, son envie : {err:#}");
                                    e.patienter();
                                    session.reset();
                                    disc.reconstruire(&mut session, tools.as_deref(), &|_| {});
                                    continue;
                                }
                            };
                            // Il a écrit pendant qu'elle y pensait : lui d'abord.
                            if signaux.en_attente() && !choix.prenom_appris && !choix.pas.finie {
                                continue;
                            }
                            if choix.pas.finie {
                                finir_naissance(
                                    &mut disc,
                                    &mut session,
                                    &memory,
                                    tools.as_deref(),
                                    embedder.as_mut(),
                                    Some(&signaux.arret),
                                    emit,
                                );
                                demander_prenom(&disc, &mut suites);
                            }
                            if choix.pas.actif() && !signaux.en_attente() {
                                suites.push_back(crate::outils::Suite {
                                    note: choix.pas.note(),
                                    reagir: true,
                                    ..Default::default()
                                });
                            }
                            if choix.prenom_appris || disc.a_basculer || session.ctx_used() == 0 {
                                disc.basculer(&mut session, tools.as_deref(), &signaux.arret);
                                deleguees.clear();
                                garder_preparation(&disc, &mut session, &memory, &path);
                            }
                            // Le reste du travail de fond garde son rythme d'une fois par minute.
                            if dernier_fond.elapsed() < minute {
                                continue;
                            }
                        }
                        dernier_fond = Instant::now();
                        if !urgence {
                            garder_preparation(&disc, &mut session, &memory, &path);
                        }
                        urgence = false;
                        // Née sans connaître son prénom : elle l'apprend quand il le dit.
                        if let Some(e) = (disc.eveil.as_mut())
                            .filter(|e| e.phase() == embryon_naissance::Phase::Nee)
                        {
                            let appris = e
                                .chercher_prenom(&mut session, &memory, &signaux.arret)
                                .unwrap_or_else(|e| {
                                    tracing::warn!("prénom non relu : {e:#}");
                                    session.reset();
                                    false
                                });
                            if appris || (session.ctx_used() == 0 && !disc.fil.vide()) {
                                disc.reconstruire(&mut session, tools.as_deref(), &|_| {});
                                deleguees.clear();
                                prechauffer(&mut session);
                            }
                        }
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
                        let au_travail = libre
                            .filter(|_| {
                                travail_permis(spec) && auto && !travail && calme >= CALME_TRAVAIL
                            })
                            .and_then(|l| {
                                let ram = embryon_llm::ram_libre();
                                passer_au_travail(&poids, couches_ram, l, ram)
                            });
                        if let Some(n) = au_travail {
                            tracing::info!(
                                "mode travail : {libre:?} octets libres, {n} couches en RAM et \
                                 assistant rendu ; je recharge le modèle"
                            );
                            travail = true;
                            couches_min = n;
                            retour.repartie(Instant::now());
                            replacer = true;
                            etat = Some(session.sauver());
                            break;
                        }
                        let pleine = moins_de(PLACE_SERREE);
                        carte_pleine = if pleine { carte_pleine + 1 } else { 0 };
                        if moins_de(PLACE_JUSTE)
                            && session.acceleree()
                            && assistant_force().is_none()
                        {
                            tracing::info!("carte presque pleine : assistant débranché");
                            session.ralentir();
                            veille.rendue();
                            // Il n'y suffira pas : les couches partent tout de suite aussi.
                            if libre.is_some_and(|l| l + RENDU_ASSISTANT >= PLACE_SERREE) {
                                carte_pleine = 0;
                                continue;
                            }
                        }
                        let aise = libre.is_some_and(|l| l >= PLACE_CONTEXTE);
                        carte_aise = if aise { carte_aise + 1 } else { 0 };
                        let assez = libre.is_some_and(|l| l >= PLACE_ASSISTANT);
                        carte_large = if assez { carte_large + 1 } else { 0 };
                        if carte_large >= MINUTES_ASSISTANT
                            && !travail
                            && contexte_entier(spec.n_ctx, ctx_max)
                        {
                            brancher_assistant(&engine, cfg, spec, &mut session);
                        }
                        // Mode frais : une couche de plus en RAM plutôt que de perdre l'assistant.
                        let voulu = spec.mode_frais
                            && !travail
                            && auto
                            && assistant_force().is_none()
                            && !session.acceleree()
                            && !assez
                            && contexte_entier(spec.n_ctx, ctx_max)
                            && (spec.assistant.as_ref())
                                .is_some_and(|a| cfg.model_path(a).is_file());
                        sans_assistant = if voulu { sans_assistant + 1 } else { 0 };
                        let pour_assistant = libre
                            .filter(|_| {
                                sans_assistant >= MINUTES_ASSISTANT
                                    && calme >= Duration::from_secs(120)
                            })
                            .and_then(|l| {
                                couches_pour_assistant(
                                    &poids,
                                    couches_ram,
                                    l,
                                    embryon_llm::ram_libre(),
                                )
                            });
                        let possibles = libre.and_then(|l| {
                            couches_possibles(
                                &poids,
                                couches_ram,
                                PLACE_VOULUE.saturating_sub(l),
                                embryon_llm::ram_libre(),
                            )
                        });
                        if (auto
                            && carte_pleine >= 2
                            && moins_de(PLACE_SERREE)
                            && libre
                                .is_some_and(|l| spec.n_ctx > 0 || !paliers_suffisent(ctx_max, l))
                            && couches_ram < COUCHES_MAX
                            && possibles.is_some())
                            || pour_assistant.is_some()
                        {
                            if let Some(n) = pour_assistant.or(possibles) {
                                couches_min = n;
                            }
                            retour.repartie(Instant::now());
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
                            veille.rendue();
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
                                Some(&signaux.arret),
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
                if matches!(
                    req,
                    Request::Send { .. } | Request::Brouillon { .. } | Request::Present
                ) {
                    presence = Instant::now();
                    a_servi = true;
                }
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
                        if let Request::Send { text, .. } = &req {
                            e.il_dit(&memory, text)?;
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
                        Some(&signaux.arret),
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
                // Ce qu'elle a écrit de sa réponse : une panne ne l'efface pas.
                let ecrit = std::cell::RefCell::new(String::new());
                let outcome: Result<()> = (|| {
                    match req {
                        Request::Send {
                            text,
                            image,
                            id,
                            contexte: notes,
                        } => {
                            emit(Event::Debut { id });
                            if let Some(n) = panne_simulee.take() {
                                embryon_llm::panne::simuler(n);
                            }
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
                            if assistant_force().is_none() {
                                session.faire_place(PLACE_JUSTE);
                                // Et pendant qu'elle écrit, s'il ouvre un programme.
                                session.garder_libre(PLACE_JUSTE);
                            }
                            if annulee {
                                // Stop demandé avant même que ce message soit lu.
                                tracing::info!("message {id} : arrêté avant d'être lu");
                                pas_lue = Some((Instant::now(), text.clone()));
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
                            // Sans recherche par le sens, il reste celle par les mots.
                            let (sens, sans_recherche) = match sens(embedder.as_mut(), &text) {
                                Ok(v) => (v, false),
                                Err(e) => {
                                    tracing::warn!("souvenirs cherchés par les mots seuls : {e:#}");
                                    (None, true)
                                }
                            };
                            let found = souvenirs::recall(cfg, &memory, sens.as_deref(), &text)?;
                            // Leurs numéros, jamais leur contenu.
                            let numeros: Vec<i64> = found.iter().map(|m| m.id).collect();
                            tracing::info!("{} souvenirs fournis : {numeros:?}", found.len());
                            disc.donne.voir(session.ctx_used());
                            let (neufs, omis) = disc.donne.trier(found.clone());
                            let notes_dites = notes.as_deref().map(|n| disc.donne.consigne(n));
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
                                disc.donne.dater(
                                    entete
                                        .take()
                                        .filter(|(_, t)| t.elapsed() < Duration::from_secs(180))
                                        .map(|(e, _)| e),
                                ),
                                souvenirs::with_context(
                                    &text,
                                    &neufs,
                                    &extracts,
                                    &disc.consigne("Jérémie")
                                )
                            );
                            if !omis.is_empty() {
                                prompt.push_str(&deja_donne::renvoi(&omis));
                            }
                            let sans_notes = session.compter(&prompt);
                            if let Some(i) = &intervention {
                                prompt.push_str(&format!(
                                    "\n\n(Pour toi : avant la fin de ce message, tu es \
                                     intervenue en disant « {i} ». Tiens-en compte, sans te \
                                     répéter.)"
                                ));
                            }
                            if sans_recherche {
                                prompt.push_str(
                                    "\n\n(Pour toi : la recherche dans tes souvenirs a mal marché \
                                     cette fois, il peut en manquer. Si la réponse en dépend, \
                                     dis-le simplement, sans affirmer que tu ne sais pas.)",
                                );
                            }
                            for s in suites.drain(..).filter(|s| !s.note.is_empty()) {
                                prompt.push_str(&format!("\n\n(Pour toi : {})", s.note));
                            }
                            reactions_de_suite = 0;
                            let avant = pas_lue.take();
                            if let Some((_, t)) =
                                avant.filter(|(q, _)| q.elapsed() < Duration::from_secs(20))
                            {
                                prompt.push_str(&disc.consigne(&format!(
                                    "\n\n(Pour toi : juste avant, Jérémie avait dit, sans \
                                     recevoir de réponse : « {} ». Son dernier message le \
                                     complète ou le remplace.)",
                                    embryon_naissance::pas::couper(&t, 300)
                                )));
                            }
                            if std::mem::take(&mut elle_a_cede) {
                                prompt.push_str("\n\n");
                                prompt.push_str(&disc.consigne(
                                    "(Pour toi : Jérémie t'a écrit pendant que tu faisais autre \
                                     chose de toi-même. Laisse cela, réponds à ce qu'il vient \
                                     de dire.)",
                                ));
                            }
                            if contexte::question_sur_lui(&text) {
                                prompt.push_str(&disc.consigne(contexte::NOTE_JE));
                                if disc.connait_son_prenom() {
                                    prompt.push_str(&disc.consigne(contexte::NOTE_NOMS));
                                }
                            }
                            // Indices d'humeur, avatar, vision : pour cette réponse seulement.
                            if let Some(n) = notes_dites.as_deref().filter(|n| !n.trim().is_empty())
                            {
                                prompt.push_str("\n\n");
                                prompt.push_str(&disc.consigne(n.trim()));
                            }
                            if let Some(h) = disc.donne.humeur(humeur) {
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
                            if let Some(mots) = contexte::longueur_demandee(&text) {
                                tracing::info!("texte long demandé : note ajoutée");
                                prompt.push_str(&contexte::note_longueur(mots));
                            }
                            let (total, dit) = (session.compter(&prompt), session.compter(&text));
                            tracing::info!(
                                "à lire : {total} tokens, dont {dit} de lui, {} de date, souvenirs \
                                 et extraits ({} souvenirs, {} plus haut, {} extraits), {} de notes",
                                sans_notes.saturating_sub(dit),
                                neufs.len(),
                                omis.len(),
                                extracts.len(),
                                total.saturating_sub(sans_notes)
                            );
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
                                let place = garder_pour_repondre(session.n_ctx());
                                let plein = session.ctx_used() + session.compter(&prompt) + place
                                    > session.n_ctx();
                                if plein || session.ctx_used() == 0 {
                                    disc.reconstruire(&mut session, tools.as_deref(), emit);
                                    deleguees.clear(); // déjà dans le fil rejoué
                                    if !omis.is_empty() {
                                        // Ils n'étaient que dans le contexte d'avant.
                                        let avec = souvenirs::with_context(
                                            "",
                                            &omis,
                                            &[],
                                            &disc.consigne("Jérémie"),
                                        );
                                        prompt = format!("{prompt}\n\n{}", avec.trim_start());
                                    }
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
                                disc.sons = (notes.as_ref())
                                    .is_some_and(|n| n.contains(contexte::NOTE_SONS));
                                let oral = notes.as_ref().is_some_and(|n| {
                                    n.contains(contexte::NOTE_ORALE)
                                        || n.contains(contexte::NOTE_SONS)
                                });
                                let reflexion = crate::reflexion::choisir(
                                    &mut session,
                                    spec,
                                    &prompt,
                                    &text,
                                    oral,
                                    vitesse,
                                    &signaux.arret,
                                )?;
                                session.set_direct(reflexion == 0);
                                session.plafonner_reflexion(reflexion);
                                if reflexion > 0 {
                                    emit(Event::Reflexion);
                                }
                                disc.dit.clone_from(&text);
                                let suivre = |e: Event| {
                                    if let Event::Token { text } = &e {
                                        let mut d = ecrit.borrow_mut();
                                        if text.is_empty() {
                                            d.clear();
                                        }
                                        d.push_str(text);
                                    }
                                    emit(e);
                                };
                                disc.repondre(
                                    &mut session,
                                    &mut vision,
                                    &load_vision,
                                    &mut tools,
                                    &memory,
                                    &prompt,
                                    image.as_deref(),
                                    &suivre,
                                )?
                            };
                            disc.donne.voir(session.ctx_used());
                            let mut answer = disc.au_propre(&answer);
                            if answer.trim().is_empty() && !stats.interrompue {
                                // Un son seul : sans trace, cet échange serait oublié.
                                answer = SON_SANS_MOTS.into();
                            }
                            contexte::ranger_poses(
                                &memory,
                                conversation,
                                std::mem::take(&mut disc.poses),
                            )?;
                            tracing::info!(
                                "dernière étape : {}, {}",
                                compte(&stats),
                                session.devinettes()
                            );
                            // Trop peu de tokens écrits ne mesure rien.
                            if stats.gen_tokens >= 32 {
                                vitesse = stats.gen_tps;
                            }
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
                            pannes = 0;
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
                            disc.donne.oublier();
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
                            if let Some(d) = &cfg.memory.copie_sauvegardes {
                                embryon_memory::sauvegarde::copier_maintenant(&cfg.vault_dir(), d)
                                    .context(
                                        "la sauvegarde est faite, mais pas sa deuxième copie",
                                    )?;
                            }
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
                        Request::Evoluer | Request::Present => {}
                        Request::Brouillon { texte, voix, lire } => {
                            if texte.trim().is_empty() {
                                // Abandonné : le prochain message sera un autre.
                                intervenue = None;
                                return Ok(());
                            }
                            // Une fois par message suffit ; un début plus complet suit déjà
                            // (`annulee`) ; une réponse déléguée manque encore au contexte.
                            if annulee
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
                                entete = Some((disc.donne.date(), Instant::now()));
                            }
                            let debut = &entete.as_ref().expect("posé juste avant").0;
                            let t0 = Instant::now();
                            let debut = format!("{debut}\n\n{}", texte.trim());
                            // Une intervention par message, mais la suite se lit toujours : sans
                            // cela, tout ce qu'il ajoutait était relu à l'envoi.
                            if lire || intervenue.is_some() || !cfg.fenetre.interventions {
                                return session.lire_d_avance(&debut, &signaux.arret);
                            }
                            let avis =
                                session.sonder(&debut, CONSIGNE_INTERVENIR, 80, &signaux.arret)?;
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
                        // Personne n'attend de réponse : lecture étalée, sans pic.
                        embryon_llm::chaleur::detendre();
                        session.sans_attente(true);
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
                    let mut message = format!("{e:#}");
                    tracing::warn!("demande en échec : {message}");
                    let pleine = embryon_llm::panne::survenue();
                    let debut = disc.au_propre(&ecrit.take()).trim().to_owned();
                    if pleine || embryon_llm::panne::carte_perdue(&e) {
                        message = if pleine {
                            "Ma carte graphique n'avait plus de place : un autre programme vient \
                             sans doute de la remplir. Je recharge mon modèle, notre conversation \
                             est gardée. Dis « reprends » et je te réponds."
                        } else {
                            "Ma carte graphique ne répond plus. Ferme-moi puis rouvre-moi : notre \
                             conversation est gardée."
                        }
                        .into();
                        // Son message reste dans la conversation, avec la réponse coupée.
                        if recuperer_echange_coupe(&memory, &debut)? == Some(conversation) {
                            disc.fil
                                .tours
                                .extend(tours(&memory.messages(conversation)?).pop());
                        }
                    }
                    // Le détail est au journal : à l'écran, il ne lui servirait à rien.
                    if !pleine
                        && embryon_llm::panne::de_calcul(&e)
                        && !embryon_llm::panne::carte_perdue(&e)
                    {
                        message =
                            "Un calcul a échoué. Redemande-moi ; si cela recommence, ferme-moi \
                                   puis rouvre-moi : notre conversation est gardée."
                                .into();
                    }
                    if id_message.is_some() {
                        memory.set_meta(CLE_EN_COURS, "")?;
                    }
                    emit(match id_message {
                        // Ce qui est écrit reste à l'écran, et elle le continuera.
                        Some(id) if pleine && !debut.is_empty() => {
                            session.reset();
                            emit(Event::Answer {
                                text: debut,
                                prompt_tokens: 0,
                                prompt_tps: 0.0,
                                gen_tps: 0.0,
                                ctx_used: 0,
                                ctx_max,
                                memories_used: 0,
                                extracts_used: 0,
                                question: String::new(),
                                expert: None,
                                id,
                                interrompue: true,
                            });
                            Event::Info { message }
                        }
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
            sauvegarder_changements(cfg, &memory, COPIE_MAX);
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
        // Une couche de plus pour garder l'assistant, sans aller trop loin.
        let mut p = Poids::default();
        p.experts_factices(30, 345 << 20);
        let mo = |n: usize| n << 20;
        let pour = |deja, libre, ram| couches_pour_assistant(&p, deja, mo(libre), Some(mo(ram)));
        assert_eq!(pour(3, 1_500, 5_000), Some(4));
        assert_eq!(pour(3, 1_200, 5_000), Some(5));
        assert_eq!(pour(5, 900, 5_000), None);
        assert_eq!(pour(3, 1_500, 2_100), None);
        const { assert!(PLACE_ASSISTANT - (400 << 20) > PLACE_IMAGE) };
        // Un palier de plus ne le fait pas raccourcir ensuite.
        const { assert!(PLACE_CONTEXTE - GAIN_PALIER > PLACE_SERREE) };
        // Le même calcul s'arrête à la mémoire vive permise, ou renonce.
        let possible = |manque, ram| couches_possibles(&p, 3, mo(manque), Some(mo(ram)));
        assert_eq!(possible(1_300, 7_000), Some(7));
        assert_eq!(possible(1_300, 2_800), Some(5));
        assert_eq!(possible(1_300, 2_300), None);
        // Entre les deux seuils, rien ne bouge : pas d'aller-retour.
        assert_eq!(contexte_adapte(16_384, 850 * MO, 9, 0), None);
    }

    /// Mode travail : la place faite suffit à un gros programme, et il ne fait pas d'aller-retour.
    #[test]
    fn mode_travail_avec_retour_lent() {
        const MO: usize = 1 << 20;
        let mut p = Poids::default();
        p.experts_factices(30, 322 << 20);
        let passer = |deja, libre: usize, ram: usize| {
            passer_au_travail(&p, deja, libre * MO, Some(ram * MO))
        };
        assert_eq!(passer(3, 1_300, 6_000), None);
        assert_eq!(passer(3, 1_050, 6_000), Some(7));
        assert_eq!(passer(3, 1_050, 2_800), Some(5));
        assert_eq!(passer(3, 1_050, 2_100), None);
        assert_eq!(passer(7, 500, 6_000), None);

        // À peine passée, la place rendue ne la fait pas revenir ; ses programmes fermés, si.
        let rendues = p.experts_des_couches(7) - p.experts_des_couches(3);
        let apres = |autres: usize| {
            let libre = autres * MO + rendues + RENDU_ASSISTANT;
            couches_de_retour(&p, 7, 3, libre, false, true) == Some(3)
        };
        assert!(!apres(1_099));
        assert!(!apres(1_300));
        assert!(apres(1_400));

        // Elle réagit plus tôt quand ce mode est permis, et le reste après avoir rendu de la place.
        let mut v = Veille {
            travail: Some(PLACE_TRAVAIL),
            ..Veille::default()
        };
        v.rendue();
        let t = Instant::now();
        assert!(!v.voir(1_050 * MO, true, t) && v.voir(1_050 * MO, true, t));
        let mut sans = Veille::default();
        assert!(!sans.voir(1_050 * MO, true, t) && !sans.voir(1_050 * MO, true, t));
    }

    #[test]
    fn lecteur_d_images_rendu_si_la_memoire_manque() {
        let (peu, assez) = (Some(2 << 30), Some(6 << 30));
        let (vite, tard) = (Duration::from_secs(10), Duration::from_secs(300));
        assert!(rendre_lecteur(assez, true, vite));
        assert!(rendre_lecteur(peu, false, tard));
        assert!(!rendre_lecteur(peu, false, vite));
        assert!(!rendre_lecteur(assez, false, tard));
        assert!(!rendre_lecteur(None, false, tard));
    }

    /// Il ouvre un programme qui prend 2 Go : elle réagit en deux regards, sans s'affoler ensuite.
    #[test]
    fn un_programme_qui_s_ouvre_se_voit_en_quelques_secondes() {
        const MO: usize = 1 << 20;
        let t0 = Instant::now();
        let mut v = Veille::default();
        let mut alertes = Vec::new();
        for (i, libre) in [1_400, 700, 1_400, 900, 100, 0, 0, 0]
            .into_iter()
            .enumerate()
        {
            let t = REGARD * i as u32;
            if v.voir(libre * MO, true, t0 + t) {
                alertes.push(t.as_secs());
            }
        }
        // La pointe isolée ne compte pas ; la montée, si, une seule fois.
        assert_eq!(alertes, [8]);
        // Sans effet, elle réessaie au bout d'une minute.
        assert!(v.voir(0, true, t0 + Duration::from_secs(70)));
        // De la place rendue : elle regarde de nouveau comme au début.
        v.rendue();
        assert!(!v.voir(700 * MO, false, t0 + Duration::from_secs(72)));
        assert!(v.voir(700 * MO, false, t0 + Duration::from_secs(74)));
        // Une demande passe tout de suite, une place qui manque rend la main avant la fin.
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(1).unwrap();
        let minute = Duration::from_secs(60);
        assert_eq!(
            v.attendre(&rx, minute, true, || Some(0), |_| false),
            (Ok(1), false)
        );
        let mut v = Veille::default();
        let (r, serree) = v.attendre(&rx, minute, true, || Some(0), |_| false);
        assert!(r.is_err() && serree && t0.elapsed() < 4 * REGARD);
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
        recuperer_echange_coupe(&m, "").unwrap();
        recuperer_echange_coupe(&m, "").unwrap();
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
