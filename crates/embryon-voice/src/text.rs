//! Traitement du texte pour la voix : normalisation, mot d'éveil, phrases de
//! mise en veille, découpage en phrases pour la synthèse et nettoyage du
//! texte du modèle avant lecture à voix haute.

/// Minuscules, sans accents ni ponctuation, espaces simples.
///
/// « Réveille-toi, Embryon ! » → « reveille toi embryon ».
pub fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        let c = match c {
            'à' | 'â' | 'ä' | 'á' | 'ã' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' | 'í' => 'i',
            'ô' | 'ö' | 'ó' => 'o',
            'ù' | 'û' | 'ü' | 'ú' => 'u',
            'ÿ' => 'y',
            'ç' => 'c',
            'œ' => {
                out.push_str("oe");
                continue;
            }
            'æ' => {
                out.push_str("ae");
                continue;
            }
            c if c.is_alphanumeric() => c,
            _ => ' ',
        };
        out.push(c);
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Simplification phonétique grossière du français, pour comparer ce que la
/// reconnaissance a entendu (« embrion », « en brillon », « ambryon »…) à la
/// phrase attendue sans se soucier de l'orthographe.
pub fn phonetic(text: &str) -> String {
    let n = normalize(text).replace(' ', "");
    let mut s = n
        .replace("eill", "ey")
        .replace("ill", "y")
        .replace("ph", "f")
        .replace("qu", "k")
        .replace("ch", "x")
        .replace("eau", "o")
        .replace("ou", "u")
        .replace("au", "o")
        .replace("ai", "e")
        .replace("ei", "e")
        .replace("an", "en")
        .replace("am", "en")
        .replace("em", "en")
        .replace("on", "o")
        .replace("om", "o");
    s = s.replace('c', "k").replace('y', "i").replace('h', "");
    // Lettres doublées.
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if !out.ends_with(c) {
            out.push(c);
        }
    }
    out
}

/// Distance d'édition (Levenshtein) entre deux chaînes.
pub fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// Résultat de la recherche d'une phrase clé dans une transcription.
#[derive(Debug, Clone, PartialEq)]
pub struct PhraseMatch {
    /// Similarité phonétique (1 = identique).
    pub score: f32,
    /// Ce qui a été dit après la phrase clé (la demande), texte d'origine.
    pub rest: String,
}

/// Cherche `phrase` au début de `heard` (avec au plus quelques mots parasites
/// avant : « euh », « bon »…). Renvoie la meilleure correspondance si sa
/// similarité phonétique atteint `threshold`.
pub fn find_phrase(heard: &str, phrase: &str, threshold: f32) -> Option<PhraseMatch> {
    let target = phonetic(phrase);
    if target.is_empty() {
        return None;
    }
    // Mots d'origine (pour rendre la suite telle qu'elle a été transcrite).
    let words: Vec<&str> = heard.split_whitespace().collect();
    let mut best: Option<(f32, usize)> = None;
    let max_skip = 3.min(words.len());
    for start in 0..=max_skip {
        let mut candidate = String::new();
        for (end, w) in words.iter().enumerate().skip(start) {
            candidate.push_str(w);
            candidate.push(' ');
            let p = phonetic(&candidate);
            if p.len() > target.len() * 2 {
                break;
            }
            let d = levenshtein(&p, &target);
            let score = 1.0 - d as f32 / target.len().max(p.len()) as f32;
            // Un mot sauté au début coûte un peu.
            let score = score - 0.04 * start as f32;
            if best.is_none_or(|(s, _)| score > s) {
                best = Some((score, end + 1));
            }
        }
    }
    let (score, end) = best?;
    if score < threshold {
        return None;
    }
    let rest = words[end..].join(" ");
    let rest = rest
        .trim_start_matches(|c: char| c.is_ascii_punctuation() || c.is_whitespace())
        .to_string();
    Some(PhraseMatch { score, rest })
}

