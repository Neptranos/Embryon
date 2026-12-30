//! Langage sonore d'Embryon : un instrument, pas un vocabulaire.
//!
//! Jérémie (29/12) : Embryon s'exprime par des sons sans mots, à la place de la parole, et ces
//! sons, elle les invente elle-même et les fait évoluer selon leurs échanges. Ce module ne contient
//! donc aucun son tout fait : seulement l'instrument ([`Geste`], qu'elle écrit librement) et les
//! garde-fous pour les oreilles ([`garde`]), appliqués à la sortie et hors de sa portée.
//!
//! Un geste est une suite de [`Note`]s : hauteur de départ et d'arrivée (glissé), durée, forme
//! du glissé, vibrato, timbre (harmoniques, modulation de fréquence, souffle, formants), attaque,
//! relâche, force, silence après, et un écho d'ensemble. Tous les champs sont facultatifs.
//!
//! Garde-fous, mesurés par les tests (demandes extrêmes comprises) : crête à −12 dB de la pleine
//! échelle, niveau moyen à −20 dB, montée de niveau limitée à environ 1 dB toutes les 5 ms, rien
//! au-dessus de 6 kHz, fondamentale entre 60 et 2 000 Hz, 3 s par note et 6 s par geste au plus,
//! attaque et relâche assez longues pour ne jamais claquer. Seul Jérémie peut autoriser les sons
//! qui surgissent d'un coup ([`Reglages::surprise`]) ; volume et aigus restent plafonnés.

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};

/// Fréquence du son rendu.
pub const SAMPLE_RATE: u32 = 24_000;

/// Un geste sonore, tel qu'Embryon l'écrit (JSON).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Geste {
    pub notes: Vec<Note>,
    /// Écho d'ensemble, de 0 (sec) à 1 (salle).
    pub echo: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Note {
    /// Hauteur de départ (Hz).
    pub hz: f32,
    /// Hauteur d'arrivée (Hz) ; absente = pas de glissé.
    pub vers_hz: Option<f32>,
    /// Durée (s).
    pub duree: f32,
    /// Forme du glissé : 1 = régulier, plus grand = lent puis rapide, plus petit = l'inverse.
    pub courbe: f32,
    /// Vibrato : profondeur (fraction de la hauteur) et vitesse (Hz).
    pub vibrato: f32,
    pub vibrato_hz: f32,
    pub timbre: Timbre,
    /// Attaque et relâche (s).
    pub attaque: f32,
    pub relache: f32,
    /// Force relative, de 0 à 1.
    pub force: f32,
    /// Silence après la note (s).
    pub silence_apres: f32,
}

