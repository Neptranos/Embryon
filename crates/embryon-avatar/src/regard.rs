//! Regard sur l'écran, par périodes.
//!
//! Embryon ne regarde pas l'écran en permanence : elle alterne des périodes
//! d'**éveil** (une image toutes les quelques secondes, gardée en mémoire vive) et
//! de **veille de l'écran** (aucune image), de durées tirées au hasard. Chaque image
//! est réduite à une vignette de 32 × 18 niveaux de gris : comparée à la précédente,
//! elle dit si quelque chose a changé, sans aucun calcul du modèle. Seul un vrai
//! changement, et seulement quand le budget de curiosité le permet, donne lieu à un
//! **coup d'œil réfléchi** (l'image envoyée au modèle).

use embryon_core::AvatarConfig;

use crate::hasard::Hasard;

/// Largeur des vignettes.
pub const VIGNETTE_L: usize = 32;
/// Hauteur des vignettes.
pub const VIGNETTE_H: usize = 18;

/// Image réduite en niveaux de gris, pour comparer deux instants.
#[derive(Debug, Clone, PartialEq)]
pub struct Vignette {
    pub pixels: Vec<u8>,
}

impl Vignette {
    /// Réduit une image RGBA (`l` × `h`) par moyenne de blocs.
    pub fn depuis_rgba(l: usize, h: usize, rgba: &[u8]) -> Option<Self> {
        if l == 0 || h == 0 || rgba.len() < l * h * 4 {
            return None;
        }
        let mut pixels = Vec::with_capacity(VIGNETTE_L * VIGNETTE_H);
        for vy in 0..VIGNETTE_H {
            let y0 = vy * h / VIGNETTE_H;
            let y1 = ((vy + 1) * h / VIGNETTE_H).max(y0 + 1).min(h);
            for vx in 0..VIGNETTE_L {
                let x0 = vx * l / VIGNETTE_L;
                let x1 = ((vx + 1) * l / VIGNETTE_L).max(x0 + 1).min(l);
                // Un pixel sur quatre dans chaque sens suffit et va vite sur un écran 4K.
                let (mut somme, mut n) = (0u64, 0u64);
                for y in (y0..y1).step_by(4) {
                    for x in (x0..x1).step_by(4) {
                        let i = (y * l + x) * 4;
                        let (r, g, b) = (rgba[i] as u64, rgba[i + 1] as u64, rgba[i + 2] as u64);
                        somme += (299 * r + 587 * g + 114 * b) / 1000;
                        n += 1;
                    }
                }
                pixels.push((somme / n.max(1)) as u8);
            }
        }
        Some(Self { pixels })
    }

    /// Différence moyenne avec une autre vignette, de 0 (identiques) à 1.
    pub fn difference(&self, autre: &Vignette) -> f32 {
        if self.pixels.len() != autre.pixels.len() || self.pixels.is_empty() {
            return 1.0;
        }
        let s: u64 = self
            .pixels
            .iter()
            .zip(&autre.pixels)
            .map(|(a, b)| (*a as i32 - *b as i32).unsigned_abs() as u64)
            .sum();
        s as f32 / (255.0 * self.pixels.len() as f32)
    }

    /// Endroit qui a le plus changé, en fraction de l'écran (0 à 1), si le changement
    /// est assez marqué : elle y tourne son regard.
    pub fn zone_changee(&self, autre: &Vignette) -> Option<(f32, f32)> {
        if self.pixels.len() != autre.pixels.len() {
            return None;
        }
        let (mut sx, mut sy, mut s) = (0f32, 0f32, 0f32);
        for (i, (a, b)) in self.pixels.iter().zip(&autre.pixels).enumerate() {
            let d = (*a as f32 - *b as f32).abs();
            if d > 24.0 {
                sx += d * ((i % VIGNETTE_L) as f32 + 0.5);
                sy += d * ((i / VIGNETTE_L) as f32 + 0.5);
                s += d;
            }
        }
        (s > 0.0).then_some((
            sx / s.max(f32::MIN_POSITIVE) / VIGNETTE_L as f32,
            sy / s.max(f32::MIN_POSITIVE) / VIGNETTE_H as f32,
        ))
    }
}

/// Phase du regard sur l'écran.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Phase {
    /// Elle regarde (jusqu'à l'instant donné, en secondes).
    Eveil { fin: f64 },
    /// Veille de l'écran.
    Veille { fin: f64 },
}

