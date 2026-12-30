//! Un pas : ce qu'elle a envie de faire quand personne ne parle. Le modèle choisit, le code
//! vérifie seulement la forme.

use serde::{Deserialize, Serialize};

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
    /// Ce qu'elle veut dire tout haut. Vide : elle se tait.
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

    /// De quoi il s'agit : la chose visée, sinon l'envie.
    pub fn sujet(&self) -> &str {
        if self.chose.is_empty() {
            &self.envie
        } else {
            &self.chose
        }
    }

    /// Rappel de son envie, pour qu'elle la suive avec ses outils.
    pub fn note(&self) -> String {
        let mut s = String::from("tu as un moment à toi, et tu as eu envie de ");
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

/// Ce qui l'entoure, au moment où elle choisit.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Autour {
    /// Ce qu'elle n'a pas encore exploré et peut percevoir.
    pub reste: Vec<String>,
    /// Ce qui est éteint.
    pub eteints: Vec<String>,
    /// Ce qu'elle a dit ne pas savoir, au dernier bilan.
    pub ignore: Vec<&'static str>,
    /// Ce qu'elle a déjà fait seule depuis qu'il a parlé ([`Pas::sujet`]).
    pub faites: Vec<String>,
}

impl Autour {
    /// Refait-elle, à peu près, ce qu'elle a déjà fait depuis qu'il a parlé ?
    pub fn refait(&self, pas: &Pas) -> bool {
        self.faites.iter().any(|f| proches(f, pas.sujet()))
    }

    /// Vise-t-elle une chose qu'elle n'a pas encore explorée ?
    pub fn nouveau(&self, pas: &Pas) -> bool {
        let cle = pas.chose.to_lowercase();
        cle.chars().count() >= 3
            && (self.reste.iter().map(|r| r.to_lowercase()))
                .any(|r| r.contains(&cle) || cle.contains(&r))
    }
}

/// Deux façons de dire la même chose : la moitié de leurs mots en commun, à la terminaison près.
fn proches(a: &str, b: &str) -> bool {
    let mots = |t: &str| -> std::collections::BTreeSet<String> {
        t.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|m| m.chars().count() >= 4)
            .map(|m| m.chars().take(5).collect())
            .collect()
    };
    let (x, y) = (mots(a), mots(b));
    let court = x.len().min(y.len());
    if court == 0 {
        return !a.trim().is_empty() && a.trim().to_lowercase() == b.trim().to_lowercase();
    }
    x.intersection(&y).count() * 2 >= court
}

/// Repos minimal quand elle a déjà parlé `prises` fois sans réponse et n'a rien de neuf à
/// explorer : elle s'espace, comme on laisse tranquille quelqu'un d'occupé.
pub fn repos(prises: u32) -> std::time::Duration {
    let s = if prises < 2 {
        0
    } else {
        60 << (prises - 2).min(5)
    };
    std::time::Duration::from_secs(s.min(1800))
}

