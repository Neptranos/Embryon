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

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;

use crate::aec::EchoCanceller;
use crate::audio::{Microphone, Player};
use crate::config::VoiceConfig;
use crate::dialogue::{Dialogue, Outcome};
use crate::filtered::FilteredResampler as Resampler;
use crate::listener::{Heard, Listener};
use crate::text::{clean_for_speech, SentenceSplitter};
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
    /// Demande de l'utilisateur, à envoyer à l'agent.
    Request(String),
    /// L'utilisateur a coupé la parole : abandonner la réponse en cours.
    Interrupted,
    /// Voix étrangère ignorée.
    StrangerIgnored { score: Option<f32> },
    /// Entendu en veille, sans phrase de réveil (pour le journal).
    Overheard(String),
    /// Réponse entièrement dite.
    SpokenDone,
    /// Erreur (la session continue).
    Error(String),
}

enum SpeakCmd {
    Begin,
    Piece(String),
    End,
    Stop,
    Quit,
}

/// Session vocale active. S'arrête à sa destruction.
pub struct VoiceSession {
    speak_tx: Sender<SpeakCmd>,
    quit: Arc<AtomicBool>,
    turn: Arc<AtomicBool>,
    generation: Arc<AtomicU64>,
}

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
        let (speak_tx, speak_rx) = channel::<SpeakCmd>();

        // Chargements (erreurs remontées tout de suite).
        let tts = Synthesizer::load(&cfg)?;
        let mut listener = Listener::load(&cfg, print)?;
        let has_print = listener.has_voiceprint();

        // Fil de parole : il possède le lecteur audio. Ce qu'il joue est copié
        // vers l'écoute pour l'annulation d'écho.
        let (tap_tx, tap_rx) = channel::<Vec<f32>>();
        let (ready_tx, ready_rx) = channel::<Result<(String, u32, PlayerHandle)>>();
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
                        PlayerHandle::from(&player),
                    )));
                    speak_loop(&tts, &player, &speak_rx, &turn, &generation, &*emit);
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
            let speak_tx = speak_tx.clone();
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
                    while !quit.load(Ordering::SeqCst) {
                        let chunk = match mic_rx.recv_timeout(Duration::from_millis(200)) {
                            Ok(c) => c,
                            Err(RecvTimeoutError::Timeout) => Vec::new(),
                            Err(RecvTimeoutError::Disconnected) => break,
                        };
                        let now = t0.elapsed().as_secs_f64();
                        let speaking = turn.load(Ordering::SeqCst);
                        if dialogue.tick(speaking, now) {
                            emit(VoiceEvent::Asleep);
                        }
                        if chunk.is_empty() {
                            continue;
                        }
                        // Référence d'abord (ce qui a été joué), puis le micro sans l'écho.
                        while let Ok(r) = tap_rx.try_recv() {
                            aec.push_render(&render_rs.process(&r, false));
                        }
                        let samples = aec.process_capture(&resampler.process(&chunk, false));
                        for h in listener.feed(&samples, speaking) {
                            match h {
                                Heard::SpeechStart => {}
                                Heard::BargeIn { .. } => {
                                    generation.fetch_add(1, Ordering::SeqCst);
                                    player_handle.stop();
                                    let _ = speak_tx.send(SpeakCmd::Stop);
                                    turn.store(false, Ordering::SeqCst);
                                    dialogue.touch(now);
                                    emit(VoiceEvent::Interrupted);
                                }
                                Heard::Speech {
                                    text,
                                    speaker,
                                    score,
                                    audio,
                                    ..
                                } => {
                                    let ton = crate::prosodie::mesurer(&audio, 16_000, &text);
                                    let speaking = turn.load(Ordering::SeqCst);
                                    match dialogue.on_speech(&text, speaker, speaking, now) {
                                        Outcome::Ignore => {
                                            if !dialogue.is_awake() && !text.is_empty() {
                                                emit(VoiceEvent::Overheard(text));
                                            }
                                        }
                                        Outcome::Stranger => {
                                            emit(VoiceEvent::StrangerIgnored { score })
                                        }
                                        Outcome::Wake { request } => {
                                            emit(VoiceEvent::Awake);
                                            match request {
                                                Some(r) => {
                                                    turn.store(true, Ordering::SeqCst);
                                                    emit(VoiceEvent::Prosody(ton));
                                                    emit(VoiceEvent::Request(r));
                                                }
                                                None => {
                                                    let a = ACKS[ack % ACKS.len()];
                                                    ack += 1;
                                                    turn.store(true, Ordering::SeqCst);
                                                    let _ = speak_tx.send(SpeakCmd::Begin);
                                                    let _ =
                                                        speak_tx.send(SpeakCmd::Piece(a.into()));
                                                    let _ = speak_tx.send(SpeakCmd::End);
                                                }
                                            }
                                        }
                                        Outcome::Request(r) => {
                                            // Une nouvelle demande pendant une réponse la remplace.
                                            if speaking {
                                                generation.fetch_add(1, Ordering::SeqCst);
                                                player_handle.stop();
                                                let _ = speak_tx.send(SpeakCmd::Stop);
                                                emit(VoiceEvent::Interrupted);
                                            }
                                            turn.store(true, Ordering::SeqCst);
                                            emit(VoiceEvent::Prosody(ton));
                                            emit(VoiceEvent::Request(r));
                                        }
                                        Outcome::Sleep => {
                                            turn.store(true, Ordering::SeqCst);
                                            let _ = speak_tx.send(SpeakCmd::Begin);
                                            let _ = speak_tx
                                                .send(SpeakCmd::Piece("À plus tard.".into()));
                                            let _ = speak_tx.send(SpeakCmd::End);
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
            quit,
            turn,
            generation,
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

    /// Se tait immédiatement.
    pub fn stop_speaking(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        let _ = self.speak_tx.send(SpeakCmd::Stop);
    }
}

impl Drop for VoiceSession {
    fn drop(&mut self) {
        self.quit.store(true, Ordering::SeqCst);
        let _ = self.speak_tx.send(SpeakCmd::Quit);
    }
}

/// Commande d'arrêt du lecteur, utilisable depuis le fil d'écoute.
#[derive(Clone)]
struct PlayerHandle(Arc<dyn Fn() + Send + Sync>);

impl PlayerHandle {
    fn from(p: &Player) -> Self {
        let c = p.control();
        Self(Arc::new(move || c.stop()))
    }
    fn stop(&self) {
        (self.0)()
    }
}

fn speak_loop(
    tts: &Synthesizer,
    player: &Player,
    rx: &Receiver<SpeakCmd>,
    turn: &AtomicBool,
    generation: &AtomicU64,
    emit: &dyn Fn(VoiceEvent),
) {
    let mut splitter = SentenceSplitter::new();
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
            let s = clean_for_speech(s);
            if s.is_empty() {
                return;
            }
            match tts.speak(&s) {
                // Une interruption pendant la synthèse rend la phrase caduque.
                Ok(sp) if generation.load(Ordering::SeqCst) == gen => player.enqueue(&sp),
                Ok(_) => {}
                Err(e) => emit(VoiceEvent::Error(format!("{e:#}"))),
            }
        };
        match cmd {
            Some(SpeakCmd::Begin) => {
                splitter = SentenceSplitter::new();
                gen = generation.load(Ordering::SeqCst);
                active = true;
                ending = false;
            }
            Some(SpeakCmd::Piece(p)) if active => {
                for s in splitter.push(&p) {
                    say(&s, gen);
                }
            }
            Some(SpeakCmd::Piece(_)) => {}
            Some(SpeakCmd::End) if active => {
                if let Some(rest) = splitter.finish() {
                    say(&rest, gen);
                }
                ending = true;
            }
            Some(SpeakCmd::End) => {}
            Some(SpeakCmd::Stop) => {
                player.stop();
                splitter = SentenceSplitter::new();
                active = false;
                ending = false;
            }
            Some(SpeakCmd::Quit) => return,
            None => {}
        }
        if generation.load(Ordering::SeqCst) != gen && active {
            player.stop();
            active = false;
            ending = false;
        }
        if ending && !player.is_playing() {
            ending = false;
            active = false;
            turn.store(false, Ordering::SeqCst);
            emit(VoiceEvent::SpokenDone);
        }
    }
}
