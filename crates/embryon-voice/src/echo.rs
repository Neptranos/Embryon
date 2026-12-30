//! Ce que le micro entend est-il seulement ce qu'elle vient de jouer ?
//!
//! L'annuleur d'écho ([`crate::aec`]) laisse passer des restes, surtout pour des sons sans
//! paroles et sur des enceintes lointaines : le transcripteur y lit des « Mm » auxquels elle
//! répond. On compare donc un extrait à ce qui sort des haut-parleurs, bande par bande et
//! instant par instant : ses sons occupent peu de bandes, une voix en remplit d'autres.

use std::collections::VecDeque;

use crate::SAMPLE_RATE;

/// Trame et pas (échantillons).
const TRAME: usize = 512;
const PAS: usize = 256;
const BANDES: usize = 24;
/// Ressemblance à partir de laquelle un passage n'est que son écho. Mesuré avec 24 gestes et trois
/// phrases (examples/echo.rs) : son écho 0,99 sans murs ; une voix par-dessus, 0,44 au plus sur la
/// demi-seconde la moins ressemblante. Les murs d'une pièce rapprochent les deux.
const SEUIL: f32 = 0.85;
/// En dessous, quelqu'un d'autre parle ; entre les deux, on ne sait pas.
const AUTRE: f32 = 0.7;
/// Part de la puissance du plus fort passage sous laquelle un autre ne compte pas.
const AUDIBLE: f32 = 0.03;
/// Retard maximal entre le haut-parleur et le micro (s).
const RETARD_S: f32 = 1.0;
/// Écart toléré entre les deux flux avant de les recaler (s).
const ECART_S: f32 = 0.3;
/// Ce qui a été joué, gardé aussi longtemps qu'un extrait peut durer (s).
const GARDE_S: usize = 24;

/// D'où vient un son capté par le micro.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Origine {
    /// Seulement des haut-parleurs.
    Elle,
    /// De quelqu'un, peut-être par-dessus ce qu'elle joue.
    Autre,
    /// Elle jouait, mais la ressemblance ne permet pas de trancher.
    Douteuse,
    /// Elle ne jouait rien, ou ce qu'elle joue n'est pas connu.
    Inconnue,
}

/// Un souffle que le transcripteur croit entendre dans un son sans paroles.
pub fn est_un_souffle(texte: &str) -> bool {
    const SOUFFLES: &[&str] = &[
        "mm", "mmm", "hm", "hmm", "mhm", "uh", "um", "huh", "oh", "ah", "eh", "h", "yeah", "yep",
        "okay", "well", "what", "right", "so", "i",
    ];
    texte
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|m| !m.is_empty())
        .all(|m| SOUFFLES.contains(&m))
}

/// Les derniers sons, joués et captés, à la même horloge : celle du micro.
#[derive(Default)]
pub struct Echo {
    joue: Piste,
    /// Le micro tel quel, avant l'annuleur : ce qu'il laisse d'un écho ne ressemble plus à rien.
    micro: Piste,
}

#[derive(Default)]
struct Piste {
    son: VecDeque<f32>,
    /// Position de la fin de `son`.
    fin: usize,
}

impl Piste {
    fn ajouter(&mut self, s: &[f32]) {
        self.son.extend(s);
        self.fin += s.len();
        let trop = (self.son.len()).saturating_sub(GARDE_S * SAMPLE_RATE as usize);
        self.son.drain(..trop);
    }

    fn premier(&self) -> usize {
        self.fin - self.son.len()
    }

    fn extrait(&self, de: usize, a: usize) -> Vec<f32> {
        let p = self.premier();
        let a = a.clamp(p, self.fin);
        self.son.range(de.clamp(p, a) - p..a - p).copied().collect()
    }
}

impl Echo {
    /// Ce qui sort des haut-parleurs (16 kHz), avant le morceau de micro du même moment.
    pub fn jouer(&mut self, s: &[f32]) {
        self.joue.ajouter(s);
        // Les deux flux avancent ensemble, à leurs saccades et à leurs horloges près.
        let ecart = (ECART_S * SAMPLE_RATE as f32) as usize;
        if self.joue.fin + ecart < self.micro.fin {
            let trou = self.micro.fin - self.joue.fin;
            self.joue
                .ajouter(&vec![0.0; trou.min(GARDE_S * SAMPLE_RATE as usize)]);
        }
        if self.joue.fin.abs_diff(self.micro.fin) > ecart {
            self.joue.fin = self.micro.fin;
            let trop = self.joue.son.len().saturating_sub(self.joue.fin);
            self.joue.son.drain(..trop);
        }
    }

    /// Ce que capte le micro (16 kHz), écho compris.
    pub fn capter(&mut self, s: &[f32]) {
        self.micro.ajouter(s);
    }

