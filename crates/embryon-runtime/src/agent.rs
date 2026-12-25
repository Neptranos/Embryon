//! L'agent Embryon sur son propre fil d'exécution.
//!
//! L'interface (Tauri) lui envoie des [`Request`] et reçoit des [`Event`] : le
//! moteur llama.cpp, la mémoire et la conversation vivent tous sur ce fil, ce qui
//! évite tout partage de modèles entre fils.

use std::sync::mpsc::{channel, Receiver, Sender};

use anyhow::Result;
use embryon_core::Config;
use embryon_llm::{Engine, ImageInput, LoadOptions, SessionOptions, Vision};
use embryon_memory::{KdfParams, Memory, MemoryItem, MemoryKind, UnlockError, Vault};
use serde::{Deserialize, Serialize};

use crate::index::{load_embedder_model, prepare_index};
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
    },
    /// Liste de souvenirs.
    Memories { items: Vec<MemoryItem> },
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
}

impl AgentHandle {
    /// Envoie une demande (ignorée si l'agent est arrêté).
    pub fn send(&self, req: Request) {
        let _ = self.tx.send(req);
    }
}

/// Démarre l'agent. `emit` est appelé depuis le fil de l'agent pour chaque événement.
pub fn spawn(cfg: Config, use_reflex: bool, emit: impl Fn(Event) + Send + 'static) -> AgentHandle {
    let (tx, rx) = channel();
    std::thread::Builder::new()
        .name("embryon-agent".into())
        .spawn(move || {
            if let Err(e) = run(&cfg, use_reflex, &rx, &emit) {
                emit(Event::Error {
                    message: format!("{e:#}"),
                });
                emit(Event::Closed {
                    retained: Vec::new(),
                });
            }
        })
        .expect("création du fil de l'agent");
    AgentHandle { tx }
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

fn run(cfg: &Config, use_reflex: bool, rx: &Receiver<Request>, emit: &dyn Fn(Event)) -> Result<()> {
    let Some(mut memory) = unlock_loop(cfg, rx, emit) else {
        emit(Event::Closed {
            retained: Vec::new(),
        });
        return Ok(());
    };
    let system = format!(
        "{}\n\nNous sommes le {}.",
        memory
            .meta("charte")?
            .unwrap_or_else(|| embryon_core::DEFAULT_CHARTER.to_owned()),
        chrono::Local::now().format("%d/%m/%Y")
    );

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
    let model = engine.load(
        &path,
        &LoadOptions {
            n_gpu_layers: spec.n_gpu_layers,
            moe_on_cpu: spec.moe_on_cpu,
        },
    )?;
    let opts = SessionOptions {
        n_ctx: spec.n_ctx,
        ..SessionOptions::default()
    };
    let conversation = memory.new_conversation()?;
    emit(Event::Ready {
        model: spec.file.display().to_string(),
        vision: spec
            .mmproj
            .as_ref()
            .is_some_and(|m| cfg.model_path(m).is_file()),
        embeddings: embedder.is_some(),
    });

    {
        let mut session = model.chat(&opts, &system, 1.0)?;
        let mut vision: Option<Vision> = None;
        while let Ok(req) = rx.recv() {
            let outcome: Result<()> = (|| {
                match req {
                    Request::Send { text, image } => {
                        let found = souvenirs::recall(cfg, &memory, embedder.as_mut(), &text)?;
                        let extracts = docs::recall(
                            &memory,
                            embedder.as_mut(),
                            &text,
                            3,
                            cfg.memory.max_distance,
                        )?;
                        let prompt = souvenirs::with_context(&text, &found, &extracts);
                        let on_token = |piece: &str| {
                            emit(Event::Token {
                                text: piece.to_owned(),
                            })
                        };
                        let (answer, stats) = match &image {
                            Some(bytes) => {
                                if vision.is_none() {
                                    let mm = spec.mmproj.as_ref().ok_or_else(|| {
                                        anyhow::anyhow!("aucun lecteur d'images configuré")
                                    })?;
                                    emit(Event::Progress {
                                        message: "Chargement du lecteur d'images…".into(),
                                    });
                                    vision = Some(model.vision(&cfg.model_path(mm))?);
                                }
                                session.ask_with_images(
                                    vision.as_mut().expect("chargé juste avant"),
                                    &[ImageInput::Bytes(bytes)],
                                    &prompt,
                                    1024,
                                    on_token,
                                )?
                            }
                            None => session.ask(&prompt, 1024, on_token)?,
                        };
                        let said = if image.is_some() {
                            format!("[image] {text}")
                        } else {
                            text.clone()
                        };
                        memory.add_message(conversation, "user", &said)?;
                        memory.add_message(conversation, "assistant", &answer)?;
                        emit(Event::Answer {
                            text: answer,
                            prompt_tps: stats.prompt_tps,
                            gen_tps: stats.gen_tps,
                            ctx_used: stats.ctx_used,
                            ctx_max: opts.n_ctx,
                            memories_used: found.len(),
                            extracts_used: extracts.len(),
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
                        let message =
                            match docs::add_bytes(&mut memory, embedder.as_mut(), &name, &bytes)? {
                                Some(n) => {
                                    format!("« {name} » ajouté à ma base de savoir ({n} morceaux).")
                                }
                                None => format!("« {name} » est déjà dans ma base de savoir."),
                            };
                        emit(Event::Info { message });
                    }
                    Request::Quit => return Err(anyhow::anyhow!("__quit__")),
                    Request::Unlock { .. } | Request::Create { .. } | Request::Recover { .. } => {
                        emit(Event::Info {
                            message: "Le coffre est déjà ouvert.".into(),
                        })
                    }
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
        }
    }

    // Relire la conversation pour en garder les souvenirs.
    let mut retained = Vec::new();
    if !memory.messages(conversation)?.is_empty() {
        emit(Event::Progress {
            message: "Je relis notre conversation pour m'en souvenir…".into(),
        });
        retained = souvenirs::extract(&model, &memory, embedder.as_mut(), conversation)?;
    }
    emit(Event::Closed { retained });
    Ok(())
}
