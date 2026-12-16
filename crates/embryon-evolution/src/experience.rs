//! Apprendre de **chaque** interaction, même sans note (demande de Jérémie).
//!
//! Une réponse que Jérémie n'a pas notée est jugée d'après **la suite de l'échange** :
//! - il remercie, dit que ça marche, enchaîne sur la suite → plutôt juste ;
//! - il reprend, contredit, repose la question, signale une erreur → plutôt fausse,
//!   et sa reprise contient souvent la bonne réponse.
//!
//! Prudence (on n'apprend que du vérifié) :
//! - une note explicite (👍 / 👎) passe toujours avant cette déduction ;
//! - une réponse ne devient un exemple d'entraînement que si **ses propres mots** le
//!   confirment nettement (signal clair + jugement sûr), ou si la bonne réponse se
//!   trouve dans ce qu'il a écrit ensuite ;
//! - sinon, l'échange laisse seulement une **leçon** dans la mémoire (oubliable d'un clic) ;
//! - pas de suite (fin de conversation) = on ne déduit rien.

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::aiguilleur::normaliser;
use crate::exemple::Message;
use crate::tri::Avis;
use crate::Generateur;

/// Un échange à juger : la question, la réponse, et ce que Jérémie a dit ensuite.
#[derive(Debug, Clone, PartialEq)]
pub struct Echange {
    pub question: String,
    pub reponse: String,
    /// Messages suivants de Jérémie (un ou deux), dans l'ordre.
    pub suite: Vec<String>,
    /// Date (AAAA-MM-JJ).
    pub date: String,
}

/// Ce que la suite laisse penser de la réponse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Juste,
    Faux,
    Inconnu,
}

/// Ce qu'on tire d'un échange.
#[derive(Debug, Clone, PartialEq)]
pub enum Issue {
    /// Devient un avis (comme si Jérémie avait noté), marqué « déduit ».
    Avis(Avis),
    /// Seulement une leçon pour la mémoire.
    Lecon(String),
    /// Rien à retenir.
    Rien,
}

const POSITIFS: &[&str] = &[
    "merci",
    "ca marche",
    "ca fonctionne",
    "parfait",
    "nickel",
    "super",
    "genial",
    "exactement",
    "c'est ca",
    "top",
    "impeccable",
    "bien vu",
    "excellent",
    "c'est juste",
    "c'est bon",
];

const NEGATIFS: &[&str] = &[
    "non ",
    "faux",
    "c'est pas ca",
    "ce n'est pas",
    "erreur",
    "ne marche pas",
    "marche pas",
    "fonctionne pas",
    "tu te trompes",
    "n'importe quoi",
    "incorrect",
    "plante",
    "bug",
    "au contraire",
    "pas du tout",
    "plutot",
    "en fait",
];

/// Signal lu directement dans les mots de Jérémie : +1 positif, -1 négatif, 0 neutre/mêlé.
pub fn signal(suite: &[String]) -> i32 {
    let Some(premier) = suite.first() else {
        return 0;
    };
    let t = format!(" {} ", normaliser(premier));
    let p = POSITIFS.iter().any(|k| t.contains(k));
    let n = NEGATIFS.iter().any(|k| t.contains(k)) || t.trim_start().starts_with("non");
    match (p, n) {
        (true, false) => 1,
        (false, true) => -1,
        _ => 0,
    }
}

/// Part des mots (de 4 lettres et plus) de `a` qu'on retrouve dans `b`.
fn recouvrement(a: &str, b: &str) -> f32 {
    let nb = normaliser(b);
    let mots: Vec<String> = normaliser(a)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|m| m.chars().count() >= 4)
        .map(String::from)
        .collect();
    if mots.is_empty() {
        return 0.0;
    }
    mots.iter().filter(|m| nb.contains(m.as_str())).count() as f32 / mots.len() as f32
}

const INVITE: &str = "Tu relis un échange entre l'utilisateur et toi (Embryon) pour en tirer de \
l'expérience. D'après CE QUE L'UTILISATEUR A DIT ENSUITE seulement, ta réponse était-elle juste ? \
S'il te corrige, recopie la bonne réponse telle qu'il la donne (sans rien inventer). Tire aussi une \
leçon courte et réutilisable (une phrase), ou rien. Réponds UNIQUEMENT par une ligne JSON :\n\
{\"verdict\": \"juste|faux|inconnu\", \"confiance\": 0.0-1.0, \"correction\": \"…\" ou null, \"lecon\": \"…\" ou null}";

#[derive(Deserialize)]
struct Lu {
    verdict: Verdict,
    #[serde(default)]
    confiance: f32,
    #[serde(default)]
    correction: Option<String>,
    #[serde(default)]
    lecon: Option<String>,
}

fn lire(r: &str) -> Option<Lu> {
    let d = r.find('{')?;
    let f = r.rfind('}')?;
    serde_json::from_str(r.get(d..=f)?).ok()
}

/// Seuil de confiance du jugement pour transformer un échange en exemple.
pub const CONFIANCE_MIN: f32 = 0.8;

