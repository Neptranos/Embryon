//! Conversation vocale en direct (duplex) : écoute permanente, réveil,
//! réponses lues phrase par phrase dès qu'elles arrivent, interruption.
//!
//! Deux fils :
//! - **écoute** : micro → 16 kHz → [`Listener`] → [`Dialogue`] → événements ;
//! - **parole** : morceaux de texte → phrases → synthèse → haut-parleur.
//!
//! L'application (ligne de commande ou fenêtre) relie la session à l'agent :
//! [`VoiceEvent::Request`] → message à l'agent ; morceaux de réponse →
//! [`VoiceSession::say`] ; fin de réponse → [`VoiceSession::end_answer`].

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;

use crate::aec::EchoCanceller;
use crate::allure::{Allure, Allureur};
use crate::apprise::{Avancee, VoixApprise};
use crate::audio::{Microphone, Player, PlayerControl};
use crate::config::VoiceConfig;
use crate::dialogue::{Dialogue, Outcome, Tour};
use crate::enrolement::{Enrolement, Lecture, COHERENCE_MIN, PHRASES};
use crate::filtered::FilteredResampler as Resampler;
use crate::listener::{Heard, Listener};
use crate::sons::{self, Geste, Reglages};
use crate::text::{clean_for_speech, Groupeur, SentenceSplitter};
use crate::tts::Synthesizer;
use crate::voiceprint::VoicePrint;
use crate::SAMPLE_RATE;

/// Événements de la session vocale.
#[derive(Debug, Clone, PartialEq)]
pub enum VoiceEvent {
    /// Prête : micro et sortie ouverts.
    Ready {
        input: String,
        output: String,
        voiceprint: bool,
    },
    /// Réveillée.
    Awake,
    /// Retour en veille.
    Asleep,
    /// Ton de la voix de la demande qui suit (émis juste avant `Request`).
    Prosody(crate::prosodie::Prosodie),
    /// Longue demande qu'il n'a pas finie : tout ce qu'il en a dit.
    Unfinished(String),
    /// Demande de l'utilisateur, à envoyer à l'agent.
    Request(String),
    /// L'utilisateur a coupé la parole : abandonner la réponse en cours.
    Interrupted,
    /// Voix étrangère ignorée.
    StrangerIgnored { score: Option<f32> },
    /// Entendu en veille, sans phrase de réveil (pour le journal).
    Overheard(String),
    /// Elle commence à parler.
    Speaking,
    /// Elle ne parle plus : réponse entièrement dite, ou coupée.
    SpokenDone,
    /// Le micro ne capte aucun son (`true`), ou de nouveau quelque chose (`false`).
    Silent(bool),
    /// Empreinte vocale : phrase à lire maintenant. `retry` : la lecture précédente
    /// n'allait pas.
    Enrolling {
        index: usize,
        total: usize,
        phrase: &'static str,
        retry: bool,
    },
    /// Empreinte vocale faite (et déjà active) : à ranger dans le coffre.
    Enrolled(VoicePrint),
    /// Apprentissage au fil de la conversation : deux personnes parlent autant l'une que
    /// l'autre, c'est à elle de demander qui est qui. L'apprentissage repart de zéro.
    PlusieursVoix,
    /// Erreur (la session continue).
    Error(String),
}

enum SpeakCmd {
    Begin,
    Piece(String),
    /// Un geste sonore, joué dès maintenant.
    Geste(Box<Geste>),
    End,
    Stop,
    Quit,
}

/// Demandes au fil d'écoute.
enum EcouteCmd {
    Reveiller,
    Endormir,
    Enroler,
    AnnulerEnrolement,
    Intervenir,
    RetenirVoix,
}

/// Session vocale active. S'arrête à sa destruction.
pub struct VoiceSession {
    speak_tx: Sender<SpeakCmd>,
    ecoute_tx: Sender<EcouteCmd>,
    quit: Arc<AtomicBool>,
    turn: Arc<AtomicBool>,
    generation: Arc<AtomicU64>,
    reflexes: Reflexes,
    /// Elle parle avec des mots ; sinon, seulement par des sons.
    parole: bool,
    premier_reveil: Arc<AtomicBool>,
    sans_veille: Arc<AtomicBool>,
}

