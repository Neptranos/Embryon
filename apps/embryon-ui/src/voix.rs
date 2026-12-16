//! La voix dans la fenêtre : micro (interrupteur « micro » des capteurs), réveil
//! « Réveille-toi Embryon », réponses lues à voix haute, interruption.
//!
//! Moteur : `embryon_voice::VoiceSession` (phase 3, sherpa-onnx sur le processeur).
//! La session démarre quand l'agent est prêt, que l'empreinte vocale a été lue
//! dans le coffre et que le micro est allumé ; couper le micro l'arrête.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use embryon_perception::capteurs::Usage;
use embryon_perception::{Capteur, Capteurs};
use embryon_runtime::agent::{AgentHandle, Event, Request};
use embryon_voice::{VoiceConfig, VoiceEvent, VoicePrint, VoiceSession};
use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::vision::VisionDirecte;

/// Clé de l'empreinte vocale dans le coffre (comme `embryon-voix`).
pub const CLE_EMPREINTE: &str = "empreinte_vocale";

/// Événement « voix » envoyé à la page.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EvVoix {
    /// Chargement des modèles vocaux.
    Demarrage,
    /// Micro ouvert, en veille (attend « Réveille-toi Embryon »).
    Pret {
        micro: String,
        sortie: String,
        empreinte: bool,
    },
    Eveillee,
    EnVeille,
    /// Ce que Jérémie a dit (envoyé à l'agent).
    Requete {
        texte: String,
    },
    Interrompue,
    VoixInconnue,
    /// Micro coupé (session arrêtée).
    Arretee,
    Erreur {
        message: String,
    },
}

#[derive(Default)]
struct Etat {
    agent_pret: bool,
    /// `None` : pas encore lue dans le coffre ; `Some(None)` : aucune empreinte.
    empreinte: Option<Option<VoicePrint>>,
    session: Option<Arc<VoiceSession>>,
    usage: Option<Usage>,
    demarrage: bool,
    /// Réponses attendues de l'agent, dans l'ordre : true = à dire à voix haute.
    reponses: VecDeque<bool>,
    commencee: bool,
}

pub struct Voix {
    cfg: VoiceConfig,
    app: AppHandle,
    capteurs: Arc<Capteurs>,
    vision: Arc<VisionDirecte>,
    humeur: Arc<crate::humeur::Humeur>,
    agent: Mutex<Option<AgentHandle>>,
    etat: Mutex<Etat>,
}

impl Voix {
    pub fn new(
        cfg: VoiceConfig,
        app: AppHandle,
        capteurs: Arc<Capteurs>,
        vision: Arc<VisionDirecte>,
        humeur: Arc<crate::humeur::Humeur>,
    ) -> Arc<Self> {
        Arc::new(Self {
            cfg,
            app,
            capteurs,
            vision,
            humeur,
            agent: Mutex::new(None),
            etat: Mutex::new(Etat::default()),
        })
    }

    pub fn set_agent(&self, a: AgentHandle) {
        *self.agent.lock().unwrap() = Some(a);
    }

    fn agent(&self) -> Option<AgentHandle> {
        self.agent.lock().unwrap().clone()
    }

    fn emettre(&self, e: EvVoix) {
        let _ = self.app.emit("voix", e);
    }

    /// Un message tapé part vers l'agent : sa réponse ne sera pas lue à voix haute.
    pub fn message_tape(&self) {
        self.etat.lock().unwrap().reponses.push_back(false);
    }

    /// À appeler pour chaque événement de l'agent. Renvoie `false` s'il ne doit
    /// pas être transmis à la page (empreinte vocale).
    pub fn evenement_agent(self: &Arc<Self>, ev: &Event) -> bool {
        match ev {
            Event::Ready { .. } => {
                self.etat.lock().unwrap().agent_pret = true;
                if let Some(a) = self.agent() {
                    a.send(Request::Meta {
                        key: CLE_EMPREINTE.into(),
                    });
                }
            }
            Event::Meta { key, value } if key == CLE_EMPREINTE => {
                let print = value
                    .as_deref()
                    .and_then(|s| match VoicePrint::from_json(s) {
                        Ok(p) => Some(p),
                        Err(e) => {
                            tracing::warn!("empreinte vocale illisible : {e:#}");
                            None
                        }
                    });
                self.etat.lock().unwrap().empreinte = Some(print);
                self.actualiser();
                return false;
            }
            Event::Token { text } => {
                let mut e = self.etat.lock().unwrap();
                if e.reponses.front() == Some(&true) {
                    if let Some(s) = e.session.clone() {
                        if text.is_empty() {
                            // Ce qui précède était une réflexion du modèle : se taire et reprendre.
                            if e.commencee {
                                s.stop_speaking();
                                s.begin_answer();
                            }
                            return true;
                        }
                        if !e.commencee {
                            s.begin_answer();
                            e.commencee = true;
                        }
                        s.say(text);
                    }
                }
            }
            Event::Answer { .. } | Event::Error { .. } => {
                let mut e = self.etat.lock().unwrap();
                // Une erreur hors d'une réponse (ex. coffre) ne consomme rien.
                if matches!(ev, Event::Error { .. }) && !e.agent_pret {
                    return true;
                }
                if e.reponses.pop_front() == Some(true) {
                    if let Some(s) = e.session.clone() {
                        if !e.commencee {
                            s.begin_answer();
                            if matches!(ev, Event::Error { .. }) {
                                s.say("Désolée, je n'ai pas réussi à répondre.");
                            }
                        }
                        s.end_answer();
                    }
                }
                e.commencee = false;
            }
            _ => {}
        }
        true
    }