/// Vrai si la transcription est une demande de mise en veille
/// (« dors », « mets-toi en veille », « au revoir Embryon », « bonne nuit »…).
/// La comparaison est phonétique : « met toi en veil » passe aussi.
pub fn is_sleep_request(heard: &str) -> bool {
    let mut n = normalize(heard);
    while let Some(x) = [
        " s il te plait",
        " s il vous plait",
        " stp",
        " merci",
        " embryon",
    ]
    .iter()
    .find_map(|suffix| n.strip_suffix(suffix))
    {
        n = x.to_string();
    }
    let n = n.strip_prefix("embryon ").unwrap_or(&n);
    let p = phonetic(n);
    if p.is_empty() {
        return false;
    }
    const PHRASES: &[&str] = &[
        "dors",
        "rendors toi",
        "va dormir",
        "tu peux dormir",
        "tu peux aller dormir",
        "mets toi en veille",
        "en veille",
        "retourne en veille",
        "au revoir",
        "bonne nuit",
        "a plus tard",
        "c est tout",
        "c est tout merci",
        "merci c est tout",
        "ce sera tout",
    ];
    PHRASES.iter().any(|ph| {
        let t = phonetic(ph);
        let d = levenshtein(&p, &t);
        // Mots très courts (« dors ») : correspondance exacte seulement.
        if t.len() <= 4 {
            d == 0
        } else {
            1.0 - d as f32 / t.len().max(p.len()) as f32 >= 0.8
        }
    })
}

/// Demande de se taire, seule dans la phrase (« stop », « attends », « tais-toi »…).
pub fn is_stop_request(heard: &str) -> bool {
    let n = normalize(heard);
    let mut mots: Vec<&str> = n
        .split(' ')
        .filter(|m| !matches!(*m, "embryon" | "non" | "ok" | "euh" | "merci" | "oh" | "eh"))
        .collect();
    mots.dedup();
    let n = mots.join(" ");
    let n = [
        " s il te plait",
        " une seconde",
        " un peu",
        " deux secondes",
        " c est bon",
    ]
    .iter()
    .fold(n.as_str(), |n, x| n.strip_suffix(x).unwrap_or(n));
    matches!(
        n,
        "stop"
            | "stope"
            | "stoppe"
            | "attends"
            | "attend"
            | "attendez"
            | "a temps" // « attends », mal entendu
            | "a tant"
            | "arrete"
            | "arrete toi"
            | "arrete de parler"
            | "tais toi"
            | "chut"
            | "silence"
            | "ca suffit"
            | "c est bon"
            | "pause"
            | "coupe"
            | "la ferme"
    )
}

/// Petit mot d'écoute (« oui », « d'accord », « mh mh ») qui ne demande rien.
pub fn est_acquiescement(heard: &str) -> bool {
    let n = normalize(heard).replace("d accord", "daccord");
    !n.is_empty()
        && n.split(' ').all(|m| {
            matches!(
                m,
                "oui"
                    | "ouais"
                    | "ok"
                    | "okay"
                    | "daccord"
                    | "mh"
                    | "mm"
                    | "mmh"
                    | "hm"
                    | "hmm"
                    | "hum"
                    | "ah"
                    | "oh"
                    | "euh"
                    | "uh"
                    | "bien"
                    | "super"
            )
        })
}

/// Découpe un flux de texte (morceaux de réponse du modèle) en phrases prêtes
/// à être lues : la synthèse commence dès la première phrase complète.
#[derive(Debug, Default)]
pub struct SentenceSplitter {
    buf: String,
    /// Dans un bloc de code : longueur de la barrière qui l'a ouvert.
    code: Option<usize>,
    /// Dans un dessin SVG écrit sans bloc de code.
    dessin: bool,
}

impl SentenceSplitter {
    /// Longueur au-delà de laquelle on coupe à une virgule pour ne pas faire
    /// attendre la première phrase trop longtemps.
    const SOFT_LIMIT: usize = 160;

    pub fn new() -> Self {
        Self::default()
    }

    /// Ajoute un morceau ; renvoie les phrases complètes.
    pub fn push(&mut self, piece: &str) -> Vec<String> {
        self.buf.push_str(piece);
        let mut out = Vec::new();
        while let Some(cut) = self.find_cut() {
            let sentence: String = self.buf.drain(..cut).collect();
            out.extend(self.a_dire(sentence.trim()));
        }
        out
    }

    /// Fin du flux : renvoie le reste.
    pub fn finish(&mut self) -> Option<String> {
        let s = std::mem::take(&mut self.buf);
        self.a_dire(s.trim())
    }

