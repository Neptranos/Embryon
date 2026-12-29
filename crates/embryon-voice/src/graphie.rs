//! Graphies que la synthèse vocale lit de travers, corrigées avant et après `prononcer`.
//!
//! Pocket TTS lit lettre par lettre ce qui est en majuscules : « C'EST » devient « cé apostrophe
//! e esse té » et « BIZARRES » « bizarresse ». Le modèle de langue écrit en majuscules pour
//! insister, ou quand on lui demande de changer de ton. Les sigles à épeler sont déjà traités par
//! `prononcer` ; ce qui reste en majuscules est donc un mot ordinaire, remis en minuscules.
//!
//! Avant `prononcer` : entités HTML et échappements laissés par un JSON (« &#39; » serait lu
//! « trente-neuf »), apostrophes rares, écriture inclusive, interjections.

/// À appliquer au texte brut, avant `prononcer`.
pub fn avant(texte: &str) -> String {
    let mut s = entites(texte);
    for (de, vers) in [
        ("\\'", "'"),
        ("\\\"", "\""),
        ("\\n", " "),
        ("\\u2019", "'"),
        ("\\u00a0", " "),
    ] {
        s = s.replace(de, vers);
    }
    let s: String = s
        .chars()
        .map(|c| match c {
            'ʼ' | '´' | '‘' | '′' | 'ˈ' => '\'',
            '\u{a0}' | '\u{202f}' => ' ',
            c => c,
        })
        .collect();
    let s = inclusif(&s);
    // « TRÈS » : un sigle n'a pas d'accent ; sans cela, `prononcer` épellerait « TR ».
    let s = casse(&s, |m| m.chars().any(|c| c.is_uppercase() && !c.is_ascii()));
    interjections(&s)
}

/// À appliquer après `prononcer` : les mots encore tout en majuscules passent en minuscules,
/// avec une capitale en début de phrase.
pub fn apres(texte: &str) -> String {
    casse(texte, |_| true)
}

/// Met en minuscules les mots tout en majuscules (deux lettres au moins) que `choisir` retient.
fn casse(texte: &str, choisir: impl Fn(&str) -> bool) -> String {
    let mut out = String::with_capacity(texte.len());
    let mut debut_phrase = true;
    let mut mot = String::new();
    let vider = |mot: &mut String, out: &mut String, debut: bool| {
        if mot.is_empty() {
            return;
        }
        let lettres = mot.chars().filter(|c| c.is_alphabetic()).count();
        let majuscules = mot.chars().all(|c| !c.is_alphabetic() || c.is_uppercase());
        if lettres >= 2 && majuscules && choisir(mot) {
            let bas = mot.to_lowercase();
            if debut {
                let mut c = bas.chars();
                if let Some(p) = c.next() {
                    out.extend(p.to_uppercase());
                    out.push_str(c.as_str());
                }
            } else {
                out.push_str(&bas);
            }
        } else {
            out.push_str(mot);
        }
        mot.clear();
    };
    for c in texte.chars() {
        if c.is_alphabetic() || c == '\'' || c == '’' || (c == '-' && !mot.is_empty()) {
            mot.push(c);
            continue;
        }
        let etait_debut = debut_phrase;
        if !mot.is_empty() {
            debut_phrase = false;
        }
        vider(&mut mot, &mut out, etait_debut);
        if matches!(c, '.' | '!' | '?' | '…' | '\n') {
            debut_phrase = true;
        } else if c.is_alphanumeric() {
            debut_phrase = false;
        }
        out.push(c);
    }
    let etait_debut = debut_phrase;
    vider(&mut mot, &mut out, etait_debut);
    out
}

fn entites(texte: &str) -> String {
    if !texte.contains('&') {
        return texte.to_string();
    }
    let mut out = String::with_capacity(texte.len());
    let mut reste = texte;
    while let Some(p) = reste.find('&') {
        out.push_str(&reste[..p]);
        reste = &reste[p..];
        let fin = reste
            .char_indices()
            .take(10)
            .find(|(_, c)| *c == ';')
            .map(|(f, _)| f);
        let remplace = fin.and_then(|f| {
            let nom = &reste[1..f];
            let c = match nom {
                "amp" => Some('&'),
                "apos" | "rsquo" | "lsquo" | "#39" | "#x27" | "#8217" => Some('\''),
                "quot" | "laquo" | "raquo" | "ldquo" | "rdquo" | "#34" => Some('"'),
                "nbsp" | "#160" => Some(' '),
                "lt" => Some('<'),
                "gt" => Some('>'),
                _ => nom
                    .strip_prefix('#')
                    .and_then(|n| match n.strip_prefix(['x', 'X']) {
                        Some(h) => u32::from_str_radix(h, 16).ok(),
                        None => n.parse().ok(),
                    })
                    .and_then(char::from_u32),
            };
            c.map(|c| (c, f + 1))
        });
        match remplace {
            Some((c, l)) => {
                out.push(c);
                reste = &reste[l..];
            }
            None => {
                out.push('&');
                reste = &reste[1..];
            }
        }
    }
    out.push_str(reste);
    out
}

