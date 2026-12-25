//! Synthèse vocale hors ligne : Supertonic 3 (Supertone, MIT) via sherpa-onnx,
//! sur le processeur. Voix féminine douce par défaut (F5), en français.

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

/// Synthétiseur (texte → parole).
pub struct Synthesizer {
    tts: OfflineTts,
    voice: i32,
    speed: f32,
    steps: i32,
}

impl Synthesizer {
    pub fn load(cfg: &VoiceConfig) -> Result<Self> {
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
            tts,
            voice: cfg.voice,
            speed: cfg.speed,
            steps: cfg.tts_steps,
        })
    }

    pub fn set_voice(&mut self, voice: i32) {
        self.voice = voice;
    }

    pub fn num_voices(&self) -> i32 {
        self.tts.num_speakers()
    }

    /// Synthétise une phrase (ou un court paragraphe) en français.
    pub fn speak(&self, text: &str) -> Result<Speech> {
        let mut extra = HashMap::new();
        extra.insert("lang".to_string(), serde_json::json!("fr"));
        let g = GenerationConfig {
            sid: self.voice,
            speed: self.speed,
            num_steps: self.steps,
            extra: Some(extra),
            ..Default::default()
        };
        let a = self
            .tts
            .generate_with_config(text, &g, None::<fn(&[f32], f32) -> bool>)
            .ok_or_else(|| anyhow!("synthèse impossible"))?;
        Ok(Speech {
            samples: a.samples().to_vec(),
            sample_rate: a.sample_rate() as u32,
        })
    }
}
