//! Reconnaissance vocale hors ligne : Parakeet TDT 0.6B v3 (NVIDIA, CC-BY-4.0)
//! via sherpa-onnx, sur le processeur. Ponctuation et majuscules incluses ;
//! ~0,1 s de calcul par seconde de parole sur un Ryzen 5.

use anyhow::{anyhow, Result};
use sherpa_onnx::{OfflineRecognizer, OfflineRecognizerConfig, OfflineTransducerModelConfig};

use crate::config::{ModelPaths, VoiceConfig};
use crate::SAMPLE_RATE;

/// Transcripteur (parole → texte).
pub struct Transcriber {
    rec: OfflineRecognizer,
}

impl Transcriber {
    pub fn load(cfg: &VoiceConfig) -> Result<Self> {
        let p: ModelPaths = cfg.paths();
        let mut c = OfflineRecognizerConfig::default();
        c.model_config.transducer = OfflineTransducerModelConfig {
            encoder: Some(path(p.stt("encoder.int8.onnx"))?),
            decoder: Some(path(p.stt("decoder.int8.onnx"))?),
            joiner: Some(path(p.stt("joiner.int8.onnx"))?),
        };
        c.model_config.tokens = Some(path(p.stt("tokens.txt"))?);
        c.model_config.model_type = Some("nemo_transducer".into());
        c.model_config.num_threads = cfg.threads;
        let rec = OfflineRecognizer::create(&c)
            .ok_or_else(|| anyhow!("chargement de la reconnaissance vocale impossible"))?;
        Ok(Self { rec })
    }

    /// Transcrit un extrait mono 16 kHz.
    pub fn transcribe(&self, samples: &[f32]) -> String {
        self.transcribe_rate(SAMPLE_RATE, samples)
    }

    /// Transcrit un extrait mono à n'importe quelle fréquence.
    pub fn transcribe_rate(&self, rate: i32, samples: &[f32]) -> String {
        let s = self.rec.create_stream();
        s.accept_waveform(rate, samples);
        self.rec.decode(&s);
        s.get_result()
            .map(|r| r.text.trim().to_string())
            .unwrap_or_default()
    }
}

/// Chemin en texte, avec une erreur claire si le fichier manque.
pub(crate) fn path(p: std::path::PathBuf) -> Result<String> {
    if !p.exists() {
        return Err(anyhow!(
            "modèle vocal manquant : {} (lancer « embryon-voix installer »)",
            p.display()
        ));
    }
    Ok(p.to_string_lossy().into_owned())
}