    /// Démarre ou arrête la session selon l'interrupteur du micro.
    pub fn actualiser(self: &Arc<Self>) {
        let allume = self.capteurs.est_allume(Capteur::Micro);
        let mut e = self.etat.lock().unwrap();
        if !allume {
            let session = e.session.take();
            let usage = e.usage.take();
            e.reponses.iter_mut().for_each(|r| *r = false);
            e.commencee = false;
            drop(e);
            if session.is_some() {
                drop(session);
                drop(usage);
                self.emettre(EvVoix::Arretee);
            }
            return;
        }
        if e.session.is_some() || e.demarrage || !e.agent_pret {
            return;
        }
        let Some(print) = e.empreinte.clone() else {
            return;
        };
        e.demarrage = true;
        drop(e);

        let moi = self.clone();
        let cfg = self.cfg.clone();
        let lancement = std::thread::Builder::new()
            .name("embryon-voix-demarrage".into())
            .spawn(move || {
                moi.emettre(EvVoix::Demarrage);
                let manquants = embryon_voice::config::ModelPaths::new(&cfg.models_dir).missing();
                let resultat = if !manquants.is_empty() {
                    Err(anyhow::anyhow!(
                        "modèles vocaux absents : lance VOIX.cmd une fois pour les installer"
                    ))
                } else {
                    let m = Arc::downgrade(&moi);
                    VoiceSession::start(cfg, print, move |ev| {
                        if let Some(m) = m.upgrade() {
                            m.evenement_voix(ev);
                        }
                    })
                };
                let mut e = moi.etat.lock().unwrap();
                e.demarrage = false;
                match resultat {
                    Ok(s) if moi.capteurs.est_allume(Capteur::Micro) => {
                        e.usage = moi.capteurs.utiliser(Capteur::Micro).ok();
                        e.session = Some(Arc::new(s));
                    }
                    Ok(_) => {} // micro coupé pendant le chargement
                    Err(err) => {
                        drop(e);
                        moi.emettre(EvVoix::Erreur {
                            message: format!("{err:#}"),
                        });
                    }
                }
            });
        if let Err(err) = lancement {
            self.etat.lock().unwrap().demarrage = false;
            self.emettre(EvVoix::Erreur {
                message: err.to_string(),
            });
        }
    }

    fn evenement_voix(&self, ev: VoiceEvent) {
        let pour_page = match ev {
            VoiceEvent::Ready {
                input,
                output,
                voiceprint,
            } => EvVoix::Pret {
                micro: input,
                sortie: output,
                empreinte: voiceprint,
            },
            VoiceEvent::Awake => EvVoix::Eveillee,
            VoiceEvent::Asleep => EvVoix::EnVeille,
            VoiceEvent::Prosody(p) => {
                self.humeur.ton_entendu(p);
                return;
            }
            VoiceEvent::Request(texte) => {
                let Some(agent) = self.agent() else { return };
                self.etat.lock().unwrap().reponses.push_back(true);
                let indices = self.humeur.indices_voix();
                let text = crate::humeur::annoter(texte.clone(), &indices);
                let (text, image) = self.vision.joindre(text, None);
                agent.send(Request::Send { text, image });
                EvVoix::Requete { texte }
            }
            VoiceEvent::Interrupted => {
                let mut e = self.etat.lock().unwrap();
                e.reponses.iter_mut().for_each(|r| *r = false);
                e.commencee = false;
                EvVoix::Interrompue
            }
            VoiceEvent::StrangerIgnored { .. } => EvVoix::VoixInconnue,
            VoiceEvent::Error(message) => EvVoix::Erreur { message },
            VoiceEvent::Overheard(_) | VoiceEvent::SpokenDone => return,
        };
        self.emettre(pour_page);
    }

    /// Fermeture de la fenêtre : couper la parole et le micro.
    pub fn arreter(&self) {
        let mut e = self.etat.lock().unwrap();
        let s = e.session.take();
        let u = e.usage.take();
        drop(e);
        if let Some(s) = &s {
            s.stop_speaking();
        }
        drop(s);
        drop(u);
    }
}
