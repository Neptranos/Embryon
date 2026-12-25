//! Empreinte vocale : reconnaître la voix de l'utilisateur.
//!
//! Un modèle WeSpeaker (ResNet34, entraîné sur VoxCeleb, indépendant de la
//! langue) résume quelques secondes de voix en un vecteur. L'empreinte est la
//! moyenne des vecteurs de plusieurs phrases lues à l'enrôlement ; une voix est
//! reconnue si sa similarité cosinus avec l'empreinte dépasse le seuil.
//!
//! Limite assumée : une voix peut être imitée (enregistrement, clonage). Elle
//! sert à ignorer les autres voix et à confirmer les commandes courantes ; le
//! coffre reste protégé par le mot de passe (puis l'empreinte digitale).

use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use sherpa_onnx::{SpeakerEmbeddingExtractor, SpeakerEmbeddingExtractorConfig};

use crate::config::VoiceConfig;
use crate::stt::path;
use crate::SAMPLE_RATE;

/// Durée minimale d'un extrait pour une mesure fiable (secondes).
pub const MIN_SECONDS: f32 = 0.5;

/// Calcule le vecteur d'une voix.
pub struct VoiceEncoder {
    ex: SpeakerEmbeddingExtractor,
}

impl VoiceEncoder {
    pub fn load(cfg: &VoiceConfig) -> Result<Self> {
        let c = SpeakerEmbeddingExtractorConfig {
            model: Some(path(cfg.paths().speaker())?),
            num_threads: cfg.threads.min(2),
            ..Default::default()
        };
        let ex = SpeakerEmbeddingExtractor::create(&c)
            .ok_or_else(|| anyhow!("chargement du modèle d'empreinte vocale impossible"))?;
        Ok(Self { ex })
    }

    /// Vecteur normalisé d'un extrait mono 16 kHz (None si trop court).
    pub fn embed(&self, samples: &[f32]) -> Option<Vec<f32>> {
        if (samples.len() as f32) < MIN_SECONDS * SAMPLE_RATE as f32 {
            return None;
        }
        let s = self.ex.create_stream()?;
        s.accept_waveform(SAMPLE_RATE, samples);
        s.input_finished();
        if !self.ex.is_ready(&s) {
            return None;
        }
        self.ex.compute(&s).map(normalized)
    }
}

/// Empreinte vocale enregistrée (stockée chiffrée dans le coffre).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VoicePrint {
    /// Modèle utilisé (une empreinte ne se compare qu'avec le même modèle).
    pub model: String,
    /// Vecteur moyen normalisé.
    pub mean: Vec<f32>,
    /// Nombre de phrases enregistrées.
    pub samples: usize,
    /// Score moyen des phrases d'enrôlement contre l'empreinte (qualité).
    pub self_score: f32,
}

impl VoicePrint {
    /// Construit l'empreinte à partir des vecteurs de plusieurs phrases.
    pub fn enroll(embeddings: &[Vec<f32>]) -> Result<Self> {
        if embeddings.len() < 3 {
            bail!("il faut au moins 3 phrases pour l'empreinte vocale");
        }
        let dim = embeddings[0].len();
        let mut mean = vec![0.0; dim];
        for e in embeddings {
            if e.len() != dim {
                bail!("vecteurs de tailles différentes");
            }
            for (m, v) in mean.iter_mut().zip(e) {
                *m += v;
            }
        }
        let mean = normalized(mean);
        let self_score =
            embeddings.iter().map(|e| cosine(&mean, e)).sum::<f32>() / embeddings.len() as f32;
        Ok(Self {
            model: crate::config::SPEAKER_FILE.into(),
            mean,
            samples: embeddings.len(),
            self_score,
        })
    }

    /// Similarité (cosinus, -1 à 1) entre l'empreinte et un vecteur.
    pub fn score(&self, embedding: &[f32]) -> f32 {
        cosine(&self.mean, embedding)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("sérialisation de l'empreinte")
    }

    pub fn from_json(s: &str) -> Result<Self> {
        let p: Self = serde_json::from_str(s)?;
        if p.model != crate::config::SPEAKER_FILE {
            bail!(
                "empreinte faite avec un autre modèle ({}) : à refaire",
                p.model
            );
        }
        Ok(p)
    }
}

fn normalized(mut v: Vec<f32>) -> Vec<f32> {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if n > 0.0 {
        v.iter_mut().for_each(|x| *x /= n);
    }
    v
}

/// Similarité cosinus de deux vecteurs.
pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let na = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let nb = b.iter().map(|x| x * x).sum::<f32>().sqrt();
    if na == 0.0 || nb == 0.0 {
        0.0
    } else {
        dot / (na * nb)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enrolement_et_score() {
        let e = vec![
            vec![1.0, 0.1, 0.0],
            vec![0.9, 0.0, 0.1],
            vec![1.0, 0.05, 0.05],
        ];
        let p = VoicePrint::enroll(&e).unwrap();
        assert!(p.self_score > 0.95);
        assert!(p.score(&[1.0, 0.0, 0.0]) > 0.9);
        assert!(p.score(&[0.0, 1.0, 0.0]) < 0.2);
        let back = VoicePrint::from_json(&p.to_json()).unwrap();
        assert_eq!(back, p);
        assert!(VoicePrint::enroll(&e[..2]).is_err());
    }
}
