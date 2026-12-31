//! La voix dans la fenêtre : micro (interrupteur « micro » des capteurs), réveil
//! « Réveille-toi Embryon », réponses lues à voix haute, interruption.
//!
//! Moteur : `embryon_voice::VoiceSession` (phase 3, sherpa-onnx sur le processeur).
//! La session démarre quand l'agent est prêt, que l'empreinte vocale a été lue
//! dans le coffre et que le micro est allumé ; couper le micro l'arrête.

use crate::langage::{self, Carnet};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use embryon_core::Approbations;
use embryon_naissance::Phase;
use embryon_perception::capteurs::Usage;
use embryon_perception::{Capteur, Capteurs};
use embryon_runtime::agent::{AgentHandle, Event, Request};
use embryon_runtime::outils::{Sante, PREVENIR_MS};
use embryon_voice::allure::Allure;
use embryon_voice::{VoiceConfig, VoiceEvent, VoicePrint, VoiceSession};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::vision::VisionDirecte;

/// Clé de l'empreinte vocale dans le coffre (comme `embryon-voix`).
pub const CLE_EMPREINTE: &str = "empreinte_vocale";

/// Numéros des messages dits : au-dessus de ceux que la page donne aux messages tapés.
const PREMIER_NUMERO: u64 = 1 << 40;

/// Débit et volume choisis avec Jérémie, dans le coffre.
const CLE_ALLURE: &str = "voix_allure";

/// Un cran de plus ou de moins ; vide : inchangé.
fn regler_allure(a: Allure, debit: &str, volume: &str) -> anyhow::Result<Allure> {
    let debit = match debit {
        "" => a.debit,
        "plus_lent" => a.debit * 0.85,
        "plus_rapide" => a.debit * 1.15,
        "normal" => 1.0,
        d => anyhow::bail!("débit « {d} » : attendu plus_lent, plus_rapide ou normal"),
    };
    let volume = match volume {
        "" => a.volume,
        "plus_bas" => a.volume * 0.65,
        "plus_fort" => a.volume * 1.35,
        "normal" => 1.0,
        v => anyhow::bail!("volume « {v} » : attendu plus_bas, plus_fort ou normal"),
    };
    Ok(Allure { debit, volume }.bornee())
}

/// Ce qui a changé et ce qui n'a pas changé, pour qu'elle n'annonce rien d'autre.
fn decrire_allure(avant: Allure, apres: Allure) -> String {
    let dire = |nom: &str, a: f32, b: f32, moins: &str, plus: &str| {
        let sens = match b.total_cmp(&a) {
            std::cmp::Ordering::Less => moins,
            std::cmp::Ordering::Equal => "inchangé",
            std::cmp::Ordering::Greater => plus,
        };
        format!("{nom} {sens} ({:.0} %)", b * 100.0)
    };
    format!(
        "{}, {}, timbre inchangé",
        dire(
            "débit",
            avant.debit,
            apres.debit,
            "plus lent",
            "plus rapide"
        ),
        dire(
            "volume",
            avant.volume,
            apres.volume,
            "plus bas",
            "plus fort"
        ),
    )
}

/// Ce qu'elle dit tout de suite avant une réflexion (`None`) ou un outil qui prend du temps.
/// Les outils immédiats ne s'annoncent pas.
fn annonce_orale(outil: Option<&str>, tour: usize) -> Option<&'static str> {
    let choix: [&'static str; 3] = match outil {
        None => ["Je réfléchis.", "Laisse-moi réfléchir.", "Voyons voir."],
        Some(n) if n.starts_with("chercher") || n.contains("page") || n.contains("navig") => [
            "Je cherche.",
            "Je vais voir ça.",
            "Je regarde sur Internet.",
        ],
        Some(n) if n.starts_with("regarder") || n.starts_with("voir") || n.starts_with("lire") => {
            ["Je regarde.", "Voyons ça.", "Laisse-moi regarder."]
        }
        Some(n)
            if [
                "creer_",
                "retoucher_",
                "ecrire_projet",
                "tester_",
                "executer_",
            ]
            .iter()
            .any(|d| n.starts_with(d)) =>
        {
            ["Je m'en occupe.", "Je m'y mets.", "C'est parti."]
        }
        Some(_) => return None,
    };
    Some(choix[tour % choix.len()])
}

