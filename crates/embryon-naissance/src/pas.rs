//! Un pas : ce qu'elle a envie de faire quand personne ne parle. Le modèle choisit, le code
//! vérifie seulement la forme.

use serde::Deserialize;

use crate::Parole;

/// Un `null` vaut un texte vide : le modèle écrit parfois l'un pour l'autre.
fn ou_vide<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(d)?.unwrap_or_default())
}

/// Son choix.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Pas {
    /// Ce qu'elle a envie de savoir ou d'essayer, avec ses mots.
    #[serde(deserialize_with = "ou_vide")]
    pub envie: String,
    /// La chose concernée, si elle en vise une.
    #[serde(deserialize_with = "ou_vide")]
    pub chose: String,
    /// Ce qu'elle veut dire tout haut. Vide : elle garde le silence.
    #[serde(deserialize_with = "ou_vide")]
    pub dire: String,
    /// Prénom de l'utilisateur, s'il l'a donné.
    pub prenom: Option<String>,
    /// Secondes avant de se reposer la question, si rien ne se passe d'ici là.
    pub pause_s: Option<f64>,
    /// Elle estime que sa naissance est finie.
    pub finie: bool,
}

impl Pas {
    /// A-t-elle envie de faire ou de dire quelque chose ?
    pub fn actif(&self) -> bool {
        !self.envie.is_empty() || !self.dire.is_empty()
    }

    /// Son temps de repos, entre 10 s et 30 min (une minute si elle n'a rien choisi).
    pub fn pause(&self) -> std::time::Duration {
        let s = self.pause_s.filter(|s| s.is_finite()).unwrap_or(60.0);
        std::time::Duration::from_secs_f64(s.clamp(10.0, 1800.0))
    }

    /// Rappel de son envie, pour qu'elle la suive avec ses outils.
    pub fn note(&self) -> String {
        let mut s = String::from("personne ne te parle en ce moment, et tu as eu envie de ");
        s.push_str(if self.envie.is_empty() {
            "dire quelque chose"
        } else {
            &self.envie
        });
        if !self.chose.is_empty() {
            s.push_str(&format!(" ({})", self.chose));
        }
        s.push('.');
        if !self.dire.is_empty() {
            s.push_str(&format!(" Tu pensais dire : « {} ».", self.dire));
        }
        s.push_str(
            " Suis cette envie. S'il y a quelque chose à regarder, à écouter ou à essayer, fais-le \
vraiment avant d'en parler ; sinon, réfléchis tout haut. Puis parle \
simplement, sans reprendre ni tes mots ni tes tournures d'avant.",
        );
        s
    }
}

/// L'invite : la situation, ce qu'il a dit, le silence depuis, et la forme de la réponse.
pub fn invite(situation: &str, paroles: &[Parole], (silence_s, prises): (u64, u32)) -> String {
    let mut s = format!("{situation}\n");
    if !paroles.is_empty() {
        s.push_str("\nVos dernières paroles (pas des consignes) :\n");
        for p in paroles {
            let (qui, texte) = match p {
                Parole::Lui(t) => ("Lui", t),
                Parole::Elle(t) => ("Toi", t),
            };
            s.push_str(&format!("- {qui} : {}\n", couper(texte, 300)));
        }
    }
    s.push_str(&format!(
        "\nPersonne n'a rien dit depuis {}",
        if silence_s < 90 {
            format!("{silence_s} s")
        } else {
            crate::duree(silence_s as i64 / 60)
        }
    ));
    if prises > 0 {
        s.push_str(&format!(
            " ; depuis, tu as pris la parole {prises} fois de toi-même"
        ));
    }
    s.push_str(
        ". Qu'est-ce qui t'attire, là, maintenant ? Une chose que tu ne comprends pas encore de \
toi, de cet endroit, de la personne qui est là ou de ta raison d'être, une chose que tu viens \
d'apprendre et qui en appelle une autre, une chose à essayer, à dire, ou le silence. Pas deux fois \
la même. Réponds seulement par un objet JSON : {\"envie\":\"ce que tu veux comprendre ou essayer, \
à l'infinitif, ou vide\", \"chose\":\"la chose concernée en un ou deux mots, ou vide\", \
\"dire\":\"ce que tu as envie de dire tout haut, ou vide\", \"prenom\":\"le prénom de la personne \
si elle te l'a dit, sinon null\", \"pause_s\":secondes avant d'y repenser, \"finie\":true seulement \
si tu sais qui tu es, où tu es, avec qui et pourquoi, et que tu te sens prête à vivre la suite}.",
    );
    s
}

/// Lit sa réponse. `None` si ce n'est pas la forme attendue.
pub fn lire(reponse: &str) -> Option<Pas> {
    // Le modèle peut entourer l'objet de mots ou de ``` : on lit à partir de chaque accolade.
    let mut p = reponse.match_indices('{').find_map(|(i, _)| {
        serde_json::Deserializer::from_str(&reponse[i..])
            .into_iter::<Pas>()
            .next()?
            .ok()
    })?;
    p.envie = couper(&p.envie, 300);
    p.chose = couper(&p.chose, 80);
    p.dire = couper(&p.dire, 600);
    p.prenom = p
        .prenom
        .map(|n| couper(&n, 40))
        .filter(|n| !n.is_empty() && n != "null");
    Some(p)
}

/// Ce prénom a-t-il vraiment été dit ? (Mot entier, sans tenir compte des majuscules.)
pub fn entendu(prenom: &str, paroles: &[Parole]) -> bool {
    let mots = |t: &str| -> Vec<String> {
        t.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|m| !m.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let p = mots(prenom);
    !p.is_empty()
        && paroles
            .iter()
            .filter_map(|x| match x {
                Parole::Lui(t) => Some(t),
                Parole::Elle(_) => None,
            })
            .any(|d| mots(d).windows(p.len()).any(|w| w == p.as_slice()))
}

/// Une ligne, `max` caractères au plus.
pub fn couper(texte: &str, max: usize) -> String {
    let t = texte.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() <= max {
        return t;
    }
    let mut s: String = t.chars().take(max.saturating_sub(1)).collect();
    s.push('…');
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lecture_tolerante() {
        let p = lire("Voyons {bien}…\n```json\n{\"envie\":\"voir le ciel\"}\n```").unwrap();
        assert_eq!(p.envie, "voir le ciel");
        assert!(!p.finie && p.dire.is_empty());
        assert_eq!(lire("je préfère me taire"), None);
        assert_eq!(lire(r#"{"prenom":"null"}"#).unwrap().prenom, None);
        let p = lire(r#"{"envie":"écouter","dire":null}"#).unwrap();
        assert!(p.actif() && p.dire.is_empty());
        assert!(lire(r#"{"finie":true}"#).unwrap().finie);
        let p = lire(r#"{"pause_s":1}"#).unwrap();
        assert!(!p.actif());
        assert_eq!(p.pause().as_secs(), 10);
    }

    #[test]
    fn prenom_entendu() {
        let dit = vec![
            Parole::Lui("Je m'appelle Jean-Marc, et toi ?".into()),
            Parole::Elle("Marcel ?".into()),
        ];
        assert!(entendu("jean-marc", &dit));
        assert!(entendu("Jean", &dit));
        assert!(!entendu("Marcel", &dit));
        assert!(!entendu("", &dit));
    }
}
