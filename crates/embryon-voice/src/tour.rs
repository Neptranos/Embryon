//! Fin de tour : la phrase entendue est-elle finie, ou Jérémie cherche-t-il ses mots ?
//!
//! Une pause ne suffit pas à le dire. On regarde ce qui a été transcrit : « … et », « je
//! voudrais que » ou « euh » appellent une suite, et la transcription ne met pas de
//! ponctuation finale à une phrase restée en l'air.

use crate::text::normalize;

/// Attente d'une suite quand la phrase est clairement inachevée (s).
const ATTENTE_LONGUE: f32 = 3.0;
/// Attente quand rien ne dit que la phrase est finie (s).
const ATTENTE_COURTE: f32 = 0.7;

/// Mots après lesquels une phrase française ne s'arrête pas.
const EN_SUSPENS: &[&str] = &[
    "et",
    "ou",
    "ni",
    "mais",
    "donc",
    "car",
    "que",
    "qu",
    "qui",
    "quoi que",
    "dont",
    "si",
    "comme",
    "quand",
    "lorsque",
    "puisque",
    "parce",
    "parce que",
    "alors",
    "puis",
    "ensuite",
    "le",
    "la",
    "les",
    "l",
    "un",
    "une",
    "des",
    "du",
    "de",
    "d",
    "au",
    "aux",
    "a",
    "en",
    "dans",
    "sur",
    "sous",
    "avec",
    "sans",
    "pour",
    "par",
    "vers",
    "chez",
    "entre",
    "depuis",
    "pendant",
    "avant de",
    "mon",
    "ma",
    "mes",
    "ton",
    "ta",
    "tes",
    "son",
    "sa",
    "ses",
    "notre",
    "nos",
    "votre",
    "vos",
    "leur",
    "leurs",
    "ce",
    "cet",
    "cette",
    "ces",
    "je",
    "j",
    "tu",
    "il",
    "elle",
    "on",
    "nous",
    "vous",
    "ils",
    "elles",
    "me",
    "m",
    "te",
    "t",
    "se",
    "s",
    "ne",
    "n",
    "est",
    "sont",
    "suis",
    "ai",
    "as",
    "ont",
    "tres",
    "plus de",
    "moins de",
    "euh",
    "heu",
    "hum",
    "hmm",
    "ben",
    "bah",
    "genre",
    "c est a dire",
    "par exemple",
    "je veux",
    "je voudrais",
    "j aimerais",
    "est ce que",
    "quel",
    "quelle",
    "quels",
    "quelles",
    "chaque",
    "plusieurs",
];

/// Fins qui ressemblent à une suspension mais concluent.
const CONCLUENT: &[&str] = &[
    "vas y",
    "ca y est",
    "c est qui",
    "tu es la",
    "es tu la",
    "qui est ce",
    "qu est ce que c est",
    "et alors",
    "et puis alors",
    "ainsi de suite",
    "comme ca",
    "quelle heure il est",
    "ou il est",
    "comment il est",
    "il y en a",
    "on y va",
    "tu en as",
    "j en ai",
    "ou elle est",
    "dis le",
    "fais le",
    "fais la",
    "garde le",
    "garde la",
    "lis le",
    "lis la",
    "arrete la",
    "arrete le",
    "montre le",
    "montre la",
    "prends le",
    "prends la",
    "pourquoi pas",
    "t es ou",
    "tu es ou",
    "il est ou",
    "elle est ou",
    "c est ou",
    "et ta soeur",
    "et elle",
    "et lui",
    "et toi",
    "d accord",
    "tu sais qui je suis",
    "qui je suis",
    "qui tu es",
    "ou je suis",
    "ou tu es",
    "comme je suis",
];

/// Secondes à attendre une suite avant de répondre (0 : la phrase est finie).
pub fn attente(texte: &str) -> f32 {
    let t = texte.trim();
    if t.is_empty() {
        return 0.0;
    }
    let n = normalize(t);
    let finit = |liste: &[&str]| {
        liste
            .iter()
            .any(|m| n == *m || n.ends_with(&format!(" {m}")))
    };
    if t.ends_with('?') || t.ends_with('!') {
        // Une question peut finir par « … tu l'as ? » ; mais « et ? » attend la suite.
        return if n.split(' ').count() > 1 || !finit(EN_SUSPENS) {
            0.0
        } else {
            ATTENTE_LONGUE
        };
    }
    if t.ends_with(',') || t.ends_with('…') || t.ends_with("...") {
        return ATTENTE_LONGUE;
    }
    if finit(EN_SUSPENS) && !finit(CONCLUENT) {
        return ATTENTE_LONGUE;
    }
    if t.ends_with('.') {
        0.0
    } else {
        ATTENTE_COURTE
    }
}

/// Réunit deux morceaux d'une même phrase, coupée par une pause.
pub fn joindre(debut: &str, suite: &str) -> String {
    let debut = debut.trim_end_matches(['.', '…', ' ']);
    let suite = suite.trim();
    if debut.is_empty() {
        return suite.into();
    }
    if suite.is_empty() {
        return debut.into();
    }
    // Majuscule de début de phrase ajoutée par la transcription : seulement les petits
    // mots, pour ne pas abîmer un nom propre.
    let premier = suite.split([' ', '\'', '’']).next().unwrap_or_default();
    let bas = premier.to_lowercase();
    if EN_SUSPENS.contains(&normalize(&bas).as_str()) {
        format!("{debut} {bas}{}", &suite[premier.len()..])
    } else {
        format!("{debut} {suite}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phrases_finies() {
        for p in [
            "Tu m'entends ?",
            "Réveille-toi Embryon.",
            "Rappelle-moi d'appeler ma sœur samedi matin.",
            "Merci beaucoup.",
            "Vas-y.",
            "Tu l'as ?",
            "Et toi ?",
            "Stop.",
            "Il est où ?",
            "",
        ] {
            assert_eq!(attente(p), 0.0, "{p}");
        }
    }

    #[test]
    fn phrases_en_l_air() {
        for p in [
            "Et j'aimerais surtout apprendre à te connaître et...",
            "Et j'aimerais surtout apprendre à te connaître et.",
            "Je voudrais que tu me",
            "Alors, euh.",
            "Est-ce que tu pourrais regarder si",
            "D'abord,",
        ] {
            assert_eq!(attente(p), ATTENTE_LONGUE, "{p}");
        }
        assert_eq!(attente("Rappelle-moi demain matin"), ATTENTE_COURTE);
    }

    #[test]
    fn morceaux_reunis() {
        assert_eq!(
            joindre("J'aimerais te connaître et...", "Le faire bien."),
            "J'aimerais te connaître et le faire bien."
        );
        assert_eq!(joindre("Je vais à.", "Lyon."), "Je vais à Lyon.");
        assert_eq!(joindre("", "Oui."), "Oui.");
    }
}
