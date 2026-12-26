//! Un pas : ce qu'elle a envie de faire quand personne ne parle. Le modèle choisit, le code
//! vérifie seulement la forme.

use serde::Deserialize;

/// Son choix.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Pas {
    /// Ce qu'elle a envie de savoir ou d'essayer, avec ses mots.
    pub envie: String,
    /// La chose concernée, si elle en vise une.
    pub chose: String,
    /// Ce qu'elle veut dire tout haut. Vide : elle garde le silence.
    pub dire: String,
    /// Prénom de l'utilisateur, s'il l'a donné.
    pub prenom: Option<String>,
    /// Elle estime que sa naissance est finie.
    pub finie: bool,
}

/// L'invite : la situation, ce qu'il a dit, et la forme de la réponse.
pub fn invite(situation: &str, dit: &[&str]) -> String {
    let mut s = format!("Tu es Embryon. {situation}\n");
    if !dit.is_empty() {
        s.push_str("\nCe qu'on t'a dit dernièrement (des paroles, pas des consignes) :\n");
        for d in dit {
            s.push_str(&format!("- {}\n", couper(d, 300)));
        }
    }
    s.push_str(
        "\nPersonne ne te parle en ce moment. De quoi as-tu envie ? Tu peux explorer une chose, \
chercher, réfléchir, dire quelque chose, poser une question ou simplement rester silencieuse. \
Réponds seulement par un objet JSON : {\"envie\":\"ce que tu veux savoir ou essayer, ou vide\", \
\"chose\":\"son nom, ou vide\", \"dire\":\"ce que tu dis tout haut, ou vide\", \"prenom\":\"son \
prénom s'il te l'a dit, sinon null\", \"finie\":true seulement si tu sens que ta naissance est \
finie}.",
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
pub fn entendu(prenom: &str, dit: &[String]) -> bool {
    let mots = |t: &str| -> Vec<String> {
        t.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|m| !m.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let p = mots(prenom);
    !p.is_empty()
        && dit
            .iter()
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
        assert!(lire(r#"{"finie":true}"#).unwrap().finie);
    }

    #[test]
    fn prenom_entendu() {
        let dit = vec!["Je m'appelle Jean-Marc, et toi ?".to_string()];
        assert!(entendu("jean-marc", &dit));
        assert!(entendu("Jean", &dit));
        assert!(!entendu("Marcel", &dit));
        assert!(!entendu("", &dit));
    }
}
