//! L'agent Embryon sur son propre fil d'exécution.
//!
//! L'interface (Tauri) lui envoie des [`Request`] et reçoit des [`Event`] : le
//! moteur llama.cpp, la mémoire et la conversation vivent tous sur ce fil, ce qui
//! évite tout partage de modèles entre fils.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use embryon_core::Config;
use embryon_evolution::aiguilleur::Aiguilleur;
use embryon_evolution::registre::{aujourdhui, Registre};
use embryon_llm::{Engine, ImageInput, LlamaLoraAdapter, LoadOptions, SessionOptions, Vision};
use embryon_memory::{KdfParams, Memory, MemoryItem, MemoryKind, UnlockError, Vault};
use serde::{Deserialize, Serialize};

use crate::index::{load_embedder_model, prepare_index};
use crate::outils::{ToolBox, ToolOutput, MAX_ETAPES};
use crate::{docs, souvenirs};

/// Demandes envoyées à l'agent.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    /// Ouvrir le coffre existant.
    Unlock { password: String },
    /// Créer le coffre (premier lancement).
    Create { password: String },
    /// Mot de passe oublié : code de secours + nouveau mot de passe.
    Recover { code: String, new_password: String },
    /// Message de l'utilisateur, avec éventuellement une image (octets PNG/JPEG…).
    Send {
        text: String,
        #[serde(default)]
        image: Option<Vec<u8>>,
    },
    /// Oublier la conversation en cours (les souvenirs restent).
    Reset,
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
    AddDocument { name: String, bytes: Vec<u8> },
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
    /// Coup d'œil de l'avatar : l'écran (JPEG) et la consigne, lus dans une session à
    /// part (la conversation n'en garde rien). Jamais envoyé par l'interface web.
    #[serde(skip_deserializing)]
    CoupDOeil { image: Vec<u8>, consigne: String },
    /// Fermer : relire la conversation, puis arrêter.
    Quit,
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
    /// Morceau de réponse.
    Token { text: String },
    /// Réponse terminée.
    Answer {
        text: String,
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
    },
    /// Liste de souvenirs.
    Memories { items: Vec<MemoryItem> },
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
    /// Information à afficher.
    Info { message: String },
    /// Erreur (l'agent continue).
    Error { message: String },
    /// Agent arrêté ; souvenirs retenus de la conversation.
    Closed { retained: Vec<String> },
}

/// Poignée pour parler à l'agent.
#[derive(Clone)]
pub struct AgentHandle {
    tx: Sender<Request>,
    /// Levé quand l'utilisateur revient : arrête au plus tôt une séance d'évolution.
    arret: Arc<AtomicBool>,
}