/// Elle apprend sa voix en l'écoutant, et deux personnes parlent autant l'une que l'autre.
const NOTE_VOIX: &str = "Tu entends deux voix différentes autour de toi et tu ne sais pas encore \
    laquelle est celle de Jérémie : demande qui est là, avec tes mots.";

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
        id: u64,
    },
    Interrompue,
    VoixInconnue,
    /// Elle parle (`true`) ou s'est tue (`false`) : Stop reste actif tant qu'elle parle.
    Parle {
        oui: bool,
    },
    /// On lui a parlé pendant sa veille, sans la phrase de réveil.
    Endormie,
    /// Le micro ne donne aucun son, ou de nouveau quelque chose.
    MicroMuet {
        oui: bool,
    },
    /// Empreinte vocale : phrase à lire.
    Empreinte {
        numero: usize,
        total: usize,
        phrase: &'static str,
        refaire: bool,
    },
    EmpreinteFaite {
        coherence: f32,
    },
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
    /// Messages dits, dont la réponse est à lire à voix haute (numéros donnés à l'agent).
    a_dire: HashSet<u64>,
    /// Dernier numéro donné.
    numero: u64,
    /// La réponse en cours est à dire.
    dire: bool,
    commencee: bool,
    /// Annonces déjà dites (« Je regarde. »), pour en changer.
    annonces: usize,
    /// Se mettre en veille une fois sa phrase finie.
    veille_apres: bool,
    /// Où en est sa naissance (rien pour un coffre d'avant).
    naissance: Option<Phase>,
    /// L'écoute est éveillée.
    eveillee: bool,
    /// Deux voix se mêlent : à lui dire avec le prochain message.
    plusieurs_voix: bool,
    /// Change à chaque outil commencé ou fini : dit si celui qu'on attend tourne encore.
    outil: u64,
    /// L'attente a déjà été dite pendant cette réponse.
    patience_dite: bool,
    /// Ses sons inventés.
    carnet: Carnet,
    /// Taille de la conversation à sa dernière réponse, en tokens.
    contexte: usize,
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

    fn session(&self) -> Option<Arc<VoiceSession>> {
        self.etat.lock().unwrap().session.clone()
    }

    /// Joue un son qu'elle vient d'inventer et le range. Rend ce qui s'est passé.
    pub fn exprimer(
        &self,
        intention: &str,
        geste: embryon_voice::sons::Geste,
        moment: Option<&str>,
    ) -> anyhow::Result<String> {
        self.jouer(geste.clone(), |c| c.ajouter(intention, geste, moment))
    }

    /// Joue un son après l'avoir noté dans le carnet.
    fn jouer(
        &self,
        geste: embryon_voice::sons::Geste,
        noter: impl FnOnce(&mut Carnet) -> anyhow::Result<()>,
    ) -> anyhow::Result<String> {
        let cle = embryon_voice::sons::empreinte(&geste);
        let duree = embryon_voice::sons::duree_rendue(&geste);
        let mut e = self.etat.lock().unwrap();
        noter(&mut e.carnet)?;
        self.ranger(&e.carnet);
        let Some(s) = e.session.clone() else {
            return Ok(format!(
                "gardé dans ton carnet ({cle}), mais pas joué : ta voix s'arrête avec le micro"
            ));
        };
        s.definir_reflexes(e.carnet.reflexes.clone());
        s.jouer(geste);
        Ok(format!(
            "joué : {duree:.1} s en tout, gardé dans ton carnet ({cle})"
        ))
    }

    /// Rejoue à l'identique un son du carnet : son empreinte (« #a1b2c3 »), « dernier », ou des
    /// mots de son intention.
    pub fn rejouer(
        &self,
        cle: &str,
        intention: &str,
        moment: Option<&str>,
    ) -> anyhow::Result<String> {
        let (geste, carnet) = {
            let e = self.etat.lock().unwrap();
            (e.carnet.retrouver(cle).cloned(), e.carnet.liste())
        };
        let geste = geste
            .ok_or_else(|| anyhow::anyhow!("aucun son « {cle} » dans ton carnet. {carnet}"))?;
        self.jouer(geste.clone(), |c| c.rejoue(intention, geste, moment))
    }

    fn ranger(&self, carnet: &Carnet) {
        if let (Some(a), Ok(value)) = (self.agent(), serde_json::to_string(carnet)) {
            a.send(Request::SetMeta {
                key: langage::CLE.into(),
                value,
            });
        }
    }

    /// Une autre conversation commence : elle devra relire son carnet.
    pub fn nouvelle_conversation(&self) {
        self.etat.lock().unwrap().carnet.oublier_lecture();
    }

    /// Message de Jérémie : si elle vient de jouer un son, c'est sa réaction.
    pub fn message_recu(&self, texte: &str) {
        let mut e = self.etat.lock().unwrap();
        if e.carnet.reaction(texte) {
            self.ranger(&e.carnet);
        }
    }

    /// Change son débit et son volume, dès la prochaine phrase. Rend ce qui a vraiment changé.
    pub fn regler(&self, debit: &str, volume: &str) -> anyhow::Result<String> {
        let avant = Allure::actuelle();
        let apres = regler_allure(avant, debit, volume)?;
        apres.appliquer();
        if let (Some(a), Ok(value)) = (self.agent(), serde_json::to_string(&apres)) {
            a.send(Request::SetMeta {
                key: CLE_ALLURE.into(),
                value,
            });
        }
        let etat = decrire_allure(avant, apres);
        tracing::info!("réglage de la voix : {etat}");
        Ok(if apres == avant {
            format!("rien n'a changé, le réglage est déjà au bout : {etat}")
        } else if self.session().is_none() {
            format!("réglé ({etat}), mais ta voix est arrêtée : il l'entendra au retour du micro")
        } else {
            format!("réglé pour tes prochaines phrases : {etat}")
        })
    }

    /// État de sa voix, pour qu'elle le sache.
    pub fn sante(&self) -> (Sante, &'static str) {
        let e = self.etat.lock().unwrap();
        if e.session.is_some() {
            (Sante::Bonne, "prête à parler")
        } else if e.demarrage {
            (Sante::Lente, "elle se prépare")
        } else if !self.capteurs.est_allume(Capteur::Micro) {
            (Sante::Coupee, "elle s'arrête avec le micro")
        } else {
            (Sante::EnPanne, "elle n'a pas démarré")
        }
    }

    /// Un outil commence pendant une réponse à dire : s'il dure, elle le dit au lieu de
    /// laisser Jérémie dans le silence.
    fn prevenir_si_long(self: &Arc<Self>, outil: u64) {
        let moi = self.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(PREVENIR_MS));
            let accord = moi
                .app
                .try_state::<Arc<Approbations>>()
                .is_some_and(|a| a.en_attente() > 0);
            let mut e = moi.etat.lock().unwrap();
            if e.outil != outil || !e.dire || (e.patience_dite && !accord) {
                return;
            }
            let Some(s) = e.session.clone() else {
                return;
            };
            if !e.commencee {
                s.begin_answer();
                e.commencee = true;
            }
            if !moi.cfg.parole() {
                e.patience_dite |= !accord;
                s.jouer_reflexe(if accord { "accord" } else { "attente" });
            } else if accord {
                s.say("J'ai besoin de ton accord, dans la fenêtre. ");
            } else {
                e.patience_dite = true;
                s.say("Ça prend un peu de temps, j'attends encore. ");
            }
        });
    }

    /// Met l'écoute en veille, après la phrase en cours. `false` : le micro est coupé.
    pub fn mettre_en_veille(&self) -> bool {
        let mut e = self.etat.lock().unwrap();
        let Some(s) = e.session.clone() else {
            return false;
        };
        if e.dire {
            e.veille_apres = true;
        } else {
            drop(e);
            s.sleep();
        }
        true
    }

    /// Coupe la parole et abandonne les réponses à dire.
    pub fn se_taire(&self) {
        let mut e = self.etat.lock().unwrap();
        e.a_dire.clear();
        e.dire = false;
        e.commencee = false;
        e.veille_apres = false;
        let s = e.session.clone();
        drop(e);
        if let Some(s) = s {
            s.stop_speaking();
        }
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
                    a.send(Request::Meta {
                        key: CLE_ALLURE.into(),
                    });
                    a.send(Request::Meta {
                        key: langage::CLE.into(),
                    });
                }
            }
            Event::Meta { key, value } if key == CLE_ALLURE => {
                let a = value.as_deref().and_then(|v| serde_json::from_str(v).ok());
                a.unwrap_or_else(Allure::default).appliquer();
                return false;
            }
            Event::Meta { key, value } if key == langage::CLE => {
                let mut e = self.etat.lock().unwrap();
                e.carnet = Carnet::lire(value.as_deref());
                if let Some(s) = &e.session {
                    s.definir_reflexes(e.carnet.reflexes.clone());
                }
                return false;
            }
            Event::Conversation { .. } => self.nouvelle_conversation(),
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
            Event::Naissance { phase } => {
                let mut e = self.etat.lock().unwrap();
                e.naissance = Some(*phase);
                if let Some(s) = &e.session {
                    s.premier_reveil(*phase == Phase::ANaitre);
                    s.sans_veille(*phase == Phase::Decouvre);
                }
            }
            // Pendant sa naissance, ce qu'elle dit d'elle-même se dit aussi à voix haute, si
            // l'écoute est éveillée.
            Event::Suite { .. } => {
                let ferme = self
                    .app
                    .try_state::<Arc<crate::verrou::Verrou>>()
                    .is_some_and(|v| v.est_ferme());
                let mut e = self.etat.lock().unwrap();
                e.dire = e.naissance == Some(Phase::Decouvre)
                    && e.eveillee
                    && e.session.is_some()
                    && !ferme;
                e.commencee = false;
            }
            Event::Intervention { texte, voix: true } => {
                let e = self.etat.lock().unwrap();
                // Sa demande est déjà partie : la vraie réponse arrive.
                if e.dire || !e.a_dire.is_empty() {
                    return true;
                }
                if let Some(s) = e.session.clone() {
                    drop(e);
                    s.interject(texte);
                }
            }
            Event::Debut { id } => {
                let mut e = self.etat.lock().unwrap();
                e.dire = e.a_dire.remove(id);
                e.commencee = false;
                e.patience_dite = false;
            }
            Event::ToolDone { .. } => self.etat.lock().unwrap().outil += 1,
            // Rien de dit encore, et ça va prendre du temps : ne pas le laisser dans le silence.
            Event::Reflexion | Event::ToolCall { .. } => {
                let mut e = self.etat.lock().unwrap();
                if e.dire && matches!(ev, Event::ToolCall { .. }) {
                    e.outil += 1;
                    self.prevenir_si_long(e.outil);
                }
                if e.dire && !e.commencee {
                    let outil = match ev {
                        Event::ToolCall { name, .. } => Some(name.as_str()),
                        _ => None,
                    };
                    e.annonces += 1;
                    if let (Some(texte), Some(s)) =
                        (annonce_orale(outil, e.annonces), e.session.clone())
                    {
                        s.begin_answer();
                        e.commencee = true;
                        if !self.cfg.parole() {
                            s.jouer_reflexe("reflexion");
                        }
                        // L'espace dit que la phrase est finie : elle part tout de suite.
                        s.say(&format!("{texte} "));
                    }
                }
            }
            Event::Token { text } => {
                let mut e = self.etat.lock().unwrap();
                if e.dire {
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
            Event::Answer { .. } | Event::Echec { .. } => {
                let mut e = self.etat.lock().unwrap();
                if let Event::Answer { ctx_used, .. } = ev {
                    // Conversation résumée ou refaite : son carnet n'y est plus.
                    if *ctx_used < e.contexte {
                        e.carnet.oublier_lecture();
                    }
                    e.contexte = *ctx_used;
                }
                if std::mem::take(&mut e.dire) {
                    if let Some(s) = e.session.clone() {
                        if !e.commencee {
                            s.begin_answer();
                            if matches!(ev, Event::Echec { .. }) {
                                s.say("Désolée, je n'ai pas réussi à répondre.");
                                if !self.cfg.parole() {
                                    s.jouer_reflexe("echec");
                                }
                            }
                        }
                        // Rien à dire : pas de fin de phrase à attendre.
                        if !e.commencee && std::mem::take(&mut e.veille_apres) {
                            s.sleep();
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
            e.eveillee = false;
            e.a_dire.clear();
            e.dire = false;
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
                let manquants = cfg.manquants();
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
                        s.definir_reflexes(e.carnet.reflexes.clone());
                        s.premier_reveil(e.naissance == Some(Phase::ANaitre));
                        s.sans_veille(e.naissance == Some(Phase::Decouvre));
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
            VoiceEvent::Awake => {
                self.etat.lock().unwrap().eveillee = true;
                EvVoix::Eveillee
            }
            VoiceEvent::Asleep => {
                self.etat.lock().unwrap().eveillee = false;
                EvVoix::EnVeille
            }
            VoiceEvent::PlusieursVoix => {
                self.etat.lock().unwrap().plusieurs_voix = true;
                return;
            }
            VoiceEvent::Prosody(p) => {
                self.humeur.ton_entendu(p);
                return;
            }
            VoiceEvent::Unfinished(texte) => {
                let texte = embryon_naissance::prenom_transcrit(&texte);
                let ferme = self
                    .app
                    .try_state::<Arc<crate::verrou::Verrou>>()
                    .is_some_and(|v| v.est_ferme());
                if let Some(a) = self.agent().filter(|_| !ferme) {
                    a.send(if embryon_runtime::contexte::assez_dit(&texte) {
                        Request::Brouillon {
                            texte,
                            voix: true,
                            lire: false,
                        }
                    } else {
                        Request::Present
                    });
                }
                return;
            }
            VoiceEvent::Request(texte) => {
                let texte = embryon_naissance::prenom_transcrit(&texte);
                // Verrouillée, elle n'écoute que la voix de Jérémie, si elle la connaît.
                if let Some(v) = self.app.try_state::<Arc<crate::verrou::Verrou>>() {
                    let connue = matches!(self.etat.lock().unwrap().empreinte, Some(Some(_)));
                    if v.est_ferme() && !connue {
                        return;
                    }
                    if connue {
                        v.activite();
                    }
                }
                let Some(agent) = self.agent() else { return };
                let (id, plusieurs_voix) = {
                    let mut e = self.etat.lock().unwrap();
                    e.numero += 1;
                    let id = PREMIER_NUMERO + e.numero;
                    e.a_dire.insert(id);
                    // Née ici, elle apprend sa voix en l'écoutant.
                    if e.naissance.is_some() && matches!(e.empreinte, Some(None)) {
                        if let Some(s) = &e.session {
                            s.retenir_voix();
                        }
                    }
                    (id, std::mem::take(&mut e.plusieurs_voix))
                };
                tracing::info!(
                    "voix : demande {id}, {} mots",
                    texte.split_whitespace().count()
                );
                self.message_recu(&texte);
                let (note, carnet) = if self.cfg.parole() {
                    (embryon_runtime::contexte::NOTE_ORALE, None)
                } else {
                    let relu = self.etat.lock().unwrap().carnet.relire();
                    (embryon_runtime::contexte::NOTE_SONS, relu)
                };
                let indices = self.humeur.indices_voix();
                let (note_vision, image) = self.vision.joindre(&texte, None);
                // La page prépare la bulle de ce numéro avant que la réponse n'arrive.
                self.emettre(EvVoix::Requete {
                    texte: texte.clone(),
                    id,
                });
                agent.send(Request::Send {
                    text: texte,
                    image,
                    id,
                    contexte: crate::humeur::reunir([
                        Some(note.into()),
                        carnet,
                        plusieurs_voix.then(|| NOTE_VOIX.into()),
                        note_vision,
                        crate::humeur::note(&indices),
                        crate::ambiance::note(),
                    ]),
                });
                return;
            }
            VoiceEvent::Interrupted => {
                tracing::info!("voix : il lui coupe la parole");
                crate::bureau::arreter(&self.app);
                let mut e = self.etat.lock().unwrap();
                e.a_dire.clear();
                e.dire = false;
                e.commencee = false;
                e.veille_apres = false;
                drop(e);
                // Inutile de finir d'écrire une réponse qu'il a coupée.
                if let Some(a) = self.agent() {
                    a.send(Request::Stop);
                }
                EvVoix::Interrompue
            }
            VoiceEvent::StrangerIgnored { .. } => EvVoix::VoixInconnue,
            VoiceEvent::Error(message) => EvVoix::Erreur { message },
            VoiceEvent::Overheard(_) => EvVoix::Endormie,
            VoiceEvent::Speaking => {
                crate::ambiance::elle_joue(true);
                EvVoix::Parle { oui: true }
            }
            VoiceEvent::SpokenDone => {
                crate::ambiance::elle_joue(false);
                let mut e = self.etat.lock().unwrap();
                if std::mem::take(&mut e.veille_apres) {
                    if let Some(s) = e.session.clone() {
                        s.sleep();
                    }
                }
                EvVoix::Parle { oui: false }
            }
            VoiceEvent::Silent(oui) => EvVoix::MicroMuet { oui },
            VoiceEvent::Enrolling {
                index,
                total,
                phrase,
                retry,
            } => EvVoix::Empreinte {
                numero: index + 1,
                total,
                phrase,
                refaire: retry,
            },
            VoiceEvent::Enrolled(p) => {
                if let Some(a) = self.agent() {
                    a.send(Request::SetMeta {
                        key: CLE_EMPREINTE.into(),
                        value: p.to_json(),
                    });
                }
                let coherence = p.self_score;
                self.etat.lock().unwrap().empreinte = Some(Some(p));
                EvVoix::EmpreinteFaite { coherence }
            }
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

/// Réveille Embryon d'un clic, sans la phrase.
#[tauri::command]
pub fn voix_reveiller(voix: tauri::State<'_, Arc<Voix>>) {
    if let Some(s) = voix.session() {
        s.wake();
    }
}

/// Enregistre l'empreinte vocale (cinq phrases à lire), ou abandonne.
#[tauri::command]
pub fn voix_empreinte(
    voix: tauri::State<'_, Arc<Voix>>,
    agent: tauri::State<'_, AgentHandle>,
    annuler: bool,
) -> Result<(), String> {
    let s = voix
        .session()
        .ok_or("Allume d'abord le micro, avec son bouton en haut de la fenêtre.")?;
    if annuler {
        s.cancel_enroll();
    } else {
        agent.send(Request::Stop);
        voix.se_taire();
        s.enroll();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn annonces_selon_l_outil() {
        assert_eq!(annonce_orale(None, 1), Some("Laisse-moi réfléchir."));
        assert_eq!(annonce_orale(Some("chercher_web"), 0), Some("Je cherche."));
        assert_eq!(
            annonce_orale(Some("regarder_ecran"), 0),
            Some("Je regarde.")
        );
        assert_eq!(annonce_orale(Some("creer_image"), 2), Some("C'est parti."));
        assert_eq!(annonce_orale(Some("faire_un_geste"), 0), None);
    }

    #[test]
    fn debit_et_volume() {
        let douce = regler_allure(Allure::default(), "plus_lent", "plus_bas").unwrap();
        assert!(douce.debit < 0.9 && douce.volume < 0.7);
        assert_eq!(regler_allure(douce, "", "").unwrap(), douce);
        assert_eq!(
            regler_allure(douce, "normal", "normal").unwrap(),
            Allure::default()
        );
        // Au bout : plus rien ne change, et elle le dira.
        let bout = (0..9).fold(douce, |a, _| regler_allure(a, "plus_lent", "").unwrap());
        assert_eq!(regler_allure(bout, "plus_lent", "").unwrap(), bout);
        assert!(regler_allure(douce, "tendre", "").is_err());
        // Un volume seul ne doit pas passer pour un débit plus lent.
        let bas = regler_allure(Allure::default(), "", "plus_bas").unwrap();
        assert_eq!(
            decrire_allure(Allure::default(), bas),
            "débit inchangé (100 %), volume plus bas (65 %), timbre inchangé"
        );
    }
}
