//! Synthèse vocale hors ligne, sur le processeur, en français :
//! - Phonon 40M de Gradium (successeur de Pocket TTS), voix Coralie par défaut et Tiphaine,
//!   choisies par Jérémie le 2026-12-26 ;
//! - Pocket TTS de Kyutai (voix française « Estelle »), choisie par Jérémie le 2026-12-25 ;
//! - Supertonic 3 (Supertone, MIT) via sherpa-onnx, l'ancienne voix (F5), gardée en secours
//!   si Pocket TTS manque ou ne se charge pas.

use std::collections::HashMap;

use anyhow::{anyhow, Result};
use sherpa_onnx::{
    GenerationConfig, OfflineTts, OfflineTtsConfig, OfflineTtsModelConfig,
    OfflineTtsSupertonicModelConfig,
};

use crate::config::VoiceConfig;
use crate::stt::path;

/// Noms des voix Supertonic 3, dans l'ordre des numéros.
pub const VOICES: [&str; 10] = [
    "F1 (calme, posée, un peu grave)",
    "F2 (vive, enjouée)",
    "F3 (claire, présentatrice)",
    "F4 (nette, assurée)",
    "F5 (douce, bienveillante, apaisante)",
    "M1 (énergique)",
    "M2 (grave, posée)",
    "M3 (autoritaire)",
    "M4 (douce, jeune)",
    "M5 (chaleureuse, conteur)",
];

/// Audio synthétisé.
#[derive(Debug, Clone)]
pub struct Speech {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

impl Speech {
    pub fn duration_s(&self) -> f32 {
        self.samples.len() as f32 / self.sample_rate as f32
    }
}

enum Engine {
    Phonon(Box<embryon_pocket::phonon::Phonon>),
    Pocket(Box<embryon_pocket::Pocket>),
    Supertonic(OfflineTts),
}

/// Synthétiseur (texte → parole).
pub struct Synthesizer {
    engine: Engine,
    voice: i32,
    speed: f32,
    steps: i32,
}

impl Synthesizer {
    /// Charge le moteur choisi (`moteur` de la section `[voix]`) ; si Pocket TTS ne se charge
    /// pas, l'ancienne voix Supertonic prend le relais.
    pub fn load(cfg: &VoiceConfig) -> Result<Self> {
        if cfg.moteur == "phonon" {
            match Self::load_phonon(cfg) {
                Ok(s) => return Ok(s),
                Err(e) => tracing::warn!("Phonon indisponible, voix Estelle à la place : {e:#}"),
            }
        }
        if cfg.moteur != "supertonic" {
            match Self::load_pocket(cfg) {
                Ok(s) => return Ok(s),
                Err(e) => {
                    tracing::warn!("Pocket TTS indisponible, voix Supertonic à la place : {e:#}")
                }
            }
        }
        Self::load_supertonic(cfg)
    }

    fn load_phonon(cfg: &VoiceConfig) -> Result<Self> {
        let p = cfg.paths();
        let voix: Vec<(String, std::path::PathBuf)> = crate::config::PHONON_VOIX
            .iter()
            .map(|(nom, id)| (nom.to_string(), p.phonon_voix(id)))
            .collect();
        let defaut = crate::config::PHONON_VOIX
            .iter()
            .position(|(nom, _)| *nom == cfg.voix_phonon)
            .unwrap_or(0);
        let phonon = embryon_pocket::phonon::Phonon::load(
            &p.dir.join(crate::config::PHONON_DIR),
            "fr",
            &voix,
            crate::config::PHONON_VOIX[defaut].0,
            true,
            None,
        )?;
        Ok(Self {
            engine: Engine::Phonon(Box::new(phonon)),
            voice: defaut as i32,
            speed: 1.0,
            steps: 1,
        })
    }

    /// Nom de la voix en cours (Phonon), pour lui demander de changer.
    fn phonon_voix(&self) -> Option<&'static str> {
        crate::config::PHONON_VOIX
            .get(self.voice.max(0) as usize)
            .map(|(nom, _)| *nom)
    }

    fn load_pocket(cfg: &VoiceConfig) -> Result<Self> {
        let p = cfg.paths();
        let files = embryon_pocket::PocketFiles {
            language: "french".into(),
            model: p.pocket("model.safetensors"),
            tokenizer: p.pocket("tokenizer.json"),
            voice: p.pocket("estelle.safetensors"),
        };
        // Quatre fils : au-delà, Kyutai mesure plus de coût de répartition que de gain.
        let threads = cfg.threads.clamp(1, 4) as usize;
        let pocket = embryon_pocket::Pocket::load(&files, cfg.pocket_int8, threads, None)?;
        Ok(Self {
            engine: Engine::Pocket(Box::new(pocket)),
            voice: 0,
            speed: 1.0,
            steps: 1,
        })
    }