    /// Ressemblance (0 à 1) entre ce que le micro a capté de `debut` à `fin` et ce qui a été
    /// joué juste avant. 0 : rien n'a été joué.
    pub fn ressemblance(&self, debut: usize, fin: usize) -> f32 {
        let debut = debut.max(self.micro.premier());
        let extrait = self.micro.extrait(debut, fin);
        let de = debut
            .saturating_sub((RETARD_S * SAMPLE_RATE as f32) as usize)
            .max(self.joue.premier());
        let ecart = (ECART_S * SAMPLE_RATE as f32) as usize;
        let joue = self.joue.extrait(de, fin + ecart);
        if extrait.len() < TRAME || joue.len() < TRAME || debut < de {
            return 0.0;
        }
        let (m, r) = (spectre(&extrait), spectre(&joue));
        let puissance = |t: &[f32; BANDES]| t.iter().map(|x| x * x).sum::<f32>();
        let nm: f32 = m.iter().map(puissance).sum();
        if nm < 1e-9 {
            return 0.0;
        }
        // `r` commence avant l'extrait : chaque décalage est un retard possible.
        (0..=(debut + ecart - de) / PAS)
            .map(|d| {
                let vus = r.iter().skip(d).zip(&m);
                let (mut nr, mut s) = (0.0, 0.0);
                for (a, b) in vus {
                    nr += puissance(a);
                    s += a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
                }
                if nr > 1e-6 {
                    s / (nr * nm).sqrt()
                } else {
                    0.0
                }
            })
            .fold(0.0, f32::max)
    }
}

impl Echo {
    /// D'où vient ce passage ?
    pub fn origine(&self, debut: usize, fin: usize) -> Origine {
        if self.joue_rien(debut, fin) {
            return Origine::Inconnue;
        }
        let r = self.pire(debut, fin);
        if r >= SEUIL {
            Origine::Elle
        } else if r < AUTRE {
            Origine::Autre
        } else {
            Origine::Douteuse
        }
    }

    /// Rien à comparer : ce qu'elle joue n'est pas connu, ou elle se taisait.
    fn joue_rien(&self, debut: usize, fin: usize) -> bool {
        let de = debut.saturating_sub((RETARD_S * SAMPLE_RATE as f32) as usize);
        self.joue.extrait(de, fin).iter().all(|x| x.abs() < 1e-3)
    }

    /// La plus faible ressemblance parmi les demi-secondes de ce passage qui s'entendent : un
    /// mot bref dit après un long son ne s'y noie pas.
    fn pire(&self, debut: usize, fin: usize) -> f32 {
        let (l, pas) = (SAMPLE_RATE as usize / 2, SAMPLE_RATE as usize / 5);
        let debut = debut.max(self.micro.premier());
        let puissance = |d: usize| {
            let e = self.micro.extrait(d, (d + l).min(fin));
            e.iter().map(|x| x * x).sum::<f32>() / e.len().max(1) as f32
        };
        let debuts: Vec<(usize, f32)> = (debut..fin.saturating_sub(l).max(debut + 1))
            .step_by(pas)
            .map(|d| (d, puissance(d)))
            .collect();
        let max = debuts.iter().map(|x| x.1).fold(0.0, f32::max);
        debuts
            .iter()
            .filter(|(_, p)| *p > max * AUDIBLE)
            .map(|(d, _)| self.ressemblance(*d, (d + l).min(fin)))
            .fold(1.0, f32::min)
    }
}

/// Amplitude par bande (100 Hz à 7 kHz, échelle logarithmique) de chaque trame.
fn spectre(s: &[f32]) -> Vec<[f32; BANDES]> {
    let hz = SAMPLE_RATE as f32 / TRAME as f32;
    s.windows(TRAME)
        .step_by(PAS)
        .map(|t| {
            let n = TRAME as f32;
            let mut re: Vec<f32> = (t.iter().enumerate())
                .map(|(i, x)| x * (0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n).cos()))
                .collect();
            let mut im = vec![0.0; TRAME];
            fft(&mut re, &mut im);
            let mut b = [0.0; BANDES];
            for k in 1..TRAME / 2 {
                let f = k as f32 * hz;
                if (100.0..7000.0).contains(&f) {
                    let i = ((f / 100.0).ln() / 70f32.ln() * BANDES as f32) as usize;
                    b[i.min(BANDES - 1)] += re[k] * re[k] + im[k] * im[k];
                }
            }
            b.map(f32::sqrt)
        })
        .collect()
}

