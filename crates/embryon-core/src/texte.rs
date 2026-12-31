//! Ce qu'elle écrit pour ne rien dire.

/// Une didascalie seule (« (Silence) », « *silence* », « [Je reste silencieuse.] ») : elle se tait, il
/// n'y a rien à montrer ni à dire. Sans marque autour, « Silence » reste une réponse.
pub fn que_du_silence(texte: &str) -> bool {
    let t = texte.trim().trim_end_matches(['.', '…']);
    let dedans = [('(', ')'), ('[', ']'), ('*', '*'), ('_', '_')]
        .into_iter()
        .find_map(|(o, f)| t.strip_prefix(o)?.strip_suffix(f));
    let Some(d) = dedans.filter(|d| !d.contains(['(', ')', '[', ']', '\n'])) else {
        return false;
    };
    let d = d.to_lowercase();
    d.split_whitespace().count() <= 6
        && (d.split(|c: char| !c.is_alphanumeric()))
            .any(|m| matches!(m, "silence" | "silencieuse" | "silencieusement" | "muette"))
}

#[cfg(test)]
mod tests {
    use super::que_du_silence;

    #[test]
    fn une_didascalie_de_silence() {
        for t in [
            "(Silence)",
            " (silence.) \n",
            "*Silence*",
            "**Silence**",
            "[Je reste silencieuse.]",
        ] {
            assert!(que_du_silence(t), "{t}");
        }
        for t in [
            "",
            "Silence",
            "♪",
            "(rires)",
            "(Silence) Oui, tu peux sortir.",
            "Le silence (celui de la nuit) me plaît",
            "(Le silence entre deux notes compte autant que les notes)",
        ] {
            assert!(!que_du_silence(t), "{t}");
        }
    }
}