    fn load_supertonic(cfg: &VoiceConfig) -> Result<Self> {
        let p = cfg.paths();
        let c = OfflineTtsConfig {
            model: OfflineTtsModelConfig {
                supertonic: OfflineTtsSupertonicModelConfig {
                    duration_predictor: Some(path(p.tts("duration_predictor.int8.onnx"))?),
                    text_encoder: Some(path(p.tts("text_encoder.int8.onnx"))?),
                    vector_estimator: Some(path(p.tts("vector_estimator.int8.onnx"))?),
                    vocoder: Some(path(p.tts("vocoder.int8.onnx"))?),
                    tts_json: Some(path(p.tts("tts.json"))?),
                    unicode_indexer: Some(path(p.tts("unicode_indexer.bin"))?),
                    voice_style: Some(path(p.tts("voice.bin"))?),
                },
                num_threads: cfg.threads,
                ..Default::default()
            },
            ..Default::default()
        };
        let tts = OfflineTts::create(&c)
            .ok_or_else(|| anyhow!("chargement de la synthèse vocale impossible"))?;
        Ok(Self {
            engine: Engine::Supertonic(tts),
            voice: cfg.voice,
            speed: cfg.speed,
            steps: cfg.tts_steps,
        })
    }

    pub fn set_voice(&mut self, voice: i32) {
        self.voice = voice;
    }

    /// Nombre de voix du moteur (Phonon : Coralie puis Tiphaine ; Pocket TTS : Estelle seule).
    pub fn num_voices(&self) -> i32 {
        match &self.engine {
            Engine::Phonon(_) => crate::config::PHONON_VOIX.len() as i32,
            Engine::Pocket(_) => 1,
            Engine::Supertonic(t) => t.num_speakers(),
        }
    }

    /// Nom du moteur chargé, pour les journaux et l'auto-test.
    pub fn engine_name(&self) -> &'static str {
        match &self.engine {
            Engine::Phonon(_) => "Phonon 40M",
            Engine::Pocket(_) => "Pocket TTS (Estelle)",
            Engine::Supertonic(_) => "Supertonic 3",
        }
    }

    /// Synthétise une phrase (ou un court paragraphe) en français.
    pub fn speak(&self, text: &str) -> Result<Speech> {
        let tts = match &self.engine {
            Engine::Phonon(_) => {
                let mut samples = Vec::new();
                let stop = std::sync::atomic::AtomicBool::new(false);
                let sample_rate =
                    self.speak_stream(text, &stop, &mut |c: &[f32]| samples.extend_from_slice(c))?;
                return Ok(Speech {
                    samples,
                    sample_rate,
                });
            }
            Engine::Pocket(p) => {
                return Ok(Speech {
                    samples: p.speak(text)?,
                    sample_rate: p.sample_rate(),
                })
            }
            Engine::Supertonic(t) => t,
        };
        let mut extra = HashMap::new();
        extra.insert("lang".to_string(), serde_json::json!("fr"));
        let g = GenerationConfig {
            sid: self.voice,
            speed: self.speed,
            num_steps: self.steps,
            extra: Some(extra),
            ..Default::default()
        };
        let a = tts
            .generate_with_config(text, &g, None::<fn(&[f32], f32) -> bool>)
            .ok_or_else(|| anyhow!("synthèse impossible"))?;
        Ok(Speech {
            samples: a.samples().to_vec(),
            sample_rate: a.sample_rate() as u32,
        })
    }
}

impl Synthesizer {
    /// Fréquence du son produit.
    pub fn sample_rate(&self) -> u32 {
        match &self.engine {
            Engine::Phonon(p) => p.sample_rate(),
            Engine::Pocket(p) => p.sample_rate(),
            Engine::Supertonic(t) => t.sample_rate() as u32,
        }
    }

    /// Synthétise au fil du calcul : `on_chunk` reçoit chaque bloc de son dès qu'il est prêt
    /// (Pocket TTS : premier bloc en ~0,1 s). Le moteur Supertonic rend tout d'un bloc.
    /// Mettre `stop` à vrai arrête la synthèse au bloc suivant. Renvoie la fréquence du son.
    pub fn speak_stream(
        &self,
        text: &str,
        stop: &std::sync::atomic::AtomicBool,
        on_chunk: &mut (dyn FnMut(&[f32]) + Send),
    ) -> Result<u32> {
        match &self.engine {
            Engine::Phonon(p) => {
                p.speak_stream(text, self.phonon_voix(), stop, &mut |c: &[f32]| {
                    on_chunk(c);
                    Ok(())
                })?;
                Ok(p.sample_rate())
            }
            Engine::Pocket(p) => {
                p.speak_stream(text, stop, &mut |c: &[f32]| {
                    on_chunk(c);
                    Ok(())
                })?;
                Ok(p.sample_rate())
            }
            Engine::Supertonic(_) => {
                let s = self.speak(text)?;
                on_chunk(&s.samples);
                Ok(s.sample_rate)
            }
        }
    }
}