/// Juge un échange non noté.
pub fn deduire(gen: &mut dyn Generateur, e: &Echange) -> Result<Issue> {
    if e.suite.is_empty() || e.reponse.trim().is_empty() {
        return Ok(Issue::Rien);
    }
    let sig = signal(&e.suite);
    let mut consigne = format!(
        "Question de l'utilisateur :\n{}\n\nTa réponse :\n{}\n\nCe que l'utilisateur a dit ensuite :\n",
        e.question.trim(),
        e.reponse.trim()
    );
    for (i, m) in e.suite.iter().enumerate() {
        consigne.push_str(&format!("{}. {}\n", i + 1, m.trim()));
    }
    let r = gen.repondre(INVITE, &[Message::user(consigne)], 0.0, 256)?;
    let Some(lu) = lire(&r) else {
        return Ok(Issue::Rien);
    };
    let lecon = lu
        .lecon
        .filter(|l| !l.trim().is_empty())
        .map(|l| format!("Leçon tirée d'un échange : {}", l.trim()));
    let sur = lu.confiance >= CONFIANCE_MIN;
    let avis = |bon: bool, correction: Option<String>| Avis {
        question: e.question.clone(),
        reponse: e.reponse.clone(),
        bon,
        correction,
        date: e.date.clone(),
        deduit: true,
    };
    let issue = match lu.verdict {
        // Juste : seulement si Jérémie l'a dit avec ses mots ET que le jugement est sûr.
        Verdict::Juste if sur && sig > 0 => Issue::Avis(avis(true, None)),
        // Faux avec correction : la correction doit venir de ses mots, pas du modèle.
        Verdict::Faux if sur && sig <= 0 => {
            let ecrit: String = e.suite.join("\n");
            match lu.correction.filter(|c| !c.trim().is_empty()) {
                Some(c) if recouvrement(&c, &ecrit) >= 0.7 => Issue::Avis(avis(false, Some(c))),
                _ => lecon.map(Issue::Lecon).unwrap_or(Issue::Rien),
            }
        }
        _ => lecon.map(Issue::Lecon).unwrap_or(Issue::Rien),
    };
    Ok(issue)
}

/// Découpe une suite de messages (rôle, texte) en échanges à juger : chaque réponse
/// d'Embryon avec la question qui la précède et jusqu'à deux messages suivants de
/// l'utilisateur.
pub fn echanges(messages: &[(String, String)], date: &str) -> Vec<Echange> {
    let mut v = Vec::new();
    for (i, (role, texte)) in messages.iter().enumerate() {
        if role != "assistant" || i == 0 || messages[i - 1].0 != "user" {
            continue;
        }
        let suite: Vec<String> = messages[i + 1..]
            .iter()
            .filter(|(r, _)| r == "user")
            .take(2)
            .map(|(_, t)| t.clone())
            .collect();
        v.push(Echange {
            question: messages[i - 1].1.clone(),
            reponse: texte.clone(),
            suite,
            date: date.to_owned(),
        });
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Faux(&'static str);
    impl Generateur for Faux {
        fn repondre(&mut self, _: &str, _: &[Message], _: f32, _: usize) -> Result<String> {
            Ok(self.0.into())
        }
        fn perte(&mut self, _: &[Message]) -> Result<f64> {
            Ok(0.0)
        }
    }

    fn ech(suite: &[&str]) -> Echange {
        Echange {
            question: "Comment inverser une liste en Python ?".into(),
            reponse: "Utilise liste.reverse().".into(),
            suite: suite.iter().map(|s| s.to_string()).collect(),
            date: "2026-12-16".into(),
        }
    }

    #[test]
    fn signaux() {
        assert_eq!(signal(&["Merci, ça marche !".into()]), 1);
        assert_eq!(signal(&["Non, c'est faux.".into()]), -1);
        assert_eq!(signal(&["Et pour un dictionnaire ?".into()]), 0);
        assert_eq!(signal(&[]), 0);
    }

    #[test]
    fn juste_seulement_avec_ses_mots() {
        let mut g = Faux(r#"{"verdict":"juste","confiance":0.9,"correction":null,"lecon":null}"#);
        assert!(
            matches!(deduire(&mut g, &ech(&["Merci, parfait"])).unwrap(), Issue::Avis(a) if a.bon && a.deduit)
        );
        // Le modèle dit « juste » mais Jérémie n'a rien dit de clair : rien.
        assert_eq!(
            deduire(&mut g, &ech(&["Et pour un tuple ?"])).unwrap(),
            Issue::Rien
        );
        // Pas de suite : rien.
        assert_eq!(deduire(&mut g, &ech(&[])).unwrap(), Issue::Rien);
    }

    #[test]
    fn correction_venant_de_jeremie() {
        let mut g = Faux(
            r#"{"verdict":"faux","confiance":0.9,"correction":"liste[::-1] renvoie une copie inversée","lecon":"reverse() modifie la liste en place"}"#,
        );
        let i = deduire(
            &mut g,
            &ech(&["Non, je voulais une copie : liste[::-1] renvoie une copie inversée"]),
        )
        .unwrap();
        assert!(matches!(i, Issue::Avis(a) if !a.bon && a.correction.is_some()));
        // Correction inventée par le modèle (absente des mots de Jérémie) : leçon seulement.
        let i = deduire(&mut g, &ech(&["Non, ce n'est pas ce que je voulais"])).unwrap();
        assert!(matches!(i, Issue::Lecon(l) if l.contains("en place")));
    }

    #[test]
    fn decoupage() {
        let m: Vec<(String, String)> = [
            ("user", "q1"),
            ("assistant", "r1"),
            ("user", "merci"),
            ("assistant", "r2"),
            ("user", "q3"),
            ("assistant", "r3"),
        ]
        .iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
        let e = echanges(&m, "2026-12-16");
        assert_eq!(e.len(), 3);
        assert_eq!(e[0].suite, vec!["merci", "q3"]);
        assert_eq!(e[2].suite.len(), 0);
    }
}