/// Alternance éveil / veille de l'écran.
#[derive(Debug, Clone)]
pub struct CycleEcran {
    eveil: [f64; 2],
    veille: [f64; 2],
    capture: f64,
    phase: Phase,
    prochaine: f64,
    hasard: Hasard,
}

impl CycleEcran {
    pub fn new(cfg: &AvatarConfig, hasard: Hasard) -> Self {
        let b = |v: [u64; 2]| {
            let a = v[0].max(1) as f64;
            [a, (v[1] as f64).max(a)]
        };
        let mut c = Self {
            eveil: b(cfg.regard_eveil_s),
            veille: b(cfg.regard_veille_s),
            capture: cfg.capture_s.max(1) as f64,
            phase: Phase::Veille { fin: 0.0 },
            prochaine: 0.0,
            hasard,
        };
        // Elle commence éveillée : on la voit regarder dès qu'on lui permet.
        c.phase = Phase::Eveil {
            fin: c.duree(c.eveil),
        };
        c
    }

    fn duree(&mut self, b: [f64; 2]) -> f64 {
        b[0] + (b[1] - b[0]) * self.hasard.reel() as f64
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn eveillee(&self) -> bool {
        matches!(self.phase, Phase::Eveil { .. })
    }

    /// Réveil immédiat du regard (Jérémie lui parle, ou lui demande de regarder).
    pub fn reveiller(&mut self, t: f64) {
        if !self.eveillee() {
            self.phase = Phase::Eveil {
                fin: t + self.duree(self.eveil),
            };
            self.prochaine = t;
        }
    }

    /// Avance le temps (`t` en secondes). Renvoie vrai s'il faut prendre une image
    /// maintenant. `permis` : l'écran est autorisé et la fenêtre active n'est pas privée.
    pub fn avancer(&mut self, t: f64, permis: bool) -> bool {
        match self.phase {
            Phase::Eveil { fin } if t >= fin => {
                self.phase = Phase::Veille {
                    fin: t + self.duree(self.veille),
                };
            }
            Phase::Veille { fin } if t >= fin => {
                self.phase = Phase::Eveil {
                    fin: t + self.duree(self.eveil),
                };
                self.prochaine = t;
            }
            _ => {}
        }
        if permis && self.eveillee() && t >= self.prochaine {
            self.prochaine = t + self.capture;
            return true;
        }
        false
    }
}

/// Budget de curiosité : quand un changement mérite un coup d'œil réfléchi.
#[derive(Debug, Clone)]
pub struct Curiosite {
    seuil: f32,
    ecart_min: f64,
    par_heure: usize,
    passes: Vec<f64>,
    precedente: Option<Vignette>,
    /// Somme des changements depuis le dernier coup d'œil (plusieurs petits changements
    /// finissent par l'intriguer).
    cumul: f32,
}

impl Curiosite {
    pub fn new(cfg: &AvatarConfig) -> Self {
        // Plus elle est curieuse, plus le seuil baisse.
        let c = cfg.curiosite.clamp(0.0, 1.0);
        Self {
            seuil: cfg.seuil_changement.max(0.005) * (1.5 - c),
            ecart_min: cfg.coup_d_oeil_min_s as f64,
            par_heure: cfg.coups_d_oeil_par_heure as usize,
            passes: Vec::new(),
            precedente: None,
            cumul: 0.0,
        }
    }

    /// Nouvelle vignette. Renvoie (changement, zone changée, faut-il un coup d'œil).
    /// `disponible` : l'agent est libre et Jérémie ne lui parle pas en ce moment.
    pub fn observer(
        &mut self,
        t: f64,
        v: Vignette,
        disponible: bool,
    ) -> (f32, Option<(f32, f32)>, bool) {
        let (diff, zone) = match &self.precedente {
            Some(p) => (v.difference(p), v.zone_changee(p)),
            None => (0.0, None),
        };
        self.precedente = Some(v);
        self.cumul += diff;
        self.passes.retain(|x| t - x < 3600.0);
        let budget = self.passes.len() < self.par_heure
            && self.passes.last().is_none_or(|x| t - x >= self.ecart_min);
        let interessant = diff >= self.seuil || self.cumul >= self.seuil * 4.0;
        let coup = disponible && budget && interessant;
        if coup {
            self.passes.push(t);
            self.cumul = 0.0;
        }
        (diff, zone, coup)
    }

