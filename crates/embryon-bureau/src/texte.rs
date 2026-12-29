//! Comparer des noms : ce que Jérémie dit (« taïdal ») et ce que Windows affiche (« TIDAL.exe »).

/// Minuscules, sans accents ; tout ce qui n'est ni lettre ni chiffre devient une espace.
pub fn simplifier(t: &str) -> String {
    let s: String = t
        .chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à' | 'â' | 'ä' | 'á' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' | 'í' => 'i',
            'ô' | 'ö' | 'ó' => 'o',
            'ù' | 'û' | 'ü' | 'ú' => 'u',
            'ç' => 'c',
            c if c.is_alphanumeric() => c,
            _ => ' ',
        })
        .collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Un mot du texte commence-t-il par l'un de ces débuts ? (déjà simplifiés)
pub fn mot_commence(simple: &str, debuts: &[&str]) -> bool {
    let s = format!(" {simple}");
    debuts.iter().any(|d| s.contains(&format!(" {d}")))
}

/// Nombre de lettres à changer pour passer de l'un à l'autre.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut ligne: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diag = ligne[0];
        ligne[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let haut = ligne[j + 1];
            ligne[j + 1] = (diag + usize::from(ca != *cb))
                .min(haut + 1)
                .min(ligne[j] + 1);
            diag = haut;
        }
    }
    ligne[b.len()]
}

/// À quel point `nom` répond à `demande` : 0 (pas du tout) à 100 (exactement).
pub fn ressemblance(demande: &str, nom: &str) -> u8 {
    let (d, n) = (simplifier(demande), simplifier(nom));
    if d.is_empty() || n.is_empty() {
        return 0;
    }
    if d == n {
        return 100;
    }
    let mots: Vec<&str> = n.split(' ').collect();
    if d.split(' ').all(|m| mots.contains(&m)) {
        return 90;
    }
    if d.replace(' ', "") == n.replace(' ', "") {
        return 95;
    }
    if d.chars().count() >= 3 && d.split(' ').all(|m| mots.iter().any(|x| x.starts_with(m))) {
        return 75;
    }
    // Mal transcrit à la voix : quelques lettres d'écart, sur le nom entier ou un de ses mots.
    let ecart = d.chars().count() / 3;
    let proche = |x: &str| x.chars().count() >= 4 && distance(&d, x) <= ecart;
    if d.chars().count() >= 4 && (proche(&n) || mots.iter().any(|m| proche(m))) {
        return 50;
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noms_dits_et_affiches() {
        assert_eq!(ressemblance("Claude", "Claude"), 100);
        assert_eq!(ressemblance("tidal", "Nina Simone - TIDAL"), 90);
        assert_eq!(ressemblance("bloc notes", "Bloc-notes"), 100);
        assert_eq!(ressemblance("taïdal", "TIDAL"), 50);
        assert_eq!(ressemblance("cloud", "Claude"), 0);
        assert_eq!(ressemblance("discord", "Tidal"), 0);
        assert!(mot_commence("tout supprimer", &["supprim"]));
        assert!(!mot_commence("resupprimer", &["supprim"]));
    }
}
