//! Reconnaissance de la phrase d'éveil dans une transcription.
//!
//! La transcription peut écorcher le nom (« embrion », « en bryon »…) : on compare
//! les lettres sans accents ni ponctuation, avec une distance d'édition, sur la
//! meilleure fenêtre de la transcription.

use unicode_normalization::UnicodeNormalization;

/// Minuscules, sans accents, lettres et chiffres seulement (les espaces sont retirés).
pub fn normalize(s: &str) -> String {
    s.nfd()
        .filter(|c| !unicode_normalization::char::is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_alphanumeric())
        .collect()
}

fn levenshtein(a: &[char], b: &[char]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let sub = prev[j] + usize::from(ca != cb);
            cur[j + 1] = sub.min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// Ressemblance (0 à 1) entre la phrase d'éveil et le meilleur passage de `heard`.
pub fn similarity(phrase: &str, heard: &str) -> f32 {
    let p: Vec<char> = normalize(phrase).chars().collect();
    let h: Vec<char> = normalize(heard).chars().collect();
    if p.is_empty() || h.is_empty() {
        return 0.0;
    }
    if h.len() <= p.len() {
        return 1.0 - levenshtein(&p, &h) as f32 / p.len() as f32;
    }
    // Meilleure fenêtre de longueur proche de la phrase.
    let mut best = 0.0f32;
    let slack = p.len() / 4;
    for len in p.len().saturating_sub(slack)..=(p.len() + slack).min(h.len()) {
        for start in 0..=h.len() - len {
            let d = levenshtein(&p, &h[start..start + len]);
            best = best.max(1.0 - d as f32 / p.len() as f32);
        }
    }
    best
}

/// Détecteur de phrase d'éveil.
#[derive(Debug, Clone)]
pub struct WakeWord {
    phrase: String,
    threshold: f32,
}

impl WakeWord {
    /// `threshold` : ressemblance minimale (0,75 par défaut dans la configuration).
    pub fn new(phrase: &str, threshold: f32) -> Self {
        Self {
            phrase: phrase.to_owned(),
            threshold,
        }
    }

    /// Si la transcription contient la phrase d'éveil, renvoie ce qui suit
    /// (« Réveille-toi Embryon, quelle heure est-il ? » → « quelle heure est-il ? »).
    pub fn detect(&self, heard: &str) -> Option<String> {
        if similarity(&self.phrase, heard) < self.threshold {
            return None;
        }
        // Ce qui suit : après le dernier mot ressemblant au dernier mot de la phrase.
        let last = self.phrase.split_whitespace().last().map(normalize)?;
        let words: Vec<&str> = heard.split_whitespace().collect();
        let mut cut = None;
        for (i, w) in words.iter().enumerate() {
            let nw = normalize(w);
            if !nw.is_empty() && similarity(&last, &nw) >= 0.6 {
                cut = Some(i + 1);
            }
        }
        let rest = match cut {
            Some(i) => words[i..].join(" "),
            None => String::new(),
        };
        Some(
            rest.trim_start_matches(|c: char| c.is_ascii_punctuation() || c.is_whitespace())
                .to_owned(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_strips_accents_and_punctuation() {
        assert_eq!(normalize("Réveille-toi, Embryon !"), "reveilletoiembryon");
    }

    #[test]
    fn detects_variants() {
        let w = WakeWord::new("Réveille-toi Embryon", 0.75);
        for heard in [
            "Réveille-toi Embryon.",
            "réveille toi embrion",
            "Eh, réveille-toi, Embryon !",
            "Réveille toi en Bryon",
        ] {
            assert!(w.detect(heard).is_some(), "{heard}");
        }
        for heard in [
            "Bonjour tout le monde",
            "Il fait beau aujourd'hui",
            "Réveille-toi",
            "",
        ] {
            assert!(w.detect(heard).is_none(), "{heard}");
        }
    }

    #[test]
    fn returns_what_follows() {
        let w = WakeWord::new("Réveille-toi Embryon", 0.75);
        assert_eq!(
            w.detect("Réveille-toi Embryon, quelle heure est-il ?")
                .unwrap(),
            "quelle heure est-il ?"
        );
        assert_eq!(w.detect("Réveille-toi Embryon.").unwrap(), "");
    }
}