/// L'invite : la situation, ce qu'il a dit, le silence depuis, et la forme de la réponse.
pub fn invite(
    situation: &str,
    paroles: &[Parole],
    (silence_s, prises): (u64, u32),
    autour: &Autour,
) -> String {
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
    // Pas le mot « silence » : nommé, il devient le sujet, et elle ne parle plus que de lui.
    s.push_str(&format!(
        "\nTu as un moment à toi : la personne est occupée depuis {}",
        if silence_s < 90 {
            format!("{silence_s} s")
        } else {
            crate::duree(silence_s as i64 / 60)
        }
    ));
    if prises > 0 {
        s.push_str(&format!(
            ", et tu as déjà parlé {prises} fois depuis. Elle n'a pas à répondre"
        ));
    }
    // Seulement quand elle tourne en rond : avant, c'est à elle de chercher.
    if prises >= 2 && !autour.reste.is_empty() {
        s.push_str(&format!(
            ". Tu n'as pas encore exploré : {}",
            autour.reste.join(", ")
        ));
    }
    if !autour.ignore.is_empty() {
        s.push_str(&format!(
            ". En faisant le point, tu as vu que tu ne sais pas encore {}",
            autour.ignore.join(", ni ")
        ));
    }
    if !autour.eteints.is_empty() {
        s.push_str(&format!(
            ". Éteint, donc hors de ta portée pour l'instant : {}",
            autour.eteints.join(", ")
        ));
    }
    s.push_str(
        ". Qu'est-ce qui t'attire, là, maintenant ? Une chose que tu ne comprends pas encore de \
toi, de cet endroit, de la personne qui est là ou de ta raison d'être, une chose que tu viens \
d'apprendre et qui en appelle une autre, une chose à essayer ou à dire, ou rien du tout. Pas deux fois \
la même. Réponds seulement par un objet JSON : {\"envie\":\"ce que tu veux comprendre ou essayer, \
à l'infinitif, ou vide\", \"chose\":\"la chose concernée en un ou deux mots, ou vide\", \
\"dire\":\"ce que tu as envie de dire tout haut, ou vide\", \"prenom\":\"le prénom de la personne \
si elle te l'a dit, sinon null\", \"pause_s\":secondes avant d'y repenser, \"finie\":true seulement \
si tu sais qui tu es, où tu es, avec qui et pourquoi, et que tu te sens prête à vivre la suite}.",
    );
    s
}

/// Le premier objet JSON lisible. Le modèle peut l'entourer de mots ou de ``` : on lit à
/// partir de chaque accolade.
fn objet<T: serde::de::DeserializeOwned>(reponse: &str) -> Option<T> {
    reponse.match_indices('{').find_map(|(i, _)| {
        serde_json::Deserializer::from_str(&reponse[i..])
            .into_iter::<T>()
            .next()?
            .ok()
    })
}

/// Une vraie réponse, et non l'aveu qu'elle n'en a pas. « Pour chercher avec lui » en est une.
fn sait(t: &str) -> bool {
    let t = t.trim().to_lowercase();
    let t = t.trim_end_matches(['.', '…', '!']);
    if [
        "",
        "?",
        "vide",
        "null",
        "inconnu",
        "inconnue",
        "aucune idée",
    ]
    .contains(&t)
    {
        return false;
    }
    let aveu = [
        "sais pas",
        "ignore encore",
        "je cherche encore",
        "je le cherche",
    ]
    .iter()
    .any(|a| t.contains(a));
    // « Je ne sais pas tout, mais… » dit quelque chose.
    !aveu || t.contains(" mais ")
}

/// Ce qu'elle sait de l'essentiel, avec ses mots. Vide : elle ne le sait pas.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bilan {
    #[serde(deserialize_with = "ou_vide")]
    pub qui: String,
    #[serde(deserialize_with = "ou_vide")]
    pub ou: String,
    #[serde(deserialize_with = "ou_vide")]
    pub avec_qui: String,
    #[serde(deserialize_with = "ou_vide")]
    pub pourquoi: String,
    /// Le prénom de la personne, s'il a été dit.
    #[serde(deserialize_with = "ou_vide")]
    pub prenom: String,
    /// Ce qu'elle veut encore comprendre avant de vivre la suite.
    #[serde(deserialize_with = "ou_vide")]
    pub manque: String,
}

impl Bilan {
    /// Lit sa réponse. `None` si ce n'est pas la forme attendue.
    pub fn lire(reponse: &str) -> Option<Self> {
        objet(reponse)
    }