/// Gestes qu'elle a inventés pour des moments où il faut réagir tout de suite, sans attendre
/// le modèle : « reveil », « veille »… Sans geste inventé, elle se tait.
pub type Reflexes = Arc<Mutex<BTreeMap<String, Geste>>>;

/// Silence numérique au bout duquel le micro est dit muet (s).
const MUET_S: f32 = 6.0;

/// Réponses courtes au réveil.
const ACKS: &[&str] = &["Oui ?", "Je t'écoute.", "Je suis là."];

impl VoiceSession {
    /// Charge les modèles, ouvre micro et haut-parleurs et démarre l'écoute.
    /// `emit` est appelé depuis le fil d'écoute ou de parole.
    pub fn start(
        cfg: VoiceConfig,
        print: Option<VoicePrint>,
        emit: impl Fn(VoiceEvent) + Send + Sync + 'static,
    ) -> Result<Self> {
        let emit = Arc::new(emit);
        let quit = Arc::new(AtomicBool::new(false));
        let turn = Arc::new(AtomicBool::new(false));
        let generation = Arc::new(AtomicU64::new(0));
        let premier_reveil = Arc::new(AtomicBool::new(false));
        let sans_veille = Arc::new(AtomicBool::new(false));
        let (speak_tx, speak_rx) = channel::<SpeakCmd>();
        let (ecoute_tx, ecoute_rx) = channel::<EcouteCmd>();

        // Chargements (erreurs remontées tout de suite).
        // Sans mots, pas de voix à charger : autant de mémoire rendue.
        let parole = cfg.parole();
        let tts = parole.then(|| Synthesizer::load(&cfg)).transpose()?;
        let reglages = cfg.reglages_sons();
        let reflexes = Reflexes::default();
        let mut listener = Listener::load(&cfg, print)?;
        let has_print = listener.has_voiceprint();

        // Fil de parole : il possède le lecteur audio. Ce qu'il joue est copié
        // vers l'écoute pour l'annulation d'écho.
        let (tap_tx, tap_rx) = channel::<Vec<f32>>();
        let (ready_tx, ready_rx) = channel::<Result<(String, u32, PlayerControl)>>();
        {
            let emit = emit.clone();
            let turn = turn.clone();
            let generation = generation.clone();
            let out_dev = cfg.output_device.clone();
            std::thread::Builder::new()
                .name("embryon-parole".into())
                .spawn(move || {
                    let player = match Player::open(out_dev.as_deref(), Some(tap_tx)) {
                        Ok(p) => p,
                        Err(e) => {
                            let _ = ready_tx.send(Err(e));
                            return;
                        }
                    };
                    let _ = ready_tx.send(Ok((
                        player.name.clone(),
                        player.sample_rate(),
                        player.control(),
                    )));
                    speak_loop(
                        tts.as_ref(),
                        reglages,
                        &player,
                        &speak_rx,
                        &turn,
                        &generation,
                        &*emit,
                    );
                })?;
        }
        let (out_name, out_rate, player_handle) = ready_rx.recv()??;

        // Fil d'écoute : il possède le micro.
        let (ready_tx, ready_rx) = channel::<Result<String>>();
        {
            let emit = emit.clone();
            let quit = quit.clone();
            let turn = turn.clone();
            let generation = generation.clone();
            let premier_reveil = premier_reveil.clone();
            let sans_veille = sans_veille.clone();
            let speak_tx = speak_tx.clone();
            let reflexes = reflexes.clone();
            std::thread::Builder::new()
                .name("embryon-ecoute".into())
                .spawn(move || {
                    let (mic_tx, mic_rx) = channel::<Vec<f32>>();
                    let mic = match Microphone::open(cfg.input_device.as_deref(), mic_tx) {
                        Ok(m) => m,
                        Err(e) => {
                            let _ = ready_tx.send(Err(e));
                            return;
                        }
                    };
                    let _ = ready_tx.send(Ok(mic.name.clone()));
                    let resampler = Resampler::new(mic.sample_rate, SAMPLE_RATE as u32);
                    let render_rs = Resampler::new(out_rate, SAMPLE_RATE as u32);
                    let mut aec = EchoCanceller::new();
                    let mut dialogue =
                        Dialogue::new(&cfg.wake_phrase, cfg.wake_threshold, cfg.idle_timeout_s);
                    let t0 = Instant::now();
                    let mut ack = 0usize;
                    let mut tour = Tour::default();
                    let mut enrolement: Option<Enrolement> = None;
                    let mut ancienne: Option<VoicePrint> = None;
                    let mut apprise = VoixApprise::default();
                    // Son de la dernière demande, tant que sa voix n'est pas connue.
                    let mut derniere: Option<(Vec<f32>, f32)> = None;
                    // Secondes de silence numérique (micro coupé dans Windows, casque éteint…).
                    let mut muet = 0.0f32;
                    // Se taire net, quoi qu'elle soit en train de dire ou de préparer.
                    let couper = || {
                        generation.fetch_add(1, Ordering::SeqCst);
                        player_handle.stop();
                        let _ = speak_tx.send(SpeakCmd::Stop);
                        turn.store(false, Ordering::SeqCst);
                    };
                    // Réaction immédiate : des mots, ou le geste qu'elle a inventé pour ce moment.
                    let reagir = |mots: &str, moment: &str| {
                        turn.store(true, Ordering::SeqCst);
                        let _ = speak_tx.send(SpeakCmd::Begin);
                        if parole {
                            let _ = speak_tx.send(SpeakCmd::Piece(mots.into()));
                        } else if let Some(g) = reflexes.lock().unwrap().get(moment) {
                            let _ = speak_tx.send(SpeakCmd::Geste(Box::new(g.clone())));
                        }
                        let _ = speak_tx.send(SpeakCmd::End);
                    };
                    let demander = |e: &Enrolement, retry: bool| {
                        emit(VoiceEvent::Enrolling {
                            index: e.numero(),
                            total: PHRASES.len(),
                            phrase: e.phrase(),
                            retry,
                        });
                    };
                    while !quit.load(Ordering::SeqCst) {
                        let chunk = match mic_rx.recv_timeout(Duration::from_millis(200)) {
                            Ok(c) => c,
                            Err(RecvTimeoutError::Timeout) => Vec::new(),
                            Err(RecvTimeoutError::Disconnected) => break,
                        };
                        let now = t0.elapsed().as_secs_f64();
                        while let Ok(c) = ecoute_rx.try_recv() {
                            match c {
                                EcouteCmd::Reveiller => {
                                    dialogue.set_awake(true, now);
                                    emit(VoiceEvent::Awake);
                                }
                                EcouteCmd::Endormir => {
                                    if dialogue.is_awake() {
                                        dialogue.set_awake(false, now);
                                        emit(VoiceEvent::Asleep);
                                    }
                                }
                                EcouteCmd::Enroler => {
                                    couper();
                                    ancienne = listener.take_voiceprint().or(ancienne.take());
                                    let e = Enrolement::default();
                                    demander(&e, false);
                                    enrolement = Some(e);
                                }
                                EcouteCmd::Intervenir => listener.intervenir(),
                                EcouteCmd::RetenirVoix => {
                                    let Some((son, secondes)) = derniere
                                        .take()
                                        .filter(|_| enrolement.is_none())
                                        .filter(|_| !listener.has_voiceprint())
                                    else {
                                        continue;
                                    };
                                    let Some(v) = listener.encoder().embed(&son) else {
                                        continue;
                                    };
                                    match apprise.entendre(v, secondes) {
                                        Avancee::Ecoute(_) => {}
                                        Avancee::PlusieursVoix => {
                                            apprise.recommencer();
                                            emit(VoiceEvent::PlusieursVoix);
                                        }
                                        Avancee::Prete(vecteurs) => {
                                            apprise.recommencer();
                                            match VoicePrint::enroll(&vecteurs) {
                                                Ok(p) if p.self_score >= COHERENCE_MIN => {
                                                    listener.set_voiceprint(Some(p.clone()));
                                                    emit(VoiceEvent::Enrolled(p));
                                                }
                                                Ok(p) => tracing::info!(
                                                    "voix pas assez nette ({:.2}), à réécouter",
                                                    p.self_score
                                                ),
                                                Err(e) => tracing::warn!("empreinte : {e:#}"),
                                            }
                                        }
                                    }
                                }
                                EcouteCmd::AnnulerEnrolement => {
                                    if enrolement.take().is_some() {
                                        listener.set_voiceprint(ancienne.take());
                                        emit(if dialogue.is_awake() {
                                            VoiceEvent::Awake
                                        } else {
                                            VoiceEvent::Asleep
                                        });
                                    }
                                }
                            }
                        }
                        let joue = player_handle.is_playing();
                        let actif = turn.load(Ordering::SeqCst) || joue || enrolement.is_some();
                        if sans_veille.load(Ordering::SeqCst) {
                            dialogue.touch(now);
                        }
                        if dialogue.tick(actif, now) {
                            emit(VoiceEvent::Asleep);
                        }
                        if chunk.is_empty() {
                            continue;
                        }
                        let duree = chunk.len() as f32 / mic.sample_rate as f32;
                        if chunk.iter().all(|x| x.abs() < 1e-5) {
                            let avant = muet;
                            muet += duree;
                            if avant < MUET_S && muet >= MUET_S {
                                emit(VoiceEvent::Silent(true));
                            }
                        } else if std::mem::take(&mut muet) >= MUET_S {
                            emit(VoiceEvent::Silent(false));
                        }
                        // Référence d'abord (ce qui a été joué), puis le micro sans l'écho.
                        let mut rendu = Vec::new();
                        while let Ok(r) = tap_rx.try_recv() {
                            rendu.extend(render_rs.process(&r, false));
                        }
                        aec.push_render(&rendu);
                        let brut = resampler.process(&chunk, false);
                        listener.entendre_brut(&rendu, &brut);
                        let samples = aec.process_capture(&brut);
                        for h in listener.feed(&samples, joue) {
                            match h {
                                Heard::SpeechStart => {}
                                Heard::EnCours { text } => {
                                    // Endormie, elle n'écoute que la phrase de réveil.
                                    if dialogue.is_awake() && enrolement.is_none() {
                                        dialogue.touch(now);
                                        emit(VoiceEvent::Unfinished(text));
                                    }
                                }
                                Heard::Suspendre => player_handle.suspendre(true),
                                // Un son sans mots, coupé puis repris plus tard, ne veut plus
                                // rien dire : elle en laisse la fin.
                                Heard::Reprendre if !parole => player_handle.stop(),
                                Heard::Reprendre => player_handle.suspendre(false),
                                // La demande est déjà partie : c'est elle qui lui a coupé la
                                // parole, et ce signal en retard l'annulerait.
                                Heard::BargeIn { .. } if tour.coupure_en_retard(now) => {
                                    player_handle.stop();
                                    dialogue.touch(now);
                                }
                                Heard::BargeIn { .. } => {
                                    couper();
                                    dialogue.touch(now);
                                    emit(VoiceEvent::Interrupted);
                                }
                                Heard::Speech {
                                    text,
                                    seconds,
                                    audio,
                                    ..
                                } if enrolement.is_some() => {
                                    let e = enrolement.as_mut().expect("vérifié");
                                    match e
                                        .lire(&text, seconds, || listener.encoder().embed(&audio))
                                    {
                                        Lecture::ARefaire => demander(e, true),
                                        Lecture::Suivante(_) => demander(e, false),
                                        Lecture::Finie(r) => {
                                            enrolement = None;
                                            dialogue.touch(now);
                                            match r {
                                                Ok(p) => {
                                                    ancienne = None;
                                                    listener.set_voiceprint(Some(p.clone()));
                                                    emit(VoiceEvent::Enrolled(p));
                                                    // Il est devant le micro : autant l'écouter.
                                                    dialogue.set_awake(true, now);
                                                    emit(VoiceEvent::Awake);
                                                }
                                                Err(e) => {
                                                    listener.set_voiceprint(ancienne.take());
                                                    emit(VoiceEvent::Error(format!("{e:#}")));
                                                }
                                            }
                                        }
                                    }
                                }
                                Heard::Speech {
                                    text,
                                    speaker,
                                    score,
                                    audio,
                                    pendant_lecture,
                                    seconds,
                                } => {
                                    let ton = crate::prosodie::mesurer(&audio, 16_000, &text);
                                    let speaking = turn.load(Ordering::SeqCst);
                                    // Jamais ce qui est entendu pendant qu'elle parle : ce
                                    // serait peut-être sa propre voix.
                                    derniere = (!pendant_lecture && !listener.has_voiceprint())
                                        .then_some((audio, seconds));
                                    match dialogue.on_speech(&text, speaker, pendant_lecture, now) {
                                        Outcome::Ignore => {
                                            if !dialogue.is_awake() && !text.is_empty() {
                                                emit(VoiceEvent::Overheard(text));
                                            } else if pendant_lecture {
                                                tracing::info!(
                                                    "parole ignorée pendant qu'elle parle"
                                                );
                                            }
                                        }
                                        Outcome::Stranger => {
                                            emit(VoiceEvent::StrangerIgnored { score })
                                        }
                                        Outcome::Wake { request } => {
                                            emit(VoiceEvent::Awake);
                                            // Le tout premier mot qu'on lui dit : c'est à elle
                                            // d'y répondre, pas à une phrase toute faite.
                                            let premier =
                                                premier_reveil.swap(false, Ordering::SeqCst);
                                            let request = request.or_else(|| {
                                                premier.then(|| cfg.wake_phrase.clone())
                                            });
                                            match request {
                                                Some(r) => {
                                                    turn.store(true, Ordering::SeqCst);
                                                    emit(VoiceEvent::Prosody(ton));
                                                    emit(VoiceEvent::Request(r));
                                                }
                                                None => {
                                                    let a = ACKS[ack % ACKS.len()];
                                                    ack += 1;
                                                    reagir(a, "reveil");
                                                }
                                            }
                                        }
                                        Outcome::Request(r) => {
                                            // Une nouvelle demande pendant une réponse la remplace,
                                            // comme la fin d'un son encore joué.
                                            if speaking || joue {
                                                couper();
                                                emit(VoiceEvent::Interrupted);
                                            }
                                            turn.store(true, Ordering::SeqCst);
                                            tour.demande(now);
                                            emit(VoiceEvent::Prosody(ton));
                                            emit(VoiceEvent::Request(r));
                                        }
                                        Outcome::Stop => {
                                            // Elle réfléchissait encore : inutile de finir.
                                            if speaking {
                                                couper();
                                                emit(VoiceEvent::Interrupted);
                                            }
                                        }
                                        Outcome::Sleep => {
                                            reagir("À plus tard.", "veille");
                                            emit(VoiceEvent::Asleep);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    drop(mic);
                })?;
        }
        let in_name = ready_rx.recv()??;
        emit(VoiceEvent::Ready {
            input: in_name,
            output: out_name,
            voiceprint: has_print,
        });
        Ok(Self {
            speak_tx,
            ecoute_tx,
            quit,
            turn,
            generation,
            reflexes,
            parole,
            premier_reveil,
            sans_veille,
        })
    }

    /// Début d'une réponse de l'agent.
    pub fn begin_answer(&self) {
        self.turn.store(true, Ordering::SeqCst);
        let _ = self.speak_tx.send(SpeakCmd::Begin);
    }

    /// Morceau de réponse (lu dès qu'une phrase est complète).
    pub fn say(&self, piece: &str) {
        let _ = self.speak_tx.send(SpeakCmd::Piece(piece.to_string()));
    }

    /// Joue un geste sonore maintenant, pendant une réponse ou en dehors.
    pub fn jouer(&self, geste: Geste) {
        let _ = self.speak_tx.send(SpeakCmd::Geste(Box::new(geste)));
    }

    /// Joue le geste inventé pour ce moment. `false` : elle n'en a pas encore.
    pub fn jouer_reflexe(&self, moment: &str) -> bool {
        let geste = self.reflexes.lock().unwrap().get(moment).cloned();
        let joue = geste.is_some();
        if let Some(g) = geste {
            self.jouer(g);
        }
        joue
    }

    /// Remplace les gestes des moments immédiats.
    pub fn definir_reflexes(&self, reflexes: BTreeMap<String, Geste>) {
        *self.reflexes.lock().unwrap() = reflexes;
    }

    /// Fin de la réponse : le reste est lu, puis [`VoiceEvent::SpokenDone`].
    pub fn end_answer(&self) {
        let _ = self.speak_tx.send(SpeakCmd::End);
    }

    /// Dit une phrase complète.
    pub fn speak(&self, text: &str) {
        self.begin_answer();
        self.say(text);
        self.end_answer();
    }

    /// Dit une phrase alors qu'il parle encore : elle lui laisse la parole s'il continue, et
    /// ce qu'il disait arrive ensuite.
    pub fn interject(&self, text: &str) {
        let _ = self.ecoute_tx.send(EcouteCmd::Intervenir);
        if self.parole {
            self.speak(text);
        } else {
            self.jouer_reflexe("intervention");
        }
    }

    /// Se tait immédiatement.
    pub fn stop_speaking(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        let _ = self.speak_tx.send(SpeakCmd::Stop);
        // Sans cela, elle se croirait encore en train de répondre et n'écouterait plus.
        self.turn.store(false, Ordering::SeqCst);
    }

    /// Réveille Embryon sans la phrase (clic dans la fenêtre).
    pub fn wake(&self) {
        let _ = self.ecoute_tx.send(EcouteCmd::Reveiller);
    }

    /// Met l'écoute en veille : il faudra la phrase de réveil, ou un clic.
    pub fn sleep(&self) {
        let _ = self.ecoute_tx.send(EcouteCmd::Endormir);
    }

    /// Elle n'a encore jamais été réveillée : la phrase de réveil, même seule, devient une
    /// demande ([`VoiceEvent::Request`]).
    pub fn premier_reveil(&self, oui: bool) {
        self.premier_reveil.store(oui, Ordering::SeqCst);
    }

    /// Pendant sa naissance, un long silence ne l'endort pas : elle resterait sourde à celui
    /// qui l'éveille. La veille demandée (« dors », le bouton) marche toujours.
    pub fn sans_veille(&self, oui: bool) {
        self.sans_veille.store(oui, Ordering::SeqCst);
    }

    /// La dernière demande est bien de l'utilisateur : elle sert à apprendre sa voix, sans
    /// phrases à lire. Sans effet si l'empreinte existe déjà. Finit par
    /// [`VoiceEvent::Enrolled`].
    pub fn retenir_voix(&self) {
        let _ = self.ecoute_tx.send(EcouteCmd::RetenirVoix);
    }

    /// Fait lire les phrases de l'empreinte vocale ([`VoiceEvent::Enrolling`]).
    pub fn enroll(&self) {
        let _ = self.ecoute_tx.send(EcouteCmd::Enroler);
    }

    /// Abandonne la lecture ; l'empreinte précédente reste active.
    pub fn cancel_enroll(&self) {
        let _ = self.ecoute_tx.send(EcouteCmd::AnnulerEnrolement);
    }
}

impl Drop for VoiceSession {
    fn drop(&mut self) {
        self.quit.store(true, Ordering::SeqCst);
        let _ = self.speak_tx.send(SpeakCmd::Quit);
    }
}

fn speak_loop(
    tts: Option<&Synthesizer>,
    reglages: Reglages,
    player: &Player,
    rx: &Receiver<SpeakCmd>,
    turn: &AtomicBool,
    generation: &AtomicU64,
    emit: &dyn Fn(VoiceEvent),
) {
    let mut splitter = SentenceSplitter::new();
    let mut groupe = Groupeur::default();
    let mut gen = generation.load(Ordering::SeqCst);
    let mut active = false;
    let mut ending = false;
    loop {
        let cmd = match rx.recv_timeout(Duration::from_millis(30)) {
            Ok(c) => Some(c),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let say = |s: &str, gen: u64| {
            let Some(tts) = tts else {
                return;
            };
            let sortie = player.control();
            let vers = Resampler::new(tts.sample_rate(), player.sample_rate());
            let mut allure = Allureur::new(Allure::actuelle(), tts.sample_rate());
            // Un peu d'avance avant de jouer : la voix ne doit pas hacher si le calcul traîne.
            let avance = player.sample_rate() as usize * 3 / 10;
            let mut attente = Vec::new();
            let mut lancee = player.is_playing();
            let stop = AtomicBool::new(false);
            let r = tts.speak_stream(s, &stop, &mut |bloc| {
                // Une interruption pendant la synthèse rend la phrase caduque.
                if generation.load(Ordering::SeqCst) != gen {
                    stop.store(true, Ordering::SeqCst);
                    return;
                }
                attente.extend(vers.process(&allure.traiter(bloc, false), false));
                if lancee || attente.len() >= avance {
                    lancee = true;
                    sortie.enqueue(std::mem::take(&mut attente));
                }
            });
            if generation.load(Ordering::SeqCst) == gen {
                attente.extend(vers.process(&allure.traiter(&[], true), true));
                sortie.enqueue(attente);
            }
            if let Err(e) = r {
                emit(VoiceEvent::Error(format!("{e:#}")));
            }
        };
        match cmd {
            Some(SpeakCmd::Begin) => {
                splitter = SentenceSplitter::new();
                groupe = Groupeur::default();
                gen = generation.load(Ordering::SeqCst);
                active = true;
                ending = false;
                // Sans mots, elle ne s'exprime que quand un geste part.
                if tts.is_some() {
                    emit(VoiceEvent::Speaking);
                }
            }
            Some(SpeakCmd::Geste(g)) => {
                if !active {
                    gen = generation.load(Ordering::SeqCst);
                    active = true;
                    ending = true;
                }
                emit(VoiceEvent::Speaking);
                let sortie = player.control();
                let vers = Resampler::new(sons::SAMPLE_RATE, player.sample_rate());
                // Le volume baisse avec le réglage de sa voix, mais ne dépasse jamais les
                // plafonds de l'instrument.
                let volume = Allure::actuelle().volume.min(1.0);
                let stop = AtomicBool::new(false);
                sons::rendre_flux(&g, reglages, &stop, &mut |bloc| {
                    if generation.load(Ordering::SeqCst) != gen {
                        stop.store(true, Ordering::SeqCst);
                        return;
                    }
                    let bloc: Vec<f32> = bloc.iter().map(|x| x * volume).collect();
                    sortie.enqueue(vers.process(&bloc, false));
                });
                if generation.load(Ordering::SeqCst) == gen {
                    sortie.enqueue(vers.process(&[], true));
                }
            }
            Some(SpeakCmd::Piece(_)) if tts.is_none() => {}
            Some(SpeakCmd::Piece(p)) if active => {
                for s in splitter.push(&p) {
                    groupe.ajouter(&clean_for_speech(&s));
                    if let Some(s) = groupe.pret(player.reste_s()) {
                        say(&s, gen);
                    }
                }
            }
            Some(SpeakCmd::Piece(_)) => {}
            Some(SpeakCmd::End) if active => {
                if let Some(rest) = splitter.finish() {
                    groupe.ajouter(&clean_for_speech(&rest));
                }
                if let Some(s) = groupe.finir() {
                    say(&s, gen);
                }
                ending = true;
            }
            Some(SpeakCmd::End) => {}
            Some(SpeakCmd::Stop) => {
                player.stop();
                splitter = SentenceSplitter::new();
                groupe = Groupeur::default();
                if std::mem::take(&mut active) {
                    emit(VoiceEvent::SpokenDone);
                }
                ending = false;
            }
            Some(SpeakCmd::Quit) => return,
            // Rien de neuf à lire : dire ce qui attend avant que le son ne s'arrête.
            None if active => {
                if let Some(s) = groupe.pret(player.reste_s()) {
                    say(&s, gen);
                }
            }
            None => {}
        }
        if generation.load(Ordering::SeqCst) != gen && active {
            player.stop();
            active = false;
            ending = false;
            emit(VoiceEvent::SpokenDone);
        }
        if ending && !player.is_playing() {
            ending = false;
            active = false;
            turn.store(false, Ordering::SeqCst);
            emit(VoiceEvent::SpokenDone);
        }
    }
}
