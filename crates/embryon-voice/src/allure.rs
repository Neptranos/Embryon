//! Allure de sa voix : débit et volume, réglables pendant qu'elle parle, avec n'importe quel
//! moteur de synthèse. Le débit change sans changer la hauteur (WSOLA : des morceaux de 20 ms
//! sont recollés là où l'onde se ressemble le plus). Le timbre, lui, ne change pas.

use std::sync::atomic::{AtomicU32, Ordering};

use serde::{Deserialize, Serialize};

/// Réglage en cours, lu au début de chaque phrase.
static DEBIT: AtomicU32 = AtomicU32::new(0x3f80_0000);
static VOLUME: AtomicU32 = AtomicU32::new(0x3f80_0000);

/// Débit et volume (1 = la voix d'origine).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Allure {
    pub debit: f32,
    pub volume: f32,
}

impl Default for Allure {
    fn default() -> Self {
        Self {
            debit: 1.0,
            volume: 1.0,
        }
    }
}

impl Allure {
    /// Ramène le réglage dans ce qui reste compréhensible.
    pub fn bornee(self) -> Self {
        let b = |x: f32, min, max| {
            if x.is_finite() {
                x.clamp(min, max)
            } else {
                1.0
            }
        };
        Self {
            debit: b(self.debit, 0.7, 1.5),
            volume: b(self.volume, 0.25, 1.5),
        }
    }

    /// Réglage en cours.
    pub fn actuelle() -> Self {
        Self {
            debit: f32::from_bits(DEBIT.load(Ordering::Relaxed)),
            volume: f32::from_bits(VOLUME.load(Ordering::Relaxed)),
        }
    }

    /// S'applique dès la prochaine phrase dite.
    pub fn appliquer(self) {
        let a = self.bornee();
        DEBIT.store(a.debit.to_bits(), Ordering::Relaxed);
        VOLUME.store(a.volume.to_bits(), Ordering::Relaxed);
    }
}

/// Applique une allure à un son reçu par blocs.
pub struct Allureur {
    allure: Allure,
    /// Entrée pas encore oubliée.
    tampon: Vec<f32>,
    /// Demi-fenêtre : longueur d'un morceau recollé.
    pas: usize,
    /// Décalage cherché de part et d'autre pour bien recoller.
    marge: usize,
    /// Début du dernier morceau, dans `tampon` (`None` : rien n'est sorti).
    dernier: Option<usize>,
    /// Place idéale du prochain morceau, dans `tampon`.
    cible: f64,
}

impl Allureur {
    pub fn new(allure: Allure, frequence: u32) -> Self {
        Self {
            allure: allure.bornee(),
            tampon: Vec::new(),
            pas: frequence as usize / 50,
            marge: frequence as usize / 100,
            dernier: None,
            cible: 0.0,
        }
    }

    /// Traite un bloc ; `fin` rend tout ce qui reste.
    pub fn traiter(&mut self, bloc: &[f32], fin: bool) -> Vec<f32> {
        let mut out = if (self.allure.debit - 1.0).abs() < 0.01 {
            bloc.to_vec()
        } else {
            self.etirer(bloc, fin)
        };
        if self.allure.volume != 1.0 {
            for x in &mut out {
                *x = (*x * self.allure.volume).clamp(-1.0, 1.0);
            }
        }
        out
    }

    fn etirer(&mut self, bloc: &[f32], fin: bool) -> Vec<f32> {
        self.tampon.extend_from_slice(bloc);
        let (pas, avance) = (self.pas, self.pas as f64 * self.allure.debit as f64);
        let mut out = Vec::new();
        loop {
            let Some(dernier) = self.dernier else {
                if self.tampon.len() < pas {
                    break;
                }
                out.extend_from_slice(&self.tampon[..pas]);
                self.dernier = Some(0);
                self.cible = avance;
                continue;
            };
            let suite = dernier + pas;
            let cible = self.cible as usize;
            if self.tampon.len() < (cible + self.marge).max(suite) + pas {
                break;
            }
            let debut = self.mieux(suite, cible);
            for i in 0..pas {
                let k = 0.5 - 0.5 * (std::f32::consts::PI * (i as f32 + 0.5) / pas as f32).cos();
                out.push(self.tampon[suite + i] * (1.0 - k) + self.tampon[debut + i] * k);
            }
            self.dernier = Some(debut);
            self.cible += avance;
        }
        if fin {
            let reste = self.dernier.map_or(0, |d| d + pas).min(self.tampon.len());
            out.extend_from_slice(&self.tampon[reste..]);
            self.tampon.clear();
            self.dernier = None;
            self.cible = 0.0;
        } else if let Some(d) = self.dernier {
            // Oublier ce qui ne servira plus.
            let jeter = d.min((self.cible as usize).saturating_sub(self.marge));
            self.tampon.drain(..jeter);
            self.dernier = Some(d - jeter);
            self.cible -= jeter as f64;
        }
        out
    }

    /// Début de morceau, près de `cible`, qui prolonge le mieux ce qui vient d'être joué.
    fn mieux(&self, suite: usize, cible: usize) -> usize {
        let modele = &self.tampon[suite..suite + self.pas];
        let note = |d: usize| {
            let (mut croise, mut energie) = (0.0f32, 1e-9f32);
            // Un échantillon sur deux suffit pour comparer.
            for (a, b) in modele.iter().zip(&self.tampon[d..d + self.pas]).step_by(2) {
                croise += a * b;
                energie += b * b;
            }
            croise / energie.sqrt()
        };
        (cible.saturating_sub(self.marge)..=cible + self.marge)
            .map(|d| (d, note(d)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map_or(cible, |(d, _)| d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(hz: f32, s: f32) -> Vec<f32> {
        (0..(24_000.0 * s) as usize)
            .map(|i| 0.5 * (i as f32 * hz * std::f32::consts::TAU / 24_000.0).sin())
            .collect()
    }

    fn passer(debit: f32, volume: f32, son: &[f32]) -> Vec<f32> {
        let mut a = Allureur::new(Allure { debit, volume }, 24_000);
        let mut out = Vec::new();
        for b in son.chunks(1_920) {
            out.extend(a.traiter(b, false));
        }
        out.extend(a.traiter(&[], true));
        out
    }

    #[test]
    fn plus_lent_sans_changer_la_hauteur() {
        let son = note(200.0, 3.0);
        for debit in [0.7, 0.85, 1.3] {
            let out = passer(debit, 1.0, &son);
            let duree = out.len() as f32 / son.len() as f32;
            assert!((duree - 1.0 / debit).abs() < 0.03, "{debit} : {duree}");
            let passages = out.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
            let hz = passages as f32 * 24_000.0 / out.len() as f32;
            assert!((hz - 200.0).abs() < 4.0, "{debit} : {hz} Hz");
            // Pas de clic : un sinus de 200 Hz ne saute jamais de plus de 0,03 d'un pas à l'autre.
            let saut = out
                .windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0.0, f32::max);
            assert!(saut < 0.06, "{debit} : {saut}");
        }
    }

    #[test]
    fn volume_et_voix_d_origine() {
        let son = note(200.0, 0.5);
        assert_eq!(passer(1.0, 1.0, &son), son);
        let max = passer(1.0, 0.5, &son).into_iter().fold(0.0, f32::max);
        assert!((max - 0.25).abs() < 0.01, "{max}");
        assert_eq!(passer(0.8, 1.0, &son[..100]).len(), 100, "son très court");
    }
}