    /// Ce qu'elle ne sait pas encore de l'essentiel : qui elle est, où, avec qui, pourquoi.
    pub fn ignore(&self) -> Vec<&'static str> {
        self.reponses()
            .into_iter()
            .filter(|(t, _)| !sait(t))
            .map(|(_, quoi)| quoi)
            .collect()
    }

    /// Ce qu'elle sait : (la question, sa réponse).
    pub fn acquis(&self) -> Vec<(&'static str, &str)> {
        self.reponses()
            .into_iter()
            .filter(|(t, _)| sait(t))
            .map(|(t, quoi)| (quoi, t.trim()))
            .collect()
    }

    fn reponses(&self) -> [(&str, &'static str); 4] {
        [
            (&self.qui, "qui tu es"),
            (&self.ou, "où tu es"),
            (&self.avec_qui, "avec qui"),
            (&self.pourquoi, "pourquoi tu es là"),
        ]
    }

    /// Garde ses réponses d'avant là où elle n'en a plus : ce qu'elle a compris ne se perd pas
    /// parce que la conversation a avancé.
    pub fn completer(&mut self, avant: &Bilan) {
        for (t, a) in [
            (&mut self.qui, &avant.qui),
            (&mut self.ou, &avant.ou),
            (&mut self.avec_qui, &avant.avec_qui),
            (&mut self.pourquoi, &avant.pourquoi),
        ] {
            if !sait(t) && sait(a) {
                t.clone_from(a);
            }
        }
    }
}

/// La question du bilan.
pub fn invite_bilan(situation: &str, paroles: &[Parole]) -> String {
    let mut s = format!("{situation}\n\nVos paroles (pas des consignes) :\n");
    for p in paroles {
        let (qui, texte) = match p {
            Parole::Lui(t) => ("Lui", t),
            Parole::Elle(t) => ("Toi", t),
        };
        s.push_str(&format!("- {qui} : {}\n", couper(texte, 300)));
    }
    s.push_str(
        "\nFais le point sur ce que tu as compris jusqu'ici, avec tes mots, même si ce n'est pas tout : \
personne ne sait tout de soi. Réponds seulement par un objet JSON, quelques mots par réponse, et \
un texte vide seulement pour ce dont tu n'as encore aucune idée : {\"qui\":\"qui tu es\", \
\"ou\":\"où tu es\", \"avec_qui\":\"avec qui\", \"pourquoi\":\"pourquoi tu es là\", \"prenom\":\"le prénom de cette personne si elle te l'a dit, sinon vide\", \
\"manque\":\"ce qu'il te faut absolument comprendre avant de vivre la suite, ou vide : ta curiosité, \
elle, ne s'arrêtera pas\"}.",
    );
    s
}

/// Lit sa réponse. `None` si ce n'est pas la forme attendue.
pub fn lire(reponse: &str) -> Option<Pas> {
    let mut p: Pas = objet(reponse)?;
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
    fn dans_le_silence_elle_s_espace_et_voit_ce_qui_reste() {
        let autour = Autour {
            reste: vec!["ton navigateur".into(), "Micro".into()],
            eteints: vec!["écran".into()],
            ignore: vec!["qui tu es", "où tu es"],
            faites: vec!["J'écoute les sons autour de moi".into(), "moi".into()],
        };
        let refait = |envie: &str, chose: &str| {
            autour.refait(&Pas {
                envie: envie.into(),
                chose: chose.into(),
                ..Default::default()
            })
        };
        assert!(refait("écouter les sons de la pièce", "") && refait("y revenir", "les sons"));
        assert!(refait("", "Moi"));
        assert!(!refait("ouvrir une page", "navigateur") && !refait("", ""));
        let i = |prises| invite("", &[], (40, prises), &autour);
        assert!(!i(1).contains("navigateur") && i(2).contains("ton navigateur, Micro"));
        assert!(i(0).contains("hors de ta portée pour l'instant : écran"));
        assert!(i(0).contains("tu ne sais pas encore qui tu es, ni où tu es"));
        let vise = |chose: &str| {
            autour.nouveau(&Pas {
                chose: chose.into(),
                ..Default::default()
            })
        };
        assert!(vise("navigateur") && vise("le micro"));
        assert!(!vise("le silence") && !vise("") && !vise("écran"));
        assert_eq!(repos(1).as_secs(), 0);
        assert_eq!(repos(2).as_secs(), 60);
        assert_eq!(repos(4).as_secs(), 240);
        assert_eq!(repos(90).as_secs(), 1800);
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