/// Transformée de Fourier rapide, sur place (longueur : puissance de deux).
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let bits = n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> (usize::BITS - bits);
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut l = 2;
    while l <= n {
        for d in (0..n).step_by(l) {
            for k in 0..l / 2 {
                let (s, c) = (-std::f32::consts::TAU * k as f32 / l as f32).sin_cos();
                let (a, b) = (d + k, d + k + l / 2);
                let (x, y) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                (re[b], im[b]) = (re[a] - x, im[a] - y);
                (re[a], im[a]) = (re[a] + x, im[a] + y);
            }
        }
        l *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sons::{rendre, Geste, Note};

    const SR: usize = SAMPLE_RATE as usize;

    /// Un glissé de deux secondes, ramené à 16 kHz.
    fn son(hz: f32) -> Vec<f32> {
        let g = Geste {
            notes: vec![Note {
                hz,
                vers_hz: Some(hz * 1.6),
                duree: 2.0,
                ..Default::default()
            }],
            echo: 0.2,
        };
        let s = rendre(&g);
        crate::resample::Resampler::new(crate::sons::SAMPLE_RATE, SAMPLE_RATE as u32).process(&s)
    }

    /// Fait passer `joue` et `micro` par morceaux de 20 ms, dont l'arrivée saccade.
    fn passer(e: &mut Echo, joue: &[f32], micro: &[f32]) {
        let mut attente = Vec::new();
        for (i, (j, m)) in joue.chunks(320).zip(micro.chunks(320)).enumerate() {
            attente.extend_from_slice(j);
            if i % 3 != 1 {
                e.jouer(&std::mem::take(&mut attente));
            }
            e.capter(m);
        }
        e.jouer(&attente);
    }

    fn retarder(s: &[f32], retard: usize, gain: f32) -> Vec<f32> {
        (0..s.len())
            .map(|i| i.checked_sub(retard).map_or(0.0, |k| s[k] * gain) + (i % 7) as f32 * 1e-5)
            .collect()
    }

    #[test]
    fn son_echo_se_reconnait_une_autre_voix_non() {
        let mut joue = vec![0.0; SR / 2];
        joue.extend(son(300.0));
        joue.resize(4 * SR, 0.0);
        for retard in [0, SR / 20, SR / 4, SR * 7 / 10] {
            let micro = retarder(&joue, retard, 0.15);
            let mut e = Echo::default();
            passer(&mut e, &joue, &micro);
            let debut = SR / 2 + retard;
            assert!(
                e.origine(debut, debut + 2 * SR) == Origine::Elle,
                "retard {retard}"
            );
            // Un autre son, plus aigu, vient de la pièce une demi-seconde.
            let mut autre = micro.clone();
            for (a, b) in autre[debut + SR..debut + SR * 3 / 2]
                .iter_mut()
                .zip(son(1400.0))
            {
                *a += b * 0.3;
            }
            let mut e = Echo::default();
            passer(&mut e, &joue, &autre);
            assert!(
                e.origine(debut, debut + 2 * SR) == Origine::Autre,
                "retard {retard}"
            );
        }
        // Rien n'a été joué : tout ce qu'on entend vient de quelqu'un.
        let mut e = Echo::default();
        passer(&mut e, &vec![0.0; 4 * SR], &joue);
        assert!(e.origine(SR / 2, 5 * SR / 2) == Origine::Inconnue);
        assert!(
            Echo::default().origine(0, SR) == Origine::Inconnue,
            "rien à comparer"
        );
    }

    #[test]
    fn un_souffle_n_est_pas_un_mot() {
        for t in ["Mm.", "Mm-hmm Yeah.", "Oh", ""] {
            assert!(est_un_souffle(t), "{t}");
        }
        for t in ["Non", "Oh non", "Stop", "Oui.", "Attends"] {
            assert!(!est_un_souffle(t), "{t}");
        }
    }

    #[test]
    fn les_deux_flux_se_recalent() {
        let mut joue = vec![0.0; SR];
        joue.extend(son(300.0));
        joue.resize(4 * SR, 0.0);
        // Le micro était déjà ouvert depuis longtemps, ou s'est tu un moment.
        for avance in [3 * SR, 40 * SR] {
            let mut e = Echo::default();
            e.capter(&vec![0.0; avance]);
            passer(&mut e, &joue, &retarder(&joue, SR / 10, 0.3));
            let debut = avance + SR * 11 / 10;
            assert!(
                e.origine(debut, debut + 2 * SR) == Origine::Elle,
                "{avance}"
            );
            let mut e = Echo::default();
            e.jouer(&vec![0.0; avance]);
            passer(&mut e, &joue, &retarder(&joue, SR / 10, 0.3));
            assert!(
                e.origine(SR * 11 / 10, SR * 31 / 10) == Origine::Elle,
                "{avance}"
            );
        }
    }
}