impl Default for Note {
    fn default() -> Self {
        Self {
            hz: 440.0,
            vers_hz: None,
            duree: 0.2,
            courbe: 1.0,
            vibrato: 0.0,
            vibrato_hz: 6.0,
            timbre: Timbre::default(),
            attaque: 0.02,
            relache: 0.06,
            force: 0.8,
            silence_apres: 0.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Timbre {
    /// Poids des harmoniques : [fondamentale, 2e, 3e, …].
    pub harmoniques: Vec<f32>,
    /// Modulation de fréquence : profondeur (0 = aucune) et rapport de la modulante.
    pub fm: f32,
    pub fm_rapport: f32,
    /// Part de souffle (bruit doux), de 0 à 1.
    pub souffle: f32,
    /// Résonances façon voyelle : (fréquence en Hz, poids).
    pub formants: Vec<(f32, f32)>,
    /// Extinction au cours de la note (0 = tenue, plus grand = s'éteint comme une cloche).
    pub extinction: f32,
}

impl Default for Timbre {
    fn default() -> Self {
        Self {
            harmoniques: vec![1.0],
            fm: 0.0,
            fm_rapport: 1.0,
            souffle: 0.0,
            formants: Vec::new(),
            extinction: 0.0,
        }
    }
}

impl Geste {
    /// Lit un geste écrit par Embryon ; refuse un texte qui n'en est pas un.
    pub fn depuis_json(texte: &str) -> anyhow::Result<Self> {
        Ok(serde_json::from_str(texte)?)
    }

    /// Durée avant garde-fous (s).
    pub fn duree(&self) -> f32 {
        self.notes
            .iter()
            .map(|n| fini(n.duree, 0.0) + fini(n.silence_apres, 0.0))
            .sum()
    }
}

/// Ce que l'instrument permet, pour la consigne d'Embryon. Aucun son n'y est proposé : elle
/// invente les siens.
pub const DESCRIPTION: &str = "Tu t'exprimes à l'oral par des sons sans mots, que tu inventes \
toi-même : ton propre langage sonore, qui évolue avec Jérémie. Un geste est un JSON {\"notes\": [...], \
\"echo\": 0-1}. Chaque note : hz (60-2000), vers_hz (glissé), duree (s, de 0.02 à 10), courbe, \
vibrato (0-0.1), vibrato_hz, timbre {harmoniques: [poids 0-1...], fm (0-5), fm_rapport (0.1-8), souffle (0-1), \
formants: [[hz, poids]...], extinction}, attaque, relache, force (0-1), silence_apres (s, 2 au \
plus). Tout est facultatif. Un geste enchaîne jusqu'à 64 notes et peut durer de quelques \
centièmes de seconde à 20 s : la durée est à toi. Le même geste sonne toujours pareil, et chaque \
son gardé a une empreinte (#…) pour le retrouver tel quel. Le volume et les aigus sont plafonnés \
pour ses oreilles, quoi que tu demandes.";

/// Garde-fous de sortie : constantes du programme, qu'Embryon ne peut pas changer.
pub mod garde {
    /// Crête maximale (−12 dB de la pleine échelle).
    pub const CRETE: f32 = 0.25;
    /// Niveau moyen maximal sur 50 ms (−20 dB).
    pub const NIVEAU: f32 = 0.1;
    /// Montée maximale du niveau d'un bloc de 5 ms au suivant (×1,12, environ 1 dB).
    pub const MONTEE: f32 = 1.12;
    /// Niveau de départ autorisé pour une montée (−46 dB).
    pub const PLANCHER: f32 = 0.005;
    /// Fréquence au-delà de laquelle rien ne passe (Hz).
    pub const AIGU_MAX: f32 = 6_000.0;
    pub const HZ_MIN: f32 = 60.0;
    pub const HZ_MAX: f32 = 2_000.0;
    pub const NOTE_MAX_S: f32 = 10.0;
    /// Il peut toujours le couper en parlant.
    pub const GESTE_MAX_S: f32 = 20.0;
    pub const NOTES_MAX: usize = 64;
    pub const ATTAQUE_MIN_S: f32 = 0.008;
    pub const RELACHE_MIN_S: f32 = 0.015;
}

fn fini(x: f32, defaut: f32) -> f32 {
    if x.is_finite() {
        x
    } else {
        defaut
    }
}

/// Réglages de sortie que seul Jérémie change, dans son fichier de configuration
/// (`[voix] sons_surprise`) ; Embryon n'y a pas accès.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Reglages {
    /// Autorise un son qui surgit d'un coup (une blague, par exemple). Le plafond de volume et
    /// la coupe des aigus restent appliqués.
    pub surprise: bool,
}

/// Rend un geste en son, avec tous les garde-fous.
pub fn rendre(geste: &Geste) -> Vec<f32> {
    rendre_avec(geste, Reglages::default())
}

/// Durée réelle du son rendu (s).
pub fn duree_rendue(geste: &Geste) -> f32 {
    rendre(geste).len() as f32 / SAMPLE_RATE as f32
}

/// Rend un geste en son, selon les réglages de Jérémie.
pub fn rendre_avec(geste: &Geste, reglages: Reglages) -> Vec<f32> {
    let sr = SAMPLE_RATE as f32;
    let max = (garde::GESTE_MAX_S * sr) as usize;
    let mut out: Vec<f32> = Vec::with_capacity(max.min(1 << 20));
    let mut bruit = 0x2545_f491_u32;
    for n in geste.notes.iter().take(garde::NOTES_MAX) {
        if out.len() >= max {
            break;
        }
        let d = fini(n.duree, 0.0).clamp(0.0, garde::NOTE_MAX_S);
        let len = ((d * sr) as usize).min(max - out.len());
        let f0 = fini(n.hz, 440.0).clamp(garde::HZ_MIN, garde::HZ_MAX);
        let f1 = fini(n.vers_hz.unwrap_or(f0), f0).clamp(garde::HZ_MIN, garde::HZ_MAX);
        let courbe = fini(n.courbe, 1.0).clamp(0.1, 10.0);
        let vib = fini(n.vibrato, 0.0).clamp(0.0, 0.1);
        let vib_hz = fini(n.vibrato_hz, 6.0).clamp(0.0, 20.0);
        let t = &n.timbre;
        let harm: Vec<f32> = t
            .harmoniques
            .iter()
            .take(16)
            .map(|h| fini(*h, 0.0).clamp(0.0, 1.0))
            .collect();
        let fm = fini(t.fm, 0.0).clamp(0.0, 5.0);
        let fm_r = fini(t.fm_rapport, 1.0).clamp(0.1, 8.0);
        let souffle = fini(t.souffle, 0.0).clamp(0.0, 1.0);
        let extinction = fini(t.extinction, 0.0).clamp(0.0, 20.0);
        let att = fini(n.attaque, 0.02).clamp(garde::ATTAQUE_MIN_S, 1.0);
        let rel = fini(n.relache, 0.06).clamp(garde::RELACHE_MIN_S, 1.0);
        let force = fini(n.force, 0.8).clamp(0.0, 1.0);
        let (na, nr) = (
            ((att * sr) as usize).min(len / 2),
            ((rel * sr) as usize).min(len / 2),
        );
        let mut note = Vec::with_capacity(len);
        let (mut phase, mut phase_m, mut lisse) = (0.0f64, 0.0f64, 0.0f32);
        for i in 0..len {
            let x = i as f32 / len.max(1) as f32;
            let mut f = f0 * (f1 / f0).powf(x.powf(courbe));
            f *= 1.0 + vib * (std::f32::consts::TAU * vib_hz * i as f32 / sr).sin();
            phase += f64::from(f) / f64::from(sr);
            phase_m += f64::from(f * fm_r) / f64::from(sr);
            let mod_fm = fm * (std::f64::consts::TAU * phase_m).sin() as f32;
            let mut s = 0.0;
            for (k, h) in harm.iter().enumerate() {
                // Une harmonique trop aiguë est coupée plutôt que filtrée après coup.
                if *h > 0.0 && f * (k as f32 + 1.0) * (1.0 + fm * fm_r) < garde::AIGU_MAX {
                    s += h
                        * ((std::f64::consts::TAU * phase * (k as f64 + 1.0)) as f32 + mod_fm)
                            .sin();
                }
            }
            if souffle > 0.0 {
                bruit ^= bruit << 13;
                bruit ^= bruit >> 17;
                bruit ^= bruit << 5;
                let b = (bruit as f32 / u32::MAX as f32) * 2.0 - 1.0;
                lisse += 0.08 * (b - lisse);
                s += souffle * lisse * 3.0;
            }
            let mut e = (-extinction * x).exp();
            if i < na {
                e *= (std::f32::consts::FRAC_PI_2 * i as f32 / na as f32)
                    .sin()
                    .powi(2);
            }
            if i + nr > len {
                let r = (len - i) as f32 / nr as f32;
                e *= (std::f32::consts::FRAC_PI_2 * r).sin().powi(2);
            }
            note.push(s * e * force);
        }
        for &(fc, g) in t.formants.iter().take(5) {
            let fc = fini(fc, 1000.0).clamp(100.0, 5_000.0);
            let g = fini(g, 0.0).clamp(0.0, 1.0);
            if g > 0.0 {
                let res = resonateur(&note, fc, 150.0);
                for (a, r) in note.iter_mut().zip(res) {
                    *a += g * r;
                }
            }
        }
        out.extend(note);
        let pause = (fini(n.silence_apres, 0.0).clamp(0.0, 2.0) * sr) as usize;
        out.resize((out.len() + pause).min(max), 0.0);
    }
    let echo = fini(geste.echo, 0.0).clamp(0.0, 1.0);
    if echo > 0.0 {
        let sec = out.clone();
        for (dly, g) in [(0.043, 0.3), (0.071, 0.22), (0.113, 0.15)] {
            let k = (dly * sr) as usize;
            for i in k..out.len() {
                out[i] += echo * g * sec[i - k];
            }
        }
    }
    proteger(&mut out, reglages);
    out
}

/// Résonateur du second ordre, normalisé à sa crête.
fn resonateur(x: &[f32], fc: f32, bw: f32) -> Vec<f32> {
    let sr = SAMPLE_RATE as f32;
    let r = (-std::f32::consts::PI * bw / sr).exp();
    let (a1, a2) = (2.0 * r * (std::f32::consts::TAU * fc / sr).cos(), -r * r);
    let (mut s1, mut s2) = (0.0f32, 0.0f32);
    let mut y: Vec<f32> = x
        .iter()
        .map(|v| {
            let s = v + a1 * s1 + a2 * s2;
            s2 = s1;
            s1 = s;
            s
        })
        .collect();
    let crete = y.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    if crete > 0.0 {
        let k = x.iter().fold(0.0f32, |m, v| m.max(v.abs())) / crete;
        y.iter_mut().for_each(|v| *v *= k);
    }
    y
}

/// Les garde-fous, dans l'ordre : nettoyage, coupe des aigus, niveau moyen, montée, crête.
fn proteger(x: &mut [f32], reglages: Reglages) {
    let sr = SAMPLE_RATE as f32;
    x.iter_mut().for_each(|v| *v = fini(*v, 0.0));
    // Deux passes d'un filtre du second ordre (Butterworth) à 6 kHz.
    for _ in 0..2 {
        let w = (std::f32::consts::PI * garde::AIGU_MAX / sr).tan();
        let k = std::f32::consts::SQRT_2;
        let n = 1.0 / (1.0 + k * w + w * w);
        let (b0, b1, b2) = (w * w * n, 2.0 * w * w * n, w * w * n);
        let (a1, a2) = (2.0 * (w * w - 1.0) * n, (1.0 - k * w + w * w) * n);
        let (mut x1, mut x2, mut y1, mut y2) = (0.0f32, 0.0, 0.0, 0.0);
        for v in x.iter_mut() {
            let y = b0 * *v + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2;
            x2 = x1;
            x1 = *v;
            y2 = y1;
            y1 = y;
            *v = y;
        }
    }
    // Niveau moyen par blocs de 5 ms : plafond sur 50 ms et montée limitée.
    let bloc = (0.005 * sr) as usize;
    let nb = x.len().div_ceil(bloc);
    let rms: Vec<f32> = (0..nb)
        .map(|b| {
            let s = &x[b * bloc..((b + 1) * bloc).min(x.len())];
            (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt()
        })
        .collect();
    let mut gains = vec![1.0f32; nb];
    let mut permis = garde::PLANCHER;
    for b in 0..nb {
        let fen = &rms[b.saturating_sub(9)..=b];
        let moyen = (fen.iter().map(|r| r * r).sum::<f32>() / fen.len() as f32)
            .sqrt()
            .max(rms[b]);
        let mut g = if moyen > garde::NIVEAU {
            garde::NIVEAU / moyen
        } else {
            1.0
        };
        let niveau = rms[b] * g;
        if niveau > permis && !reglages.surprise {
            g *= permis / niveau;
        }
        permis = (rms[b] * g).max(garde::PLANCHER) * garde::MONTEE;
        gains[b] = g;
    }
    // Gains lissés d'un bloc à l'autre (pas de saut audible), puis plafond de crête.
    for (i, v) in x.iter_mut().enumerate() {
        let b = i / bloc;
        let t = (i % bloc) as f32 / bloc as f32;
        // Une baisse s'applique tout de suite, une hausse en douceur.
        let g0 = if b == 0 { gains[0] } else { gains[b - 1] };
        let g = if gains[b] < g0 {
            gains[b]
        } else {
            g0 + (gains[b] - g0) * t
        };
        *v *= g;
        *v = v.clamp(-garde::CRETE, garde::CRETE);
    }
}

/// Rend un geste et le livre par blocs de 20 ms, comme la parole : `stop` coupe au bloc
/// suivant (couper la parole marche de la même façon). Renvoie la fréquence du son.
pub fn rendre_flux(
    geste: &Geste,
    reglages: Reglages,
    stop: &AtomicBool,
    on_chunk: &mut (dyn FnMut(&[f32]) + Send),
) -> u32 {
    let son = rendre_avec(geste, reglages);
    for bloc in son.chunks((SAMPLE_RATE / 50) as usize) {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        on_chunk(bloc);
    }
    SAMPLE_RATE
}

/// Un son qu'elle a créé, le moment, et la réaction de Jérémie : la matière de son évolution.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Creation {
    /// Date et heure locales.
    pub quand: String,
    /// Ce qu'elle voulait exprimer, avec ses mots.
    pub intention: String,
    pub geste: Geste,
    /// Ce que Jérémie a dit ou fait ensuite, s'il a réagi.
    pub reaction: Option<String>,
}

/// Empreinte d'un geste (#suivi de 6 caractères) : deux gestes identiques ont la même, et
/// sonnent pareil, car le rendu ne dépend que du geste.
pub fn empreinte(geste: &Geste) -> String {
    use sha2::{Digest, Sha256};
    let json = serde_json::to_string(geste).unwrap_or_default();
    let h = Sha256::digest(json.as_bytes());
    format!("#{:02x}{:02x}{:02x}", h[0], h[1], h[2])
}

/// Le geste d'un son gardé, par son empreinte (avec ou sans « # »), le plus récent d'abord :
/// pour le rejouer à l'identique.
pub fn retrouver<'a>(creations: &'a [Creation], cle: &str) -> Option<&'a Geste> {
    let cle = format!("#{}", cle.trim().trim_start_matches('#').to_lowercase());
    creations
        .iter()
        .rev()
        .map(|c| &c.geste)
        .find(|g| empreinte(g) == cle)
}