    /// Ce qui se dit de ce morceau : ni bloc de code, ni dessin, même répartis sur
    /// plusieurs morceaux.
    fn a_dire(&mut self, s: &str) -> Option<String> {
        let barriere = s.len() - s.trim_start_matches('`').len();
        if let Some(n) = self.code {
            if barriere >= n && barriere == s.len() {
                self.code = None;
            }
            return None;
        }
        if !self.dessin && barriere >= 3 && !s[barriere..].contains('`') {
            self.code = Some(barriere);
            return None;
        }
        let mut dit = String::new();
        let mut reste = s;
        loop {
            let (cherche, fin) = if self.dessin {
                ("</svg>", 6)
            } else {
                ("<svg", 0)
            };
            let Some(i) = reste.find(cherche) else {
                if !self.dessin {
                    dit.push_str(reste);
                }
                break;
            };
            if !self.dessin {
                dit.push_str(&reste[..i]);
            }
            reste = &reste[i + fin..];
            self.dessin = !self.dessin;
        }
        let dit = dit.trim();
        (!dit.is_empty()).then(|| dit.to_owned())
    }

    fn find_cut(&self) -> Option<usize> {
        let chars: Vec<(usize, char)> = self.buf.char_indices().collect();
        for (i, &(pos, c)) in chars.iter().enumerate() {
            let next = chars.get(i + 1).map(|&(_, c)| c);
            let end = pos + c.len_utf8();
            // Une image décrite, « [image : …] », reste entière : `clean_for_speech` la retire.
            let ouverte = self.buf[..pos].rfind('[').is_some_and(|o| {
                let t = self.buf[o + 1..pos].trim_start();
                t.get(..5).is_some_and(|m| m.eq_ignore_ascii_case("image")) && !t.contains(']')
            });
            if ouverte && c != '\n' {
                continue;
            }
            match c {
                '.' | '!' | '?' | '…' | ';' | ':' => {
                    // Fin de phrase seulement si suivie d'un blanc (pas « 3.14 », « www.x »).
                    match next {
                        Some(n) if n.is_whitespace() => {
                            if c == '.' && is_abbreviation(&self.buf[..pos]) {
                                continue;
                            }
                            return Some(end);
                        }
                        Some('.' | '!' | '?' | '»' | '"' | ')') => continue,
                        _ => {}
                    }
                }
                '\n' => return Some(end),
                ',' if pos > Self::SOFT_LIMIT && next.is_some_and(char::is_whitespace) => {
                    return Some(end)
                }
                _ => {}
            }
        }
        None
    }
}

/// Réunit les phrases qui attendent leur tour : la première est dite seule, tout de suite ;
/// les suivantes partent par deux ou trois, pour une intonation qui se suit au lieu de
/// recommencer à chaque point.
#[derive(Default)]
pub struct Groupeur {
    attente: String,
}

impl Groupeur {
    const ASSEZ: usize = 300;
    /// Son restant sous lequel il faut parler sans attendre d'autre phrase : le temps d'en
    /// fabriquer la suite.
    const RESERVE_S: f32 = 4.0;

    /// Ajoute une phrase prête à dire.
    pub fn ajouter(&mut self, phrase: &str) {
        let phrase = phrase.trim();
        if phrase.is_empty() {
            return;
        }
        if !self.attente.is_empty() {
            // Un titre ou un élément de liste n'a pas de point : la voix doit s'y poser.
            if self.attente.ends_with(char::is_alphanumeric) {
                self.attente.push('.');
            }
            self.attente.push(' ');
        }
        self.attente.push_str(phrase);
    }

    /// Ce qu'il faut dire maintenant, s'il reste `reste_s` secondes de son à jouer.
    pub fn pret(&mut self, reste_s: f32) -> Option<String> {
        if reste_s < Self::RESERVE_S || self.attente.chars().count() >= Self::ASSEZ {
            self.finir()
        } else {
            None
        }
    }

    /// Tout ce qui reste.
    pub fn finir(&mut self) -> Option<String> {
        (!self.attente.is_empty()).then(|| std::mem::take(&mut self.attente))
    }
}

