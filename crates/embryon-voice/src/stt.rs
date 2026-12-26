//! Reconnaissance vocale hors ligne : Parakeet TDT 0.6B v3 (NVIDIA, CC-BY-4.0)
//! via sherpa-onnx, sur le processeur. Ponctuation et majuscules incluses ;
//! ~0,1 s de calcul par seconde de parole sur un Ryzen 5.

use anyhow::{anyhow, Result};
use sherpa_onnx::{OfflineRecognizer, OfflineRecognizerConfig, OfflineTransducerModelConfig};

use crate::config::{ModelPaths, VoiceConfig};
use crate::text::normalize;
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
    ///
    /// Le modèle connaît 25 langues et choisit seul : sur une longue phrase, il lui arrive de
    /// glisser du français vers l'anglais. On recommence alors autrement, et la version la
    /// moins anglaise est gardée (une vraie phrase en anglais le reste donc).
    pub fn transcribe(&self, samples: &[f32]) -> String {
        let mut texte = self.transcribe_rate(SAMPLE_RATE, samples);
        let mut derive = mots_anglais(&texte);
        if derive >= 2 {
            let fort = samples.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            let gain = 0.9 / fort.max(1e-3);
            let net: Vec<f32> = samples.iter().map(|x| x * gain).collect();
            let morceaux: Vec<String> = aux_silences(&net, 5)
                .iter()
                .map(|m| self.transcribe_rate(SAMPLE_RATE, m))
                .collect();
            for essai in [
                self.transcribe_rate(SAMPLE_RATE, &net),
                morceaux.join(" ").trim().to_owned(),
            ] {
                let d = mots_anglais(&essai);
                if d < derive && !essai.is_empty() {
                    (texte, derive) = (essai, d);
                }
            }
        }
        texte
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

/// Mots anglais courants qui n'existent pas en français.
fn mots_anglais(texte: &str) -> usize {
    normalize(texte)
        .split(' ')
        .filter(|m| {
            matches!(
                *m,
                "the" | "and" | "which" | "i" | "of" | "would" | "that" | "with" | "is" | "it"
            )
        })
        .count()
}

/// Découpe un son en morceaux de `max_s` secondes au plus, aux endroits les plus calmes.
fn aux_silences(son: &[f32], max_s: usize) -> Vec<&[f32]> {
    let sr = SAMPLE_RATE as usize;
    let (max, trame) = (max_s * sr, sr / 10);
    let mut morceaux = Vec::new();
    let mut reste = son;
    while reste.len() > max {
        let energie = |i: usize| reste[i..i + trame].iter().map(|x| x * x).sum::<f32>();
        let coupe = (max / 2..max - trame)
            .step_by(trame / 10)
            .min_by(|a, b| energie(*a).total_cmp(&energie(*b)))
            .map_or(max, |i| i + trame / 2);
        let (a, b) = reste.split_at(coupe);
        morceaux.push(a);
        reste = b;
    }
    morceaux.push(reste);
    morceaux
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glissement_vers_l_anglais() {
        let derive = "I would install the car, parce que le premier is déjà pris";
        assert!(mots_anglais(derive) >= 2);
        assert_eq!(
            mots_anglais("Il y a un second port, et la carte son est dans le premier."),
            0
        );
    }

    #[test]
    fn decoupe_aux_silences_sans_rien_perdre() {
        let sr = SAMPLE_RATE as usize;
        let mut son = vec![0.5f32; 12 * sr];
        son[4 * sr..4 * sr + sr / 5].fill(0.0);
        let m = aux_silences(&son, 5);
        assert_eq!(m.iter().map(|x| x.len()).sum::<usize>(), son.len());
        assert!((4 * sr..=4 * sr + sr / 5).contains(&m[0].len()));
        assert!(m.iter().all(|x| x.len() <= 5 * sr));
    }
}