    /// Oublie l'image précédente (veille de l'écran : rien n'est gardé).
    pub fn oublier(&mut self) {
        self.precedente = None;
    }
}

/// La fenêtre active est-elle privée (jamais regardée) ?
pub fn fenetre_privee(cfg: &AvatarConfig, programme: &str, titre: &str) -> bool {
    let t = format!("{programme} {titre}").to_lowercase();
    cfg.fenetres_privees
        .iter()
        .any(|m| !m.trim().is_empty() && t.contains(&m.to_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uni(l: usize, h: usize, v: u8) -> Vec<u8> {
        let mut x = vec![v; l * h * 4];
        for p in x.chunks_mut(4) {
            p[3] = 255;
        }
        x
    }

    #[test]
    fn vignette_et_difference() {
        let a = Vignette::depuis_rgba(640, 360, &uni(640, 360, 0)).unwrap();
        let b = Vignette::depuis_rgba(640, 360, &uni(640, 360, 255)).unwrap();
        assert_eq!(a.pixels.len(), VIGNETTE_L * VIGNETTE_H);
        assert!(a.difference(&a) < 1e-6);
        assert!((a.difference(&b) - 1.0).abs() < 0.01);
        // Un carré blanc en bas à droite : la zone changée est là.
        let mut c = uni(640, 360, 0);
        for y in 270..360 {
            for x in 480..640 {
                let i = (y * 640 + x) * 4;
                c[i..i + 3].copy_from_slice(&[255, 255, 255]);
            }
        }
        let c = Vignette::depuis_rgba(640, 360, &c).unwrap();
        let (zx, zy) = c.zone_changee(&a).unwrap();
        assert!(zx > 0.7 && zy > 0.7, "{zx} {zy}");
        assert!(Vignette::depuis_rgba(10, 10, &[0; 4]).is_none());
    }

    #[test]
    fn cycle_alterne_eveil_et_veille() {
        let cfg = AvatarConfig {
            regard_eveil_s: [10, 10],
            regard_veille_s: [20, 20],
            capture_s: 2,
            ..AvatarConfig::default()
        };
        let mut c = CycleEcran::new(&cfg, Hasard::new(7));
        let mut images = 0;
        let mut t = 0.0;
        while t < 60.0 {
            if c.avancer(t, true) {
                images += 1;
            }
            t += 0.5;
        }
        // Éveil 0-10 (5 images), veille 10-30, éveil 30-40 (5), veille 40-60.
        assert_eq!(images, 10);
        // Écran non permis : aucune image.
        let mut c = CycleEcran::new(&cfg, Hasard::new(7));
        assert!(!(0..100).any(|i| c.avancer(i as f64 * 0.5, false)));
    }

    #[test]
    fn reveil_immediat() {
        let cfg = AvatarConfig {
            regard_eveil_s: [5, 5],
            regard_veille_s: [500, 500],
            ..AvatarConfig::default()
        };
        let mut c = CycleEcran::new(&cfg, Hasard::new(1));
        c.avancer(6.0, true);
        assert!(!c.eveillee());
        assert!(!c.avancer(7.0, true));
        c.reveiller(8.0);
        assert!(c.avancer(8.0, true));
    }

    #[test]
    fn curiosite_respecte_son_budget() {
        let cfg = AvatarConfig {
            coup_d_oeil_min_s: 100,
            coups_d_oeil_par_heure: 2,
            ..AvatarConfig::default()
        };
        let mut k = Curiosite::new(&cfg);
        let noir = Vignette::depuis_rgba(64, 36, &uni(64, 36, 0)).unwrap();
        let blanc = Vignette::depuis_rgba(64, 36, &uni(64, 36, 255)).unwrap();
        assert!(!k.observer(0.0, noir.clone(), true).2); // première image : rien à comparer
        assert!(k.observer(1.0, blanc.clone(), true).2); // grand changement
        assert!(!k.observer(2.0, noir.clone(), true).2); // trop tôt
        assert!(!k.observer(150.0, blanc.clone(), false).2); // agent occupé
        assert!(k.observer(160.0, noir.clone(), true).2);
        assert!(!k.observer(400.0, blanc.clone(), true).2); // 2 par heure au plus
        assert!(k.observer(3700.0, noir.clone(), true).2);
        // Image identique : pas de curiosité.
        assert!(!k.observer(9000.0, noir, true).2);
    }

    #[test]
    fn fenetres_privees() {
        let cfg = AvatarConfig::default();
        assert!(fenetre_privee(&cfg, "msedge.exe", "Ma Banque — InPrivate"));
        assert!(fenetre_privee(&cfg, "KeePassXC.exe", "base.kdbx"));
        assert!(!fenetre_privee(&cfg, "Code.exe", "main.rs"));
    }
}