fn is_abbreviation(before: &str) -> bool {
    let last = before
        .rsplit(|c: char| !c.is_alphanumeric())
        .next()
        .unwrap_or("");
    matches!(
        last.to_lowercase().as_str(),
        "m" | "mme"
            | "mlle"
            | "dr"
            | "pr"
            | "st"
            | "ste"
            | "etc"
            | "cf"
            | "p"
            | "n"
            | "env"
            | "av"
            | "j"
    ) || (last.len() == 1 && last.chars().all(|c| c.is_uppercase()))
}

/// Nettoie une phrase du modèle avant de la dire : retire le Markdown, les
/// blocs de code, les liens, les émojis ; remplace quelques symboles.
pub fn clean_for_speech(text: &str) -> String {
    if embryon_core::texte::que_du_silence(text) {
        return String::new();
    }
    let text = &crate::graphie::avant(text);
    let mut s = String::with_capacity(text.len());
    let mut in_code = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            continue;
        }
        let t = t.trim_start_matches(['#', '>', '-', '*', '+']).trim_start();
        s.push_str(t);
        s.push(' ');
    }
    // Liens Markdown [texte](url) → texte ; une image ![texte](…) se voit, elle ne se dit pas.
    let mut out = String::with_capacity(s.len());
    let mut rest = s.as_str();
    while let Some(open) = rest.find('[') {
        // « [image : …] » : une image seulement décrite, la fenêtre la retire aussi.
        if let Some(fin) = rest[open..].find(']') {
            let mot = rest[open + 1..open + fin].split_once(':');
            if mot.is_some_and(|(m, _)| m.trim().eq_ignore_ascii_case("image"))
                && !rest[open + fin + 1..].starts_with('(')
            {
                out.push_str(&rest[..open]);
                rest = &rest[open + fin + 1..];
                continue;
            }
        }
        if let Some(mid) = rest[open..].find("](") {
            if let Some(close) = rest[open + mid..].find(')') {
                if let Some(avant) = rest[..open].strip_suffix('!') {
                    out.push_str(avant);
                } else {
                    out.push_str(&rest[..open]);
                    out.push_str(&rest[open + 1..open + mid]);
                }
                rest = &rest[open + mid + close + 1..];
                continue;
            }
        }
        out.push_str(&rest[..=open]);
        rest = &rest[open + 1..];
    }
    out.push_str(rest);
    let out: String = out
        .chars()
        .filter(|c| !matches!(c, '*' | '_' | '`' | '#' | '|' | '~'))
        .filter(|c| !is_emoji(*c))
        .collect();
    crate::graphie::apres(&crate::prononcer::prononcer(&out))
}

