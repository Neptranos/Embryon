//! Conversion du son du micro vers le format de la reconnaissance vocale.

/// Mélange des canaux entrelacés en mono.
pub fn to_mono(interleaved: &[f32], channels: usize) -> Vec<f32> {
    if channels <= 1 {
        return interleaved.to_vec();
    }
    interleaved
        .chunks(channels)
        .map(|f| f.iter().sum::<f32>() / f.len() as f32)
        .collect()
}

/// Rééchantillonneur linéaire en continu (suffisant pour la voix vers 16 kHz).
#[derive(Debug, Clone)]
pub struct Resampler {
    step: f64,
    pos: f64,
    last: f32,
}

impl Resampler {
    /// De `from` Hz vers `to` Hz.
    pub fn new(from: u32, to: u32) -> Self {
        Self {
            step: from as f64 / to as f64,
            pos: 0.0,
            last: 0.0,
        }
    }

    /// Rééchantillonne un bloc ; l'état est gardé d'un bloc à l'autre.
    pub fn process(&mut self, input: &[f32]) -> Vec<f32> {
        let mut out = Vec::with_capacity((input.len() as f64 / self.step) as usize + 1);
        // pos est relatif au début de `input`, l'échantillon -1 étant `last`.
        while self.pos < input.len() as f64 - 1.0 || (input.len() == 1 && self.pos < 1.0) {
            let i = self.pos.floor();
            let frac = (self.pos - i) as f32;
            let a = if i < 0.0 {
                self.last
            } else {
                input[i as usize]
            };
            let b = input[((i + 1.0) as usize).min(input.len() - 1)];
            out.push(a + (b - a) * frac);
            self.pos += self.step;
        }
        if let Some(&l) = input.last() {
            self.last = l;
        }
        self.pos -= input.len() as f64;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mono_average() {
        assert_eq!(to_mono(&[1.0, 0.0, 0.5, 0.5], 2), vec![0.5, 0.5]);
    }

    #[test]
    fn resample_48k_to_16k_keeps_duration() {
        let mut r = Resampler::new(48_000, 16_000);
        let mut n = 0;
        for _ in 0..100 {
            n += r.process(&vec![0.1; 480]).len();
        }
        // 1 s à 48 kHz → ~16 000 échantillons.
        assert!((15_990..=16_010).contains(&n), "{n}");
    }

    #[test]
    fn resample_identity() {
        let mut r = Resampler::new(16_000, 16_000);
        let x: Vec<f32> = (0..100).map(|i| i as f32).collect();
        let y = r.process(&x);
        assert_eq!(&y[..5], &[0.0, 1.0, 2.0, 3.0, 4.0]);
    }
}
