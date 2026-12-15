//! Changement de fréquence d'échantillonnage (micro 48 kHz → 16 kHz, etc.).

use sherpa_onnx::LinearResampler;

/// Rééchantillonneur en continu.
pub struct Resampler {
    inner: Option<LinearResampler>,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        let inner = (from != to)
            .then(|| LinearResampler::create(from as i32, to as i32))
            .flatten();
        Self { inner }
    }

    /// `flush` : dernier morceau du flux.
    pub fn process(&self, samples: &[f32], flush: bool) -> Vec<f32> {
        match &self.inner {
            Some(r) => r.resample(samples, flush),
            None => samples.to_vec(),
        }
    }
}
