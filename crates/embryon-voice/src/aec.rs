//! Annulation d'écho (WebRTC AEC3, port Rust pur « sonora »).
//!
//! Sans casque, le micro entend Embryon parler dans les haut-parleurs. On
//! donne à l'annuleur ce qui est joué (« référence ») et ce que capte le micro ;
//! il retire l'écho, ce qui laisse passer la voix de l'utilisateur seule,
//! même quand les deux parlent en même temps.

use sonora::config::EchoCanceller as EcConfig;
use sonora::{AudioProcessing, Config, StreamConfig};

use crate::SAMPLE_RATE;

/// Annuleur d'écho travaillant en mono 16 kHz, par trames de 10 ms.
pub struct EchoCanceller {
    apm: AudioProcessing,
    frame: usize,
    render: Vec<f32>,
    capture: Vec<f32>,
}

impl Default for EchoCanceller {
    fn default() -> Self {
        Self::new()
    }
}

impl EchoCanceller {
    pub fn new() -> Self {
        let sc = StreamConfig::new(SAMPLE_RATE as u32, 1);
        let config = Config {
            echo_canceller: Some(EcConfig::default()),
            ..Default::default()
        };
        let apm = AudioProcessing::builder()
            .config(config)
            .capture_config(sc)
            .render_config(sc)
            .build();
        Self {
            apm,
            frame: SAMPLE_RATE as usize / 100,
            render: Vec::new(),
            capture: Vec::new(),
        }
    }

    /// Ce qui vient d'être joué sur les haut-parleurs (16 kHz).
    pub fn push_render(&mut self, samples: &[f32]) {
        self.render.extend_from_slice(samples);
        let mut out = vec![0.0f32; self.frame];
        let n = self.render.len() / self.frame * self.frame;
        for f in self.render[..n].chunks(self.frame) {
            let _ = self.apm.process_render_f32(&[f], &mut [&mut out]);
        }
        self.render.drain(..n);
    }

    /// Ce que capte le micro (16 kHz) → le même son sans l'écho.
    /// Rend des trames complètes ; le reste attend le morceau suivant.
    pub fn process_capture(&mut self, samples: &[f32]) -> Vec<f32> {
        self.capture.extend_from_slice(samples);
        let n = self.capture.len() / self.frame * self.frame;
        let mut result = Vec::with_capacity(n);
        let mut out = vec![0.0f32; self.frame];
        for f in self.capture[..n].chunks(self.frame) {
            let clipped: Vec<f32> = f.iter().map(|x| x.clamp(-1.0, 1.0)).collect();
            match self.apm.process_capture_f32(&[&clipped], &mut [&mut out]) {
                Ok(()) => result.extend_from_slice(&out),
                Err(_) => result.extend_from_slice(f),
            }
        }
        self.capture.drain(..n);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retire_l_echo() {
        // Référence : bruit pseudo-aléatoire ; micro : la même chose atténuée, avec 30 ms de retard.
        let mut seed = 1u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5
        };
        let n = SAMPLE_RATE as usize * 4;
        let render: Vec<f32> = (0..n).map(|_| noise() * 0.5).collect();
        let delay = SAMPLE_RATE as usize * 3 / 100;
        let mic: Vec<f32> = (0..n)
            .map(|i| {
                if i >= delay {
                    render[i - delay] * 0.4
                } else {
                    0.0
                }
            })
            .collect();
        let mut ec = EchoCanceller::new();
        let mut out = Vec::new();
        for (r, c) in render.chunks(1600).zip(mic.chunks(1600)) {
            ec.push_render(r);
            out.extend(ec.process_capture(c));
        }
        let energy = |s: &[f32]| s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32;
        let last = SAMPLE_RATE as usize;
        let before = energy(&mic[n - last..]);
        let after = energy(&out[out.len() - last..]);
        let db = 10.0 * (after / before).log10();
        assert!(db < -10.0, "écho réduit de seulement {db:.1} dB");
    }
}