fn is_emoji(c: char) -> bool {
    matches!(
        c as u32,
        0x1F000..=0x1FAFF | 0x2300..=0x23FF | 0x2600..=0x27BF | 0x2B00..=0x2BFF | 0x20E3 | 0xFE0F | 0x200D
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const WAKE: &str = "Réveille-toi Embryon";

    #[test]
    fn phrases_groupees_sauf_la_premiere() {
        let mut g = Groupeur::default();
        g.ajouter("Bonjour !");
        assert_eq!(g.pret(0.0).as_deref(), Some("Bonjour !"));
        g.ajouter("Premier point");
        assert_eq!(g.pret(6.0), None, "il reste du son : on attend la suite");
        g.ajouter("Deuxième point.");
        assert_eq!(
            g.pret(3.0).as_deref(),
            Some("Premier point. Deuxième point.")
        );
        g.ajouter(&"a".repeat(320));
        assert!(g.pret(20.0).is_some());
        assert_eq!(g.finir(), None);
    }

    #[test]
    fn aucun_emoji_n_est_lu() {
        for e in ["😊", "✨", "⭐", "⏰", "❤️", "♪", "👩‍💻"] {
            assert_eq!(clean_for_speech(&format!("Oui {e}")).trim(), "Oui", "{e}");
            assert!(clean_for_speech(e).trim().is_empty(), "{e}");
        }
    }

    #[test]
    fn normalise() {
        assert_eq!(normalize("Réveille-toi, Embryon !"), "reveille toi embryon");
        assert_eq!(normalize("  Cœur  été "), "coeur ete");
    }

    #[test]
    fn mot_d_eveil_exact_et_variantes() {
        for heard in [
            "Réveille-toi Embryon.",
            "réveille toi embrion",
            "Réveille-toi, en Brion.",
            "Euh, réveille-toi Embryon.",
            "Réveilles-toi, Ambrion !",
        ] {
            let m = find_phrase(heard, WAKE, 0.75);
            assert!(m.is_some(), "non reconnu : {heard}");
        }
    }

    #[test]
    fn mot_d_eveil_avec_demande() {
        let m = find_phrase("Réveille-toi Embryon, quelle heure est-il ?", WAKE, 0.75).unwrap();
        assert_eq!(m.rest, "quelle heure est-il ?");
    }

    #[test]
    fn pas_de_faux_reveil() {
        for heard in [
            "Il fait beau aujourd'hui.",
            "Le réveil a sonné trop tôt.",
            "Embryon",
            "Réveille-toi.",
            "On a vu un embryon au microscope.",
            "",
        ] {
            assert!(
                find_phrase(heard, WAKE, 0.75).is_none(),
                "faux réveil : {heard}"
            );
        }
    }

    #[test]
    fn veille() {
        assert!(is_sleep_request("Dors."));
        assert!(is_sleep_request("Au revoir Embryon !"));
        assert!(is_sleep_request("Mets-toi en veille."));
        assert!(is_sleep_request(
            "Mets-toi en veille, s'il te plaît Embryon."
        ));
        assert!(is_sleep_request("Embryon, tu peux dormir."));
        assert!(!is_sleep_request("Je dors mal en ce moment."));
        assert!(!is_sleep_request("Mets la musique en route."));
    }

    #[test]
    fn acquiescer_n_est_pas_couper() {
        for p in ["Oui.", "Ah, d'accord.", "Mh mh.", "Ok super !"] {
            assert!(est_acquiescement(p), "{p}");
        }
        for p in ["", "Oui mais non.", "Pourquoi ?", "Stop."] {
            assert!(!est_acquiescement(p), "{p}");
        }
    }

    #[test]
    fn se_taire() {
        for p in [
            "Stop !",
            "Stop, stop.",
            "Attends, attends.",
            "Embryon, tais-toi s'il te plaît.",
        ] {
            assert!(is_stop_request(p), "{p}");
        }
        for p in [
            "Arrête le minuteur.",
            "Attends-moi demain à la gare.",
            "Merci.",
            "",
        ] {
            assert!(!is_stop_request(p), "{p}");
        }
    }

    #[test]
    fn decoupage_en_phrases() {
        let mut s = SentenceSplitter::new();
        let mut out = Vec::new();
        for piece in [
            "Bonjour Jé",
            "rémie. Il est 3",
            ".14 h ! M. Dupont",
            " arrive. Fin",
        ] {
            out.extend(s.push(piece));
        }
        out.extend(s.finish());
        assert_eq!(
            out,
            vec![
                "Bonjour Jérémie.",
                "Il est 3.14 h !",
                "M. Dupont arrive.",
                "Fin"
            ]
        );
    }

    #[test]
    fn ni_code_ni_dessin_a_voix_haute() {
        let texte = "[image : une plage] Il fait beau ![un soleil](☀️) à midi.\n\n```svg\n<svg viewBox=\"0 0 9 9\">\n\
                     <text>Oui. Non.</text>\n</svg>\n```\nSors ! <svg><text>Vu. Lu.</text>\n</svg> Bonne balade.";
        // Quel que soit le découpage des morceaux reçus.
        for n in [1, 3, 7, 500] {
            let c: Vec<char> = texte.chars().collect();
            let mut s = SentenceSplitter::new();
            let mut dit = Vec::new();
            for p in c.chunks(n) {
                dit.extend(s.push(&p.iter().collect::<String>()));
            }
            dit.extend(s.finish());
            let dit = dit
                .iter()
                .map(|p| clean_for_speech(p))
                .collect::<Vec<_>>()
                .join(" ");
            let mots = dit.split_whitespace().collect::<Vec<_>>().join(" ");
            assert_eq!(mots, "Il fait beau à midi. Sors ! Bonne balade.", "{n}");
        }
    }

    #[test]
    fn nettoyage() {
        assert_eq!(
            clean_for_speech(
                "## Titre\n- **gras** et [lien](http://x.y) 😊\n```rust\nfn main(){}\n```\n50 %"
            ),
            "Titre gras et lien cinquante pour cent"
        );
    }
}
