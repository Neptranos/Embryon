//! Annulation d'écho (WebRTC AEC3, port Rust pur « sonora »).
//!
//! Sans casque, le micro entend Embryon parler dans les haut-parleurs. On
//! donne à l'annuleur ce qui est joué (« référence ») et ce que capte le micro ;
//! il retire l'écho, ce qui laisse passer la voix de l'utilisateur seule,
//! même quand les deux parlent en même temps.
//!
//! Avec un casque, il n'y a rien à retirer, et l'annuleur abîme alors la voix de
//! l'utilisateur : il en efface des mots entiers (mesuré : « Stop Embryon » réduit à un
//! souffle). [`Fuite`] mesure donc si le micro entend vraiment les haut-parleurs ; sinon,
//! le son du micro passe tel quel.

use std::collections::VecDeque;

use sonora::config::EchoCanceller as EcConfig;
use sonora::{AudioProcessing, Config, StreamConfig};

use crate::SAMPLE_RATE;

/// Mesure de ce qui passe des haut-parleurs au micro.
///
/// Sur des fenêtres de 0,4 s où Embryon parle, le micro devrait entendre une part à peu
/// près fixe de sa voix. Une seule fenêtre où il n'entend presque rien prouve qu'il n'y a
/// pas d'écho ; du bruit ou une voix ne prouvent rien.
#[derive(Debug, Default)]
struct Fuite {
    /// Énergie (somme des carrés, nombre) du bloc de 0,1 s en cours.
    rendu: (f32, usize),
    micro: (f32, usize),
    /// Blocs terminés, en puissance moyenne : (rendu, micro).
    blocs: VecDeque<(f32, f32)>,
    /// Bruit de fond du micro quand elle se tait (puissance).
    bruit: Option<f32>,
    preuves: u32,
    /// Blocs où elle parle depuis la dernière preuve.
    depuis: u32,
}

/// Blocs de 0,1 s dans une fenêtre.
const FENETRE: usize = 4;
/// Puissance au-dessus de laquelle elle parle vraiment (−40 dB).
const RENDU_MIN: f32 = 1e-4;
/// Écho négligeable : 35 dB sous ce qui est joué.
const NEGLIGEABLE: f32 = 3.2e-4;
/// Fenêtres silencieuses avant de conclure.
const PREUVES: u32 = 2;
/// Sans nouvelle preuve pendant 3 s de parole, on se méfie (casque débranché).
const PERIME: u32 = 30;

impl Fuite {
    fn rendu(&mut self, s: &[f32]) {
        self.rendu.0 += s.iter().map(|x| x * x).sum::<f32>();
        self.rendu.1 += s.len();
    }

    fn micro(&mut self, s: &[f32]) {
        for f in s.chunks(SAMPLE_RATE as usize / 100) {
            self.micro.0 += f.iter().map(|x| x * x).sum::<f32>();
            self.micro.1 += f.len();
            if self.micro.1 >= SAMPLE_RATE as usize / 10 {
                self.bloc();
            }
        }
    }

    fn bloc(&mut self) {
        let (er, _) = std::mem::take(&mut self.rendu);
        let (em, n) = std::mem::take(&mut self.micro);
        self.blocs.push_back((er / n as f32, em / n as f32));
        if self.blocs.len() < FENETRE {
            return;
        }
        while self.blocs.len() > FENETRE {
            self.blocs.pop_front();
        }
        let moyenne = |f: fn(&(f32, f32)) -> f32| {
            self.blocs.iter().map(f).sum::<f32>() / self.blocs.len() as f32
        };
        let rendu = moyenne(|b| b.0);
        let micro = moyenne(|b| b.1);
        if rendu < 1e-8 {
            // Le plus bas niveau entendu, qui remonte lentement si la pièce devient bruyante.
            self.bruit = Some(self.bruit.map_or(micro, |b| micro.min(b * 1.02)));
        }
        if rendu < RENDU_MIN {
            return;
        }
        let bruit = self.bruit.unwrap_or(0.0) * 2.0;
        if (micro - bruit).max(0.0) < rendu * NEGLIGEABLE {
            self.preuves = (self.preuves + 1).min(PREUVES);
            self.depuis = 0;
        } else {
            self.depuis += 1;
            if self.depuis > PERIME {
                self.preuves = 0;
            }
        }
    }

    /// Le micro n'entend pas les haut-parleurs (casque).
    fn sans_echo(&self) -> bool {
        self.preuves >= PREUVES
    }
}

/// Annuleur d'écho travaillant en mono 16 kHz, par trames de 10 ms.
pub struct EchoCanceller {
    apm: AudioProcessing,
    frame: usize,
    render: Vec<f32>,
    capture: Vec<f32>,
    fuite: Fuite,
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
            fuite: Fuite::default(),
        }
    }

    /// Le micro n'entend pas les haut-parleurs : casque, ou enceintes trop basses.
    pub fn sans_echo(&self) -> bool {
        self.fuite.sans_echo()
    }

    /// Ce qui vient d'être joué sur les haut-parleurs (16 kHz).
    pub fn push_render(&mut self, samples: &[f32]) {
        self.fuite.rendu(samples);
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
            self.fuite.micro(f);
            let clipped: Vec<f32> = f.iter().map(|x| x.clamp(-1.0, 1.0)).collect();
            match self.apm.process_capture_f32(&[&clipped], &mut [&mut out]) {
                // L'annuleur tourne quand même : il doit être prêt si le casque est retiré.
                Ok(()) if !self.fuite.sans_echo() => result.extend_from_slice(&out),
                _ => result.extend_from_slice(f),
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

    /// Fait « parler » Embryon `s` secondes ; le micro reçoit `gain` fois sa voix, plus
    /// `voix`. Rend ce que l'écoute reçoit.
    fn parler(ec: &mut EchoCanceller, s: f32, gain: f32, voix: f32) -> Vec<f32> {
        let son = |f: f32, i: usize| (i as f32 * f * std::f32::consts::TAU / 16000.0).sin();
        let n = (s * SAMPLE_RATE as f32) as usize;
        let mut out = Vec::new();
        for d in (0..n).step_by(320) {
            let r: Vec<f32> = (d..d + 320).map(|i| 0.2 * son(220.0, i)).collect();
            let m: Vec<f32> = r
                .iter()
                .enumerate()
                .map(|(i, x)| x * gain + voix * son(330.0, d + i))
                .collect();
            ec.push_render(&r);
            out.extend(ec.process_capture(&m));
        }
        out
    }

    #[test]
    fn casque_reconnu_et_voix_intacte() {
        let mut ec = EchoCanceller::new();
        parler(&mut ec, 1.0, 0.0, 0.0);
        assert!(ec.sans_echo());
        let entendu = parler(&mut ec, 1.0, 0.0, 0.1);
        let p = entendu.iter().map(|x| x * x).sum::<f32>() / entendu.len() as f32;
        assert!((p - 0.005).abs() < 0.0005, "voix abîmée : {p}");
        // Casque débranché : l'écho revient, l'annuleur aussi.
        parler(&mut ec, 5.0, 0.3, 0.0);
        assert!(!ec.sans_echo());
    }

    #[test]
    fn haut_parleurs_jamais_pris_pour_un_casque() {
        let mut ec = EchoCanceller::new();
        parler(&mut ec, 4.0, 0.05, 0.0);
        assert!(!ec.sans_echo());
    }
}