/// « bizarre(s) », « prêt·e·s », « ami.e.s » : la forme longue, lue comme un seul mot.
fn inclusif(texte: &str) -> String {
    let mut s = texte.to_string();
    for (de, vers) in [
        ("(e)s", "es"),
        ("(es)", "es"),
        ("(s)", "s"),
        ("(e)", "e"),
        ("(x)", "x"),
    ] {
        let mut out = String::with_capacity(s.len());
        let mut reste = s.as_str();
        while let Some(p) = reste.find(de) {
            let avant_lettre = reste[..p].chars().last().is_some_and(char::is_alphabetic);
            out.push_str(&reste[..p]);
            out.push_str(if avant_lettre { vers } else { de });
            reste = &reste[p + de.len()..];
        }
        out.push_str(reste);
        s = out;
    }
    let c: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    for (i, &x) in c.iter().enumerate() {
        let entre_lettres =
            i > 0 && c[i - 1].is_alphabetic() && c.get(i + 1).is_some_and(|n| n.is_lowercase());
        if x == '·' && entre_lettres {
            continue;
        }
        out.push(x);
    }
    out
}

fn interjections(texte: &str) -> String {
    texte
        .split(' ')
        .map(|m| {
            let (corps, ponct) = m.split_at(m.trim_end_matches(|c: char| !c.is_alphabetic()).len());
            let bas = corps.to_lowercase();
            let dit =
                (bas.len() >= 2 && bas.contains('m') && bas.chars().all(|c| c == 'm' || c == 'h'))
                    .then_some("Hum");
            match dit {
                Some(d) => format!("{d}{ponct}"),
                None => m.to_string(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn majuscules_d_insistance() {
        assert_eq!(apres("C'EST BIZARRE."), "C'est bizarre.");
        assert_eq!(
            apres("Ces résultats sont BIZARRES."),
            "Ces résultats sont bizarres."
        );
        assert_eq!(apres("Oui. TRÈS bien !"), "Oui. Très bien !");
        assert_eq!(
            apres("Je suis à Paris, en France."),
            "Je suis à Paris, en France."
        );
        assert_eq!(apres("J'ai vu la NASA."), "J'ai vu la nasa.");
        assert_eq!(apres("Il a dit A puis B."), "Il a dit A puis B.");
        assert_eq!(apres("C'EST-À-DIRE"), "C'est-à-dire");
    }

    #[test]
    fn entites_et_echappements() {
        assert_eq!(
            avant("C&#39;est l&rsquo;idée &amp; voilà"),
            "C'est l'idée & voilà"
        );
        assert_eq!(avant("C\\'est fini"), "C'est fini");
        assert_eq!(avant("C\\u2019est fini"), "C'est fini");
        assert_eq!(avant("Cʼest ‘fini’"), "C'est 'fini’");
        assert_eq!(avant("A & B"), "A & B");
        assert_eq!(avant("C'est TRÈS bien. DÉJÀ ?"), "C'est très bien. Déjà ?");
    }

    #[test]
    fn ecriture_inclusive() {
        assert_eq!(avant("Des choses bizarre(s)."), "Des choses bizarres.");
        assert_eq!(avant("Tous prêt·e·s ?"), "Tous prêtes ?");
        assert_eq!(avant("Voir (s) ici"), "Voir (s) ici");
    }

    #[test]
    fn interjections_lues() {
        assert_eq!(avant("Hmm, je ne sais pas."), "Hum, je ne sais pas.");
        assert_eq!(avant("Mmh... d'accord"), "Hum... d'accord");
        assert_eq!(avant("Mmm"), "Hum");
        assert_eq!(avant("Mme Dupont"), "Mme Dupont");
    }
}