impl AgentHandle {
    /// Envoie une demande (ignorée si l'agent est arrêté).
    pub fn send(&self, req: Request) {
        if matches!(req, Request::Send { .. } | Request::Quit) {
            self.arret.store(true, Ordering::SeqCst);
        }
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
    let arret = Arc::new(AtomicBool::new(false));
    let arret_agent = Arc::clone(&arret);
    std::thread::Builder::new()
        .name("embryon-agent".into())
        .spawn(move || {
            if let Err(e) = run(&cfg, use_reflex, tools, &rx, &arret_agent, &emit) {
                emit(Event::Error {
                    message: format!("{e:#}"),
                });
                emit(Event::Closed {
                    retained: Vec::new(),
                });
            }
        })
        .expect("création du fil de l'agent");
    AgentHandle { tx, arret }
}

fn unlock_loop(cfg: &Config, rx: &Receiver<Request>, emit: &dyn Fn(Event)) -> Option<Memory> {
    let dir = cfg.vault_dir();
    emit(Event::Status {
        vault_exists: Vault::exists(&dir),
    });
    while let Ok(req) = rx.recv() {
        let result: Result<(Memory, Option<String>)> = match req {
            Request::Unlock { password } => match Vault::open(&dir, &password) {
                Ok(v) => Memory::open(&v).map(|m| (m, None)),
                Err(UnlockError::WrongSecret) => Err(anyhow::anyhow!("mot de passe incorrect")),
                Err(e) => Err(e.into()),
            },
            Request::Create { password } => Vault::create(&dir, &password, KdfParams::default())
                .and_then(|(v, code)| {
                    let m = Memory::open(&v)?;
                    m.set_meta("charte", embryon_core::DEFAULT_CHARTER)?;
                    Ok((m, Some(code)))
                }),
            Request::Recover { code, new_password } => Vault::open_with_recovery(&dir, &code)
                .map_err(anyhow::Error::from)
                .and_then(|mut v| {
                    v.change_password(&new_password, KdfParams::default())?;
                    Memory::open(&v).map(|m| (m, None))
                }),
            Request::Quit => return None,
            Request::Journal { .. } | Request::CoupDOeil { .. } => continue,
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

fn run(
    cfg: &Config,
    use_reflex: bool,
    mut tools: Option<Box<dyn ToolBox>>,
    rx: &Receiver<Request>,
    arret: &AtomicBool,
    emit: &dyn Fn(Event),
) -> Result<()> {
    let Some(mut memory) = unlock_loop(cfg, rx, emit) else {
        emit(Event::Closed {
            retained: Vec::new(),
        });
        return Ok(());
    };
    let mut system = format!(
        "{}\n\nNous sommes le {}.",
        memory
            .meta("charte")?
            .unwrap_or_else(|| embryon_core::DEFAULT_CHARTER.to_owned()),
        chrono::Local::now().format("%d/%m/%Y")
    );
    // Le second niveau répond sans outils : la charte seule.
    let system_simple = system.clone();
    if let Some(t) = tools.as_ref() {
        system.push_str("\n\n");
        system.push_str(&t.consignes());
    }

    emit(Event::Progress {
        message: "Démarrage du moteur…".into(),
    });
    let engine = Engine::new(false)?;
    emit(Event::Progress {
        message: "Chargement de la mémoire (bge-m3)…".into(),
    });
    let emb_model = load_embedder_model(cfg, &engine);
    let mut embedder = match &emb_model {
        Some(m) => Some(m.embedder()?),
        None => None,
    };
    if let Some(e) = embedder.as_mut() {
        prepare_index(cfg, &mut memory, e)?;
    }

    let spec = if use_reflex { &cfg.reflex } else { &cfg.core };
    let path = cfg.model_path(&spec.file);
    emit(Event::Progress {
        message: format!(
            "Chargement de {} (jusqu'à une minute)…",
            spec.file.display()
        ),
    });
    let opts = SessionOptions {
        n_ctx: spec.n_ctx,
        ..SessionOptions::default()
    };
    let conversation = memory.new_conversation()?;
    let mut etat: Option<embryon_llm::EtatSession> = None;
    let mut premier = true;
    let mut derniere_activite = Instant::now();
    // Dernier échange (question, réponse), en attente de ce que Jérémie dira ensuite.
    let mut dernier_echange: Option<(String, String)> = None;
    let aiguilleur = Aiguilleur::default();
    let nom_modele = path
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_default();
    loop {
        let mut model = engine.load(
            &path,
            &LoadOptions {
                n_gpu_layers: spec.n_gpu_layers,
                moe_on_cpu: spec.moe_on_cpu,
            },
        )?;

        if premier {
            emit(Event::Ready {
                model: spec.file.display().to_string(),
                vision: spec
                    .mmproj
                    .as_ref()
                    .is_some_and(|m| cfg.model_path(m).is_file()),
                embeddings: embedder.is_some(),
            });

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
        // Échanges auxquels le second niveau a répondu, à montrer au cœur ensuite.
        let mut deleguees: Vec<(String, String)> = Vec::new();
        let mut experts: Vec<(String, LlamaLoraAdapter)> = Vec::new();
        for e in registre.actifs(&nom_modele) {
            if let Some(v) = e.courante() {
                match model.load_lora(&v.adaptateur) {
                    Ok(a) => experts.push((e.id.clone(), a)),
                    Err(err) => tracing::warn!("expert {} ignoré : {err:#}", e.id),
                }
            }
        }
        let mut travaux: Vec<crate::outils::TravailGpu> = Vec::new();
        let mut evoluer = false;
        {
            let mut expert_actif: Option<usize> = None;
            let mut session = model.chat(&opts, &system, 1.0)?;
            if let Some(t) = tools.as_ref() {
                let mut specs = t.specs();
                specs.extend(crate::outils_agent::specs());
                session.set_tools(&specs)?;
            }
            if let Some(e) = etat.take() {
                session.restaurer(&e)?;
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
                let req = match rx.recv_timeout(Duration::from_secs(60)) {
                    Ok(r) => r,
                    Err(RecvTimeoutError::Timeout) => {
                        // Tâches de fond confiées par Jérémie, quand il ne parle pas.
                        if derniere_activite.elapsed() >= Duration::from_secs(5 * 60) {
                            if let Some(t) = tools.as_mut() {
                                if let Err(e) = tache_de_fond(
                                    cfg,
                                    &model,
                                    &mut memory,
                                    embedder.as_mut(),
                                    t.as_mut(),
                                    arret,
                                    emit,
                                ) {
                                    tracing::warn!("tâche de fond : {e:#}");
                                }
                            }
                        }
                        if moment_d_evoluer(cfg, &memory, derniere_activite) {
                            evoluer = true;
                            etat = Some(session.sauver());
                            break;
                        }
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                };
                if matches!(req, Request::Send { .. }) {
                    derniere_activite = Instant::now();
                }
                if matches!(req, Request::Evoluer) {
                    evoluer = true;
                    etat = Some(session.sauver());
                    break;
                }
                let outcome: Result<()> = (|| {
                    match req {
                        Request::Send { text, image } => {
                            // Expérience compactée au fil de la journée : l'échange
                            // précédent + ce message, avec le signal lu dans ses mots.
                            if let Some((q, r)) = dernier_echange.take() {
                                let sig = embryon_evolution::experience::signal(
                                    std::slice::from_ref(&text),
                                );
                                let _ = memory.add_experience(&q, &r, &text, sig as i64);
                            }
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
                            let found = souvenirs::recall(cfg, &memory, embedder.as_mut(), &text)?;
                            let extracts = docs::recall(
                                &memory,
                                embedder.as_mut(),
                                &text,
                                3,
                                cfg.memory.max_distance,
                            )?;
                            let mut prompt = souvenirs::with_context(&text, &found, &extracts);
                            // Initiative : compter les langages demandés ; proposer d'en
                            // apprendre un quand la séance de la nuit l'a décidé.
                            if let Some(note) = initiative(cfg, &memory, &text) {
                                prompt.push_str(&note);
                            }
                            if let Some(note) = crate::veille::note_a_dire(&memory) {
                                prompt.push_str(&note);
                            }
                            if let Some(note) = crate::evolution::note_charte(&memory) {
                                prompt.push_str(&note);
                            }
                            let on_token = |piece: &str| {
                                emit(Event::Token {
                                    text: piece.to_owned(),
                                })
                            };
                            if delegue.is_none() && !deleguees.is_empty() {
                                let mut avant = String::from(
                                    "[Échanges précédents auxquels ton second niveau (E4B + un \
                                     expert) a répondu à ta place : considère que c'est toi]\n",
                                );
                                for (q, r) in deleguees.drain(..) {
                                    avant.push_str(&format!("Jérémie : {q}\nEmbryon : {r}\n"));
                                }
                                prompt = format!("{avant}\n{prompt}");
                            }
                            let (mut answer, mut stats) = if let Some(id) = &delegue {
                                if second.is_none() {
                                    emit(Event::Progress {
                                        message: "Chargement de mon second niveau (E4B)…".into(),
                                    });
                                    let mut m2 = engine.load(
                                        &chemin2,
                                        &LoadOptions {
                                            n_gpu_layers: cfg.evolution.delegation_ngl,
                                            moe_on_cpu: false,
                                        },
                                    )?;
                                    let mut a2 = Vec::new();
                                    for e in &delegables {
                                        if let Some(v) = e.courante() {
                                            a2.push((e.id.clone(), m2.load_lora(&v.adaptateur)?));
                                        }
                                    }
                                    second = Some((m2, a2));
                                }
                                let (m2, a2) = second.as_mut().expect("chargé ci-dessus");
                                let mut s2 = m2.chat(
                                    &SessionOptions {
                                        n_ctx: 8192,
                                        ..SessionOptions::default()
                                    },
                                    &system_simple,
                                    1.0,
                                )?;
                                if let Some((_, a)) = a2.iter_mut().find(|(i, _)| i == id) {
                                    s2.set_lora(a, 1.0)?;
                                }
                                let mut tours: Vec<embryon_llm::Turn> = memory
                                    .messages(conversation)?
                                    .into_iter()
                                    .rev()
                                    .take(12)
                                    .collect::<Vec<_>>()
                                    .into_iter()
                                    .rev()
                                    .filter(|m| m.role == "user" || m.role == "assistant")
                                    .map(|m| embryon_llm::Turn {
                                        role: if m.role == "user" {
                                            embryon_llm::Role::User
                                        } else {
                                            embryon_llm::Role::Assistant
                                        },
                                        content: m.content,
                                    })
                                    .collect();
                                // Gemma attend une alternance qui commence par l'utilisateur.
                                while tours
                                    .first()
                                    .is_some_and(|t| t.role != embryon_llm::Role::User)
                                {
                                    tours.remove(0);
                                }
                                tours.push(embryon_llm::Turn {
                                    role: embryon_llm::Role::User,
                                    content: prompt.clone(),
                                });
                                let debut = Instant::now();
                                let a = s2.ask_conversation(&tours, 1024)?;
                                emit(Event::Token { text: a.clone() });
                                deleguees.push((text.clone(), a.clone()));
                                let stats = embryon_llm::GenStats {
                                    gen_tps: a.split_whitespace().count() as f64
                                        / debut.elapsed().as_secs_f64().max(0.001),
                                    ..Default::default()
                                };
                                (a, stats)
                            } else {
                                match &image {
                                    Some(bytes) => {
                                        load_vision(&mut vision)?;
                                        session.ask_with_images(
                                            vision.as_mut().expect("chargé juste avant"),
                                            &[ImageInput::Bytes(bytes)],
                                            &prompt,
                                            1024,
                                            on_token,
                                        )?
                                    }
                                    None => session.ask(&prompt, 1024, on_token)?,
                                }
                            };
                            // Appels d'outils : exécuter, rendre le résultat, laisser le modèle continuer.
                            let mut etapes = 0;
                            while let Some(call) = session.take_tool_call() {
                                etapes += 1;
                                emit(Event::ToolCall {
                                    name: call.name.clone(),
                                    args: serde_json::Value::Object(call.args.clone()),
                                });
                                let out = match tools.as_mut() {
                                    _ if etapes > MAX_ETAPES => ToolOutput::erreur(
                                        "trop d'étapes pour une seule réponse : résume ce que tu as trouvé",
                                    ),
                                    Some(t) => crate::outils_agent::call(
                                        &call,
                                        &memory,
                                        Some(t.as_ref()),
                                    )
                                    .unwrap_or_else(|| t.call(&call)),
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
                                let mut response = out.response.clone();
                                let images_ok = !out.images.is_empty()
                                    && match load_vision(&mut vision) {
                                        Ok(()) => true,
                                        Err(e) => {
                                            response = serde_json::json!({
                                                "erreur": format!("image reçue mais illisible : {e:#}")
                                            });
                                            false
                                        }
                                    };
                                let inputs: Vec<ImageInput<'_>> = if images_ok {
                                    out.images.iter().map(|b| ImageInput::Bytes(b)).collect()
                                } else {
                                    Vec::new()
                                };
                                let imgs = if images_ok {
                                    Some((
                                        vision.as_mut().expect("chargé juste avant"),
                                        &inputs[..],
                                    ))
                                } else {
                                    None
                                };
                                let on_token = |piece: &str| {
                                    emit(Event::Token {
                                        text: piece.to_owned(),
                                    })
                                };
                                let (suite, s2) = session
                                    .tool_response(&call.name, &response, imgs, 1024, on_token)?;
                                if !answer.is_empty() && !suite.is_empty() {
                                    answer.push('\n');
                                }
                                answer.push_str(&suite);
                                stats = s2;
                            }
                            let said = if image.is_some() {
                                format!("[image] {text}")
                            } else {
                                text.clone()
                            };
                            memory.add_message(conversation, "user", &said)?;
                            memory.add_message(conversation, "assistant", &answer)?;
                            dernier_echange = Some((text.clone(), answer.clone()));
                            emit(Event::Answer {
                                text: answer,
                                prompt_tps: stats.prompt_tps,
                                gen_tps: stats.gen_tps,
                                ctx_used: stats.ctx_used,
                                ctx_max: opts.n_ctx,
                                memories_used: found.len(),
                                extracts_used: extracts.len(),
                                question: text.clone(),
                                expert,
                            });
                        }
                        Request::Reset => {
                            session.reset();
                            emit(Event::Info {
                                message: "Conversation effacée de ma mémoire de travail ; les souvenirs restent.".into(),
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
                        }
                        Request::Evoluer => {}
                        Request::CoupDOeil { image, consigne } => {
                            // Session à part, petite : la conversation n'est pas touchée.
                            load_vision(&mut vision)?;
                            let o = SessionOptions {
                                n_ctx: 4096,
                                ..SessionOptions::default()
                            };
                            let mut regard = model.chat(&o, &system, 0.7)?;
                            let (reponse, _) = regard.ask_with_images(
                                vision.as_mut().expect("chargé juste avant"),
                                &[ImageInput::Bytes(&image)],
                                &consigne,
                                300,
                                |_| {},
                            )?;
                            emit(Event::CoupDOeil { reponse });
                        }
                        Request::Meta { key } => {
                            emit(Event::Meta {
                                value: memory.meta(&key)?,
                                key,
                            });
                        }
                        // Seules les habitudes s'écrivent ainsi (pas l'empreinte ni le reste du coffre).
                        Request::SetMeta { key, value } if key.starts_with("habitudes_") => {
                            memory.set_meta(&key, &value)?
                        }
                        Request::SetMeta { .. } => {}
                        Request::Quit => return Err(anyhow::anyhow!("__quit__")),
                        Request::Unlock { .. }
                        | Request::Create { .. }
                        | Request::Recover { .. } => emit(Event::Info {
                            message: "Le coffre est déjà ouvert.".into(),
                        }),
                    }
                    Ok(())
                })();
                if let Err(e) = outcome {
                    if e.to_string() == "__quit__" {
                        break;
                    }
                    emit(Event::Error {
                        message: format!("{e:#}"),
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
        }

        if evoluer {
            arret.store(false, Ordering::SeqCst);
            // Veille (Embryon est curieuse) : modèle encore chargé, navigateur en lecture seule.
            if cfg.evolution.veille {
                if let Some(t) = tools.as_mut() {
                    let progres = |m: &str| tracing::info!("{m}");
                    match crate::veille::veiller(
                        cfg,
                        &model,
                        &mut memory,
                        embedder.as_mut(),
                        t.as_mut(),
                        arret,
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
            drop(second.take());
            drop(model);
            emit(Event::Info {
                message: "Je profite du calme pour m'entraîner (code, ce que tu m'as appris)… \
                          Écris-moi quand tu veux : je m'arrête dès que tu reviens."
                    .into(),
            });
            arret.store(false, Ordering::SeqCst);
            let progres = |m: &str| tracing::info!("évolution : {m}");
            let r = crate::evolution::seance_nuit(&crate::evolution::Seance {
                cfg,
                engine: &engine,
                memoire: Some(&memory),
                arret,
                progres: &progres,
                sans_entrainement: false,
                exercices: None,
                banc_code: None,
                base: None,
                duree: None,
            });
            let _ = memory.set_meta("evolution_derniere", &aujourdhui());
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
            // Relire la conversation pour en garder les souvenirs.
            let mut retained = Vec::new();
            if !memory.messages(conversation)?.is_empty() {
                emit(Event::Progress {
                    message: "Je relis notre conversation pour m'en souvenir…".into(),
                });
                retained = souvenirs::extract(&model, &memory, embedder.as_mut(), conversation)?;
            }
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
            t();
        }
        emit(Event::Progress {
            message: "Je reprends ma place sur la carte graphique…".into(),
        });
    }
}

/// Fait la prochaine tâche de fond due (une à la fois), et ne prévient Jérémie que s'il
/// y a du nouveau.
fn tache_de_fond(
    _cfg: &Config,
    model: &embryon_llm::Model<'_>,
    memory: &mut Memory,
    embedder: Option<&mut embryon_llm::Embedder<'_>>,
    tools: &mut dyn ToolBox,
    arret: &AtomicBool,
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
    arret.store(false, Ordering::SeqCst);
    let opts = SessionOptions {
        n_ctx: 8192,
        ..SessionOptions::default()
    };
    let mut embedder = embedder;
    let trouve =
        crate::veille::chercher(model, &opts, tools, &permis, &taches::consigne(&t), arret)?;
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
    use super::dans_la_nuit;

    #[test]
    fn plages_horaires() {
        assert!(dans_la_nuit(3, 1, 6));
        assert!(!dans_la_nuit(6, 1, 6));
        assert!(dans_la_nuit(23, 22, 6));
        assert!(dans_la_nuit(2, 22, 6));
        assert!(!dans_la_nuit(12, 22, 6));
    }
}
