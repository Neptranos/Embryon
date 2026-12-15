//! Écoute : détection de parole (Silero VAD), découpage en extraits,
//! empreinte vocale, transcription, et détection d'interruption pendant
//! qu'Embryon parle (« barge-in »).
//!
//! L'écoute travaille sur de l'audio mono 16 kHz, d'où qu'il vienne (micro,
//! fichier) : c'est ce qui permet de la tester en CI sans carte son.

use std::collections::VecDeque;

use anyhow::{anyhow, Result};
use sherpa_onnx::{SileroVadModelConfig, VadModelConfig, VoiceActivityDetector};

use crate::config::VoiceConfig;
use crate::dialogue::Speaker;
use crate::stt::{path, Transcriber};
use crate::voiceprint::{VoiceEncoder, VoicePrint};
use crate::SAMPLE_RATE;

/// Ce que l'écoute a perçu.
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// Début de parole.
    SpeechStart,
    /// L'utilisateur parle pendant qu'Embryon parle : il faut se taire.
    BargeIn { score: f32 },
    /// Extrait complet transcrit.
    Speech {
        text: String,
        speaker: Speaker,
        /// Score d'empreinte vocale (si une empreinte existe).
        score: Option<f32>,
        seconds: f32,
    },
}

/// Écoute en continu.
pub struct Listener {
    vad: VoiceActivityDetector,
    stt: Transcriber,
    encoder: VoiceEncoder,
    print: Option<VoicePrint>,
    speaker_threshold: f32,
    barge_in: bool,
    barge_in_samples: usize,
    /// Derniers échantillons reçus (pour l'analyse d'une interruption).
    history: VecDeque<f32>,
    /// Nombre total d'échantillons reçus.
    pos: usize,
    in_speech: bool,
    onset: usize,
    barge_checked: bool,
}

const WINDOW: i32 = 512;
const HISTORY_S: usize = 4;

impl Listener {
    pub fn load(cfg: &VoiceConfig, print: Option<VoicePrint>) -> Result<Self> {
        let vc = VadModelConfig {
            silero_vad: SileroVadModelConfig {
                model: Some(path(cfg.paths().vad())?),
                threshold: cfg.vad_threshold,
                min_silence_duration: 0.6,
                min_speech_duration: 0.25,
                max_speech_duration: 20.0,
                window_size: WINDOW,
            },
            sample_rate: SAMPLE_RATE,
            num_threads: 1,
            ..Default::default()
        };
        let vad = VoiceActivityDetector::create(&vc, 30.0)
            .ok_or_else(|| anyhow!("chargement du détecteur de parole impossible"))?;
        Ok(Self {
            vad,
            stt: Transcriber::load(cfg)?,
            encoder: VoiceEncoder::load(cfg)?,
            print,
            speaker_threshold: cfg.speaker_threshold,
            barge_in: cfg.barge_in,
            barge_in_samples: (cfg.barge_in_s * SAMPLE_RATE as f32) as usize,
            history: VecDeque::with_capacity(HISTORY_S * SAMPLE_RATE as usize),
            pos: 0,
            in_speech: false,
            onset: 0,
            barge_checked: false,
        })
    }

    pub fn transcriber(&self) -> &Transcriber {
        &self.stt
    }

    pub fn encoder(&self) -> &VoiceEncoder {
        &self.encoder
    }

    pub fn set_voiceprint(&mut self, print: Option<VoicePrint>) {
        self.print = print;
    }

    pub fn has_voiceprint(&self) -> bool {
        self.print.is_some()
    }

    /// Qui parle dans cet extrait ?
    pub fn identify(&self, samples: &[f32]) -> (Speaker, Option<f32>) {
        let Some(print) = &self.print else {
            return (Speaker::Unknown, None);
        };
        match self.encoder.embed(samples) {
            Some(e) => {
                let s = print.score(&e);
                let who = if s >= self.speaker_threshold {
                    Speaker::Owner
                } else {
                    Speaker::Stranger
                };
                (who, Some(s))
            }
            // Trop court pour juger : on ne fait pas confiance.
            None => (Speaker::Stranger, None),
        }
    }

    /// Traite un morceau d'audio mono 16 kHz.
    /// `speaking` : Embryon est en train de répondre (réflexion ou parole).
    pub fn feed(&mut self, samples: &[f32], speaking: bool) -> Vec<Heard> {
        let mut out = Vec::new();
        self.history.extend(samples.iter().copied());
        let cap = HISTORY_S * SAMPLE_RATE as usize;
        while self.history.len() > cap {
            self.history.pop_front();
        }
        self.pos += samples.len();
        self.vad.accept_waveform(samples);

        let det = self.vad.detected();
        if det && !self.in_speech {
            // La détection confirme la parole après ~0,25 s : on recule d'autant.
            self.onset = self.pos.saturating_sub(SAMPLE_RATE as usize / 4);
            self.barge_checked = false;
            out.push(Heard::SpeechStart);
        }
        self.in_speech = det;

        if det && speaking && self.barge_in && !self.barge_checked && self.print.is_some() {
            let spoken = self.pos - self.onset;
            if spoken >= self.barge_in_samples {
                self.barge_checked = true;
                let take = spoken.min(self.history.len());
                let recent: Vec<f32> = self
                    .history
                    .iter()
                    .skip(self.history.len() - take)
                    .copied()
                    .collect();
                if let (Speaker::Owner, Some(score)) = self.identify(&recent) {
                    out.push(Heard::BargeIn { score });
                }
            }
        }

        while let Some(seg) = self.vad.front() {
            let samples = seg.samples().to_vec();
            self.vad.pop();
            out.push(self.process_segment(&samples));
        }
        out
    }

    /// Fin du flux (fichier) : traite la parole en cours.
    pub fn flush(&mut self) -> Vec<Heard> {
        self.vad.flush();
        let mut out = Vec::new();
        while let Some(seg) = self.vad.front() {
            let samples = seg.samples().to_vec();
            self.vad.pop();
            out.push(self.process_segment(&samples));
        }
        self.in_speech = false;
        out
    }

    fn process_segment(&self, samples: &[f32]) -> Heard {
        let (speaker, score) = self.identify(samples);
        // Une voix étrangère n'est même pas transcrite (vie privée, temps de calcul),
        // sauf sans empreinte où l'on ne peut pas trier.
        let text = if speaker == Speaker::Stranger {
            String::new()
        } else {
            self.stt.transcribe(samples)
        };
        Heard::Speech {
            text,
            speaker,
            score,
            seconds: samples.len() as f32 / SAMPLE_RATE as f32,
        }
    }
}
