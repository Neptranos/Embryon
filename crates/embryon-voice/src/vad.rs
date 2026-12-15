//! Détection d'activité vocale par l'énergie, avec un plancher de bruit adaptatif.
//!
//! Simple et sans modèle : suffisant pour découper des phrases dans une pièce calme.
//! Le flux est découpé en trames de 30 ms ; une phrase commence après quelques trames
//! nettement au-dessus du bruit ambiant et se termine après un silence.

/// Réglages.
#[derive(Debug, Clone)]
pub struct VadConfig {
    /// Fréquence (Hz) du flux reçu.
    pub sample_rate: u32,
    /// Rapport énergie / bruit au-delà duquel une trame est de la parole.
    pub ratio: f32,
    /// Énergie RMS minimale d'une trame de parole (évite de réagir au souffle).
    pub min_rms: f32,
    /// Parole continue nécessaire pour démarrer une phrase (ms).
    pub start_ms: u32,
    /// Silence qui termine une phrase (ms).
    pub end_silence_ms: u32,
    /// Son gardé avant le début détecté (ms), pour ne pas couper la première syllabe.
    pub preroll_ms: u32,
    /// Durée maximale d'une phrase (ms).
    pub max_ms: u32,
    /// Phrases plus courtes ignorées (ms).
    pub min_ms: u32,
}

impl Default for VadConfig {
    fn default() -> Self {
        Self {
            sample_rate: 16_000,
            ratio: 3.0,
            min_rms: 0.01,
            start_ms: 120,
            end_silence_ms: 800,
            preroll_ms: 300,
            max_ms: 30_000,
            min_ms: 300,
        }
    }
}

const FRAME_MS: u32 = 30;

/// Découpeur de phrases.
#[derive(Debug)]
pub struct Vad {
    cfg: VadConfig,
    frame_len: usize,
    pending: Vec<f32>,
    noise: f32,
    preroll: std::collections::VecDeque<f32>,
    speech: Vec<f32>,
    in_speech: bool,
    voiced_run: u32,
    silence_run: u32,
}

impl Vad {
    /// Nouveau découpeur.
    pub fn new(cfg: VadConfig) -> Self {
        let frame_len = (cfg.sample_rate * FRAME_MS / 1000) as usize;
        Self {
            frame_len,
            pending: Vec::new(),
            noise: cfg.min_rms / cfg.ratio,
            preroll: std::collections::VecDeque::new(),
            speech: Vec::new(),
            in_speech: false,
            voiced_run: 0,
            silence_run: 0,
            cfg,
        }
    }

    /// Une phrase est-elle en cours ?
    pub fn in_speech(&self) -> bool {
        self.in_speech
    }

    /// Ajoute des échantillons ; renvoie les phrases terminées.
    pub fn push(&mut self, samples: &[f32]) -> Vec<Vec<f32>> {
        self.pending.extend_from_slice(samples);
        let mut out = Vec::new();
        let mut start = 0;
        while self.pending.len() - start >= self.frame_len {
            let frame: Vec<f32> = self.pending[start..start + self.frame_len].to_vec();
            start += self.frame_len;
            if let Some(u) = self.frame(&frame) {
                out.push(u);
            }
        }
        self.pending.drain(..start);
        out
    }

    fn frame(&mut self, frame: &[f32]) -> Option<Vec<f32>> {
        let rms = (frame.iter().map(|x| x * x).sum::<f32>() / frame.len() as f32).sqrt();
        let voiced = rms >= self.cfg.min_rms && rms >= self.noise * self.cfg.ratio;
        if !voiced && !self.in_speech {
            // Le plancher de bruit suit lentement l'ambiance (et vite vers le bas).
            let k = if rms < self.noise { 0.2 } else { 0.02 };
            self.noise += (rms - self.noise) * k;
        }
        let ms = |n: u32| n * FRAME_MS;

        if !self.in_speech {
            self.preroll.extend(frame.iter().copied());
            let max_pre =
                (self.cfg.sample_rate * (self.cfg.preroll_ms + self.cfg.start_ms) / 1000) as usize;
            while self.preroll.len() > max_pre {
                self.preroll.pop_front();
            }
            self.voiced_run = if voiced { self.voiced_run + 1 } else { 0 };
            if ms(self.voiced_run) >= self.cfg.start_ms {
                self.in_speech = true;
                self.silence_run = 0;
                self.speech = self.preroll.drain(..).collect();
            }
            return None;
        }

        self.speech.extend_from_slice(frame);
        self.silence_run = if voiced { 0 } else { self.silence_run + 1 };
        let len_ms = (self.speech.len() as u64 * 1000 / self.cfg.sample_rate as u64) as u32;
        if ms(self.silence_run) >= self.cfg.end_silence_ms || len_ms >= self.cfg.max_ms {
            self.in_speech = false;
            self.voiced_run = 0;
            let utterance = std::mem::take(&mut self.speech);
            let speech_ms = len_ms.saturating_sub(ms(self.silence_run));
            if speech_ms >= self.cfg.min_ms {
                return Some(utterance);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(ms: u32, amp: f32) -> Vec<f32> {
        (0..16 * ms).map(|i| amp * (i as f32 * 0.2).sin()).collect()
    }

    fn noise(ms: u32, amp: f32) -> Vec<f32> {
        let mut x = 12345u32;
        (0..16 * ms)
            .map(|_| {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
                amp * ((x >> 16) as f32 / 32768.0 - 1.0)
            })
            .collect()
    }

    #[test]
    fn detects_one_utterance_between_silences() {
        let mut vad = Vad::new(VadConfig::default());
        let mut got = Vec::new();
        got.extend(vad.push(&noise(1000, 0.002)));
        got.extend(vad.push(&tone(1200, 0.3)));
        got.extend(vad.push(&noise(1200, 0.002)));
        assert_eq!(got.len(), 1);
        let secs = got[0].len() as f32 / 16_000.0;
        assert!((1.3..2.5).contains(&secs), "{secs}");
    }

    #[test]
    fn ignores_clicks_and_steady_noise() {
        let mut vad = Vad::new(VadConfig::default());
        let mut got = Vec::new();
        got.extend(vad.push(&noise(2000, 0.004)));
        got.extend(vad.push(&tone(60, 0.5))); // clic de 60 ms
        got.extend(vad.push(&noise(2000, 0.004)));
        assert!(got.is_empty());
    }

    #[test]
    fn two_utterances() {
        let mut vad = Vad::new(VadConfig::default());
        let mut got = Vec::new();
        for _ in 0..2 {
            got.extend(vad.push(&noise(900, 0.002)));
            got.extend(vad.push(&tone(700, 0.2)));
        }
        got.extend(vad.push(&noise(1000, 0.002)));
        assert_eq!(got.len(), 2);
    }
}
