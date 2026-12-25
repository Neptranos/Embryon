//! Mesures du ton de la voix d'une phrase : hauteur, variation, volume, débit.
//!
//! Choix de Jérémie (2026-12-16) : pas de modèle d'émotion vocale (peu fiable en
//! français) ; ces mesures sont comparées à ses habitudes par l'appelant.

use serde::{Deserialize, Serialize};

/// Mesures d'une phrase dite.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Prosodie {
    /// Hauteur médiane de la voix (Hz), 0 si aucune trame voisée.
    pub hauteur_hz: f32,
    /// Variation de la hauteur (écart-type en demi-tons) : voix monotone ou animée.
    pub variation_dt: f32,
    /// Volume moyen des trames de parole (dB, pleine échelle).
    pub volume_db: f32,
    /// Débit (syllabes par seconde, estimées d'après le texte).
    pub debit: f32,
    /// Durée de l'extrait (s).
    pub secondes: f32,
}

/// Nombre de syllabes d'un texte français, estimé par les groupes de voyelles.
pub fn syllabes(texte: &str) -> usize {
    let mut n = 0;
    let mut dans = false;
    for c in texte.to_lowercase().chars() {
        let v = "aeiouyàâäéèêëîïôöùûüœæ".contains(c);
        if v && !dans {
            n += 1;
        }
        dans = v;
    }
    n
}

/// Hauteur d'une trame par autocorrélation (60-400 Hz), si elle est voisée.
fn hauteur(trame: &[f32], frequence: f32) -> Option<f32> {
    let min = (frequence / 400.0) as usize;
    let max = ((frequence / 60.0) as usize).min(trame.len() - 1);
    let e0: f32 = trame.iter().map(|x| x * x).sum();
    if e0 <= 0.0 {
        return None;
    }
    let mut meilleur = (0usize, 0.0f32);
    for d in min..=max {
        let c: f32 = trame[..trame.len() - d]
            .iter()
            .zip(&trame[d..])
            .map(|(a, b)| a * b)
            .sum();
        let c = c / e0;
        if c > meilleur.1 {
            meilleur = (d, c);
        }
    }
    (meilleur.1 > 0.45 && meilleur.0 > 0).then_some(frequence / meilleur.0.max(1) as f32)
}

/// Mesure une phrase (mono, `frequence` Hz) et son texte transcrit.
pub fn mesurer(audio: &[f32], frequence: u32, texte: &str) -> Prosodie {
    let f = frequence as f32;
    let secondes = audio.len() as f32 / f;
    let taille = (f * 0.04) as usize; // trames de 40 ms
    let pas = (f * 0.02) as usize;
    let mut hauteurs = Vec::new();
    let mut volumes = Vec::new();
    let mut i = 0;
    while taille > 0 && i + taille <= audio.len() {
        let t = &audio[i..i + taille];
        let rms = (t.iter().map(|x| x * x).sum::<f32>() / taille as f32).sqrt();
        let db = 20.0 * rms.max(1e-6).log10();
        if db > -45.0 {
            volumes.push(db);
            if let Some(h) = hauteur(t, f) {
                hauteurs.push(h);
            }
        }
        i += pas;
    }
    hauteurs.sort_by(|a, b| a.total_cmp(b));
    let hauteur_hz = hauteurs.get(hauteurs.len() / 2).copied().unwrap_or(0.0);
    let variation_dt = if hauteurs.len() > 2 && hauteur_hz > 0.0 {
        let dt: Vec<f32> = hauteurs
            .iter()
            .map(|h| 12.0 * (h / hauteur_hz).log2())
            .collect();
        let m = dt.iter().sum::<f32>() / dt.len() as f32;
        (dt.iter().map(|x| (x - m).powi(2)).sum::<f32>() / dt.len() as f32).sqrt()
    } else {
        0.0
    };
    let volume_db = if volumes.is_empty() {
        -90.0
    } else {
        volumes.iter().sum::<f32>() / volumes.len() as f32
    };
    // Débit sur le temps de parole (trames au-dessus du seuil), pas sur les silences.
    let parole = volumes.len() as f32 * pas as f32 / f;
    let debit = if parole > 0.3 {
        syllabes(texte) as f32 / parole
    } else {
        0.0
    };
    Prosodie {
        hauteur_hz,
        variation_dt,
        volume_db,
        debit,
        secondes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voyelle(f0: f32, amp: f32, s: f32) -> Vec<f32> {
        (0..(16000.0 * s) as usize)
            .map(|i| {
                let t = i as f32 / 16000.0;
                amp * ((2.0 * std::f32::consts::PI * f0 * t).sin()
                    + 0.5 * (4.0 * std::f32::consts::PI * f0 * t).sin())
            })
            .collect()
    }

    #[test]
    fn syllabes_francaises() {
        assert_eq!(syllabes("Bonjour Embryon"), 4); // « bryon » compté en un
        assert_eq!(syllabes("aujourd'hui"), 3);
    }

    #[test]
    fn hauteur_volume_debit() {
        let grave = mesurer(&voyelle(110.0, 0.1, 2.0), 16000, "un deux trois quatre");
        assert!((grave.hauteur_hz - 110.0).abs() < 5.0, "{grave:?}");
        assert!(grave.variation_dt < 0.5);
        let aigu_fort = mesurer(&voyelle(220.0, 0.5, 2.0), 16000, "un deux trois quatre");
        assert!((aigu_fort.hauteur_hz - 220.0).abs() < 8.0, "{aigu_fort:?}");
        assert!(aigu_fort.volume_db > grave.volume_db + 10.0);
        assert!((grave.debit - 2.5).abs() < 0.3, "{grave:?}"); // 5 syllabes (qua-tre) en 2 s
        let silence = mesurer(&vec![0.0; 16000], 16000, "");
        assert_eq!(silence.hauteur_hz, 0.0);
    }
}