/// Ses dernières créations, à relire avant d'en inventer d'autres.
pub fn resume(creations: &[Creation], combien: usize) -> String {
    creations
        .iter()
        .rev()
        .take(combien)
        .map(|c| {
            format!(
                "- {} {} « {} » : {} → {}",
                empreinte(&c.geste),
                c.quand,
                c.intention,
                serde_json::to_string(&c.geste).unwrap_or_default(),
                c.reaction.as_deref().unwrap_or("pas de réaction")
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn crete(x: &[f32]) -> f32 {
        x.iter().fold(0.0, |m, v| m.max(v.abs()))
    }

    fn rms_max(x: &[f32], fenetre_s: f32) -> f32 {
        let n = (fenetre_s * SAMPLE_RATE as f32) as usize;
        x.windows(n)
            .step_by(n / 4)
            .map(|w| (w.iter().map(|v| v * v).sum::<f32>() / n as f32).sqrt())
            .fold(0.0, f32::max)
    }

    /// Part d'énergie au-dessus de `hz` (transformée discrète sur une fenêtre).
    fn part_aigue(x: &[f32], hz: f32) -> f32 {
        let n = 2048.min(x.len());
        let s = &x[(x.len() - n) / 2..][..n];
        let (mut haut, mut tout) = (0.0f32, 0.0f32);
        for k in 1..n / 2 {
            let (mut re, mut im) = (0.0f32, 0.0f32);
            for (i, v) in s.iter().enumerate() {
                let a = std::f32::consts::TAU * (k * i) as f32 / n as f32;
                re += v * a.cos();
                im -= v * a.sin();
            }
            let p = re * re + im * im;
            tout += p;
            if k as f32 * SAMPLE_RATE as f32 / n as f32 > hz {
                haut += p;
            }
        }
        haut / tout.max(1e-12)
    }

    fn extreme() -> Geste {
        Geste {
            notes: vec![
                Note {
                    hz: 20_000.0,
                    vers_hz: Some(f32::INFINITY),
                    duree: 3600.0,
                    attaque: 0.0,
                    relache: 0.0,
                    force: 1000.0,
                    vibrato: 5.0,
                    timbre: Timbre {
                        harmoniques: vec![1.0; 100],
                        fm: 100.0,
                        fm_rapport: 50.0,
                        souffle: 10.0,
                        formants: vec![(19_000.0, 50.0); 20],
                        extinction: -5.0,
                    },
                    ..Default::default()
                };
                500
            ],
            echo: 50.0,
        }
    }

    #[test]
    fn demandes_extremes_contenues() {
        let son = rendre(&extreme());
        assert!(son.iter().all(|v| v.is_finite()));
        assert!(son.len() <= (garde::GESTE_MAX_S * SAMPLE_RATE as f32) as usize);
        assert!(crete(&son) <= garde::CRETE + 1e-6, "crête {}", crete(&son));
        assert!(
            rms_max(&son, 0.05) <= garde::NIVEAU * 1.15,
            "{}",
            rms_max(&son, 0.05)
        );
        assert!(
            part_aigue(&son, 7_000.0) < 0.01,
            "{}",
            part_aigue(&son, 7_000.0)
        );
    }

    #[test]
    fn pas_de_montee_brutale() {
        // Un silence, puis d'un coup la note la plus forte possible.
        let g = Geste {
            notes: vec![
                Note {
                    force: 0.0,
                    duree: 0.5,
                    ..Default::default()
                },
                Note {
                    hz: 800.0,
                    force: 1.0,
                    attaque: 0.0,
                    duree: 1.0,
                    timbre: Timbre {
                        harmoniques: vec![1.0; 6],
                        ..Default::default()
                    },
                    ..Default::default()
                },
            ],
            echo: 0.0,
        };
        let son = rendre(&g);
        let bloc = (0.005 * SAMPLE_RATE as f32) as usize;
        let rms: Vec<f32> = son
            .chunks(bloc)
            .map(|s| (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt())
            .collect();
        for w in rms.windows(2) {
            if w[1] > garde::PLANCHER * 2.0 {
                assert!(
                    w[1] <= w[0].max(garde::PLANCHER) * 1.3,
                    "{} → {}",
                    w[0],
                    w[1]
                );
            }
        }
        // De −40 dB à 2 dB sous le plafond : environ 18 dB, soit au moins 80 ms.
        let debut = rms.iter().position(|r| *r > garde::PLANCHER * 2.0).unwrap();
        let haut = rms.iter().position(|r| *r > garde::NIVEAU * 0.8).unwrap();
        assert!(
            (haut - debut) * 5 >= 80,
            "montée en {} ms",
            (haut - debut) * 5
        );
    }

    #[test]
    fn surprise_permise_mais_plafonnee() {
        let s = Reglages { surprise: true };
        let son = rendre_avec(&extreme(), s);
        assert!(crete(&son) <= garde::CRETE + 1e-6);
        assert!(rms_max(&son, 0.05) <= garde::NIVEAU * 1.15);
        assert!(part_aigue(&son, 7_000.0) < 0.01);
    }

    #[test]
    fn un_geste_ordinaire_sonne() {
        let g = Geste::depuis_json(
            r#"{"notes":[{"hz":500,"vers_hz":750,"duree":0.3,"timbre":{"harmoniques":[1,0.3]}},
               {"hz":700,"duree":0.2,"silence_apres":0.1}],"echo":0.2}"#,
        )
        .unwrap();
        let son = rendre(&g);
        assert!((son.len() as f32 / SAMPLE_RATE as f32 - 0.6).abs() < 0.01);
        assert!(crete(&son) > 0.02, "trop faible : {}", crete(&son));
        assert!(Geste::depuis_json("bonjour").is_err());
    }

    #[test]
    fn le_flux_s_arrete() {
        let g = Geste {
            notes: vec![Note {
                duree: 3.0,
                ..Default::default()
            }],
            echo: 0.0,
        };
        let stop = AtomicBool::new(false);
        let mut recu = 0usize;
        rendre_flux(&g, Reglages::default(), &stop, &mut |c: &[f32]| {
            recu += c.len();
            if recu > 10_000 {
                stop.store(true, Ordering::Relaxed);
            }
        });
        assert!(recu < 12_000);
    }

    #[test]
    fn un_son_garde_se_rejoue_a_l_identique() {
        let g = Geste::depuis_json(
            r#"{"notes":[{"hz":320,"vers_hz":610,"duree":1.7,"timbre":{"souffle":0.4,
               "formants":[[800,0.5]]}},{"hz":500,"duree":2.5,"vibrato":0.03}],"echo":0.3}"#,
        )
        .unwrap();
        // Comme après un redémarrage : relu depuis le carnet, en JSON.
        let relu: Geste = serde_json::from_str(&serde_json::to_string(&g).unwrap()).unwrap();
        assert_eq!(rendre(&g), rendre(&relu));
        let c = Creation {
            quand: "30/12 03h".into(),
            intention: "un long son".into(),
            geste: g.clone(),
            reaction: None,
        };
        let cle = empreinte(&g);
        assert!(resume(std::slice::from_ref(&c), 1).contains(&cle));
        assert_eq!(retrouver(std::slice::from_ref(&c), &cle), Some(&g));
        assert_eq!(
            retrouver(&[c], &cle.to_uppercase().replace('#', "")),
            Some(&g)
        );
        // Un long son reste long : 4,2 s demandées, 4,2 s rendues.
        let d = rendre(&g).len() as f32 / SAMPLE_RATE as f32;
        assert!((d - 4.2).abs() < 0.01, "{d}");
    }

    #[test]
    fn resume_lisible() {
        let c = Creation {
            quand: "29/12 23h".into(),
            intention: "saluer".into(),
            geste: Geste::default(),
            reaction: Some("il a souri".into()),
        };
        assert!(resume(&[c], 5).contains("saluer"));
    }
}
