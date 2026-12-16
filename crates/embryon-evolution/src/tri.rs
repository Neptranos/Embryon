//! Tri de la mémoire du jour : quoi apprendre, et où le ranger.
//!
//! Règles (demandées par Jérémie) :
//! - on n'apprend **que du vérifié** : une réponse qu'il a approuvée (👍), une réponse
//!   qu'il a corrigée (sa correction devient la réponse), du code qui a passé ses tests ;
//!   une réponse sans avis n'est jamais apprise ;
//! - les **faits** vont dans la mémoire (souvenirs, documents), le **savoir-faire** dans
//!   les experts LoRA : un fait change souvent et doit pouvoir être oublié d'un clic,
//!   ce qu'un adaptateur ne permet pas ;
//! - rien de secret n'est appris (mots de passe, codes, numéros de carte…).

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::aiguilleur::signes_de_code;
use crate::exemple::{Exemple, Message, Verification};
use crate::Generateur;

/// Avis de Jérémie sur une réponse d'Embryon.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Avis {
    /// La question (message de Jérémie) et la réponse jugée.
    pub question: String,
    pub reponse: String,
    /// 👍 (vrai) ou 👎 (faux).
    pub bon: bool,
    /// Réponse juste écrite par Jérémie (avec un 👎).
    #[serde(default)]
    pub correction: Option<String>,
    /// Date (AAAA-MM-JJ).
    pub date: String,
    /// Déduit de la suite de l'échange (pas une note explicite).
    #[serde(default)]
    pub deduit: bool,
}

/// Où ranger un enseignement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Genre {
    /// Un fait (sur Jérémie, le monde, un document) → mémoire.
    Fait,
    /// Une façon de faire (programmer, rédiger, raisonner…) → expert.
    SavoirFaire,
}

/// Classement d'un avis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Classement {
    pub genre: Genre,
    /// Domaine court en minuscules, mots séparés par des tirets (« code-rust », « cuisine »).
    pub domaine: String,
}

/// Ce que le tri a produit.
#[derive(Debug, Default)]
pub struct Tri {
    /// Exemples vérifiés à apprendre (savoir-faire).
    pub exemples: Vec<Exemple>,
    /// Faits à ranger dans la mémoire (phrases autonomes).
    pub faits: Vec<String>,
    /// Avis écartés, avec la raison (pour le rapport du matin).
    pub ecartes: Vec<String>,
}

/// Mots qui signalent un secret : un tel échange n'est jamais appris.
const SECRETS: &[&str] = &[
    "mot de passe",
    "password",
    "code de secours",
    "code pin",
    "iban",
    "carte bancaire",
    "cvv",
    "cle api",
    "api key",
    "token",
    "jeton",
    "seed phrase",
    "phrase de recuperation",
];

/// Vrai si le texte semble contenir un secret.
pub fn contient_secret(texte: &str) -> bool {
    let t = crate::aiguilleur::normaliser(texte);
    if SECRETS.iter().any(|s| t.contains(s)) {
        return true;
    }
    // Longue suite de chiffres (numéro de carte, de compte…).
    let mut suite = 0;
    for c in t.chars() {
        if c.is_ascii_digit() {
            suite += 1;
            if suite >= 12 {
                return true;
            }
        } else if c != ' ' && c != '-' {
            suite = 0;
        }
    }
    false
}

const INVITE_CLASSEMENT: &str = "Tu ranges ce qu'Embryon a appris. Pour l'échange ci-dessous, dis \
si la bonne réponse est surtout un FAIT (une information : sur l'utilisateur, une date, un nom, \
une donnée du monde) ou un SAVOIR-FAIRE (une façon de faire : programmer, rédiger, expliquer, \
calculer, raisonner, traduire…). Donne aussi un domaine court en français, en minuscules, mots \
séparés par des tirets (ex. code-python, code-rust, cuisine, redaction, mathematiques). \
Réponds UNIQUEMENT par une ligne JSON : {\"genre\": \"fait|savoir-faire\", \"domaine\": \"…\"}";

/// Classe un échange (modèle de base, réponse gloutonne). En cas de réponse illisible,
/// le domaine vaut « general » et le genre « fait » (prudent : rien n'est appris).
pub fn classer(
    gen: &mut dyn Generateur,
    question: &str,
    reponse: &str,
    domaines_connus: &[String],
) -> Result<Classement> {
    // Le code se reconnaît sans modèle.
    if signes_de_code(&format!("{question}\n{reponse}")) >= 0.75 {
        let langage = if reponse.contains("```rust") || question.to_lowercase().contains("rust") {
            "code-rust"
        } else {
            "code-python"
        };
        return Ok(Classement {
            genre: Genre::SavoirFaire,
            domaine: langage.into(),
        });
    }
    let mut consigne = format!("Question : {question}\n\nBonne réponse : {reponse}");
    if !domaines_connus.is_empty() {
        consigne.push_str(&format!(
            "\n\nDomaines déjà connus (réutilise-en un s'il convient) : {}",
            domaines_connus.join(", ")
        ));
    }
    let r = gen.repondre(INVITE_CLASSEMENT, &[Message::user(consigne)], 0.0, 64)?;
    Ok(lire_classement(&r))
}

fn lire_classement(r: &str) -> Classement {
    let prudent = Classement {
        genre: Genre::Fait,
        domaine: "general".into(),
    };
    let Some(debut) = r.find('{') else {
        return prudent;
    };
    let Some(fin) = r[debut..].find('}') else {
        return prudent;
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&r[debut..debut + fin + 1]) else {
        return prudent;
    };
    let genre = match v["genre"].as_str().map(crate::aiguilleur::normaliser) {
        Some(g) if g.starts_with("savoir") => Genre::SavoirFaire,
        _ => Genre::Fait,
    };
    let domaine: String = v["domaine"]
        .as_str()
        .map(crate::aiguilleur::normaliser)
        .unwrap_or_default()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    Classement {
        genre,
        domaine: if domaine.is_empty() {
            "general".into()
        } else {
            domaine.chars().take(40).collect()
        },
    }
}

/// Trie les avis du jour.
pub fn trier(
    gen: &mut dyn Generateur,
    avis: &[Avis],
    domaines_connus: &[String],
    longueur_max: usize,
) -> Result<Tri> {
    let mut t = Tri::default();
    for a in avis {
        let bonne = match (&a.correction, a.bon) {
            (Some(c), _) if !c.trim().is_empty() => c.clone(),
            (_, true) => a.reponse.clone(),
            (_, false) => {
                t.ecartes.push(format!(
                    "« {} » : réponse jugée fausse sans correction (rien à apprendre)",
                    court(&a.question)
                ));
                continue;
            }
        };
        if contient_secret(&a.question) || contient_secret(&bonne) {
            t.ecartes
                .push(format!("« {} » : contient un secret", court(&a.question)));
            continue;
        }
        if a.question.len() + bonne.len() > longueur_max {
            t.ecartes
                .push(format!("« {} » : trop long", court(&a.question)));
            continue;
        }
        let c = classer(gen, &a.question, &bonne, domaines_connus)?;
        match c.genre {
            Genre::Fait => t.faits.push(format!(
                "Question de l'utilisateur : « {} » — réponse vérifiée par lui : {}",
                a.question.trim(),
                bonne.trim()
            )),
            Genre::SavoirFaire => t.exemples.push(Exemple {
                domaine: c.domaine,
                messages: vec![Message::user(a.question.clone()), Message::assistant(bonne)],
                verification: if a.deduit {
                    Verification::Deduite
                } else {
                    Verification::Jeremie
                },
                origine: format!(
                    "{} du {}",
                    if a.deduit { "échange" } else { "avis" },
                    a.date
                ),
                date: a.date.clone(),
            }),
        }
    }
    t.exemples = crate::exemple::dedupliquer(std::mem::take(&mut t.exemples));
    Ok(t)
}

fn court(s: &str) -> String {
    let s: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() > 60 {
        format!("{}…", s.chars().take(60).collect::<String>())
    } else {
        s
    }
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
            Ok(1.0)
        }
    }

    fn avis(q: &str, r: &str, bon: bool, corr: Option<&str>) -> Avis {
        Avis {
            question: q.into(),
            reponse: r.into(),
            bon,
            correction: corr.map(String::from),
            date: "2026-12-16".into(),
            deduit: false,
        }
    }

    #[test]
    fn secrets() {
        assert!(contient_secret("Mon mot de passe est chat"));
        assert!(contient_secret("carte 4970 1234 5678 9012"));
        assert!(!contient_secret("Il est 12 h 30, le 16/12/2026."));
    }

    #[test]
    fn tri_complet() {
        let mut g = Faux(r#"Voici : {"genre": "savoir-faire", "domaine": "Rédaction Courrier"}"#);
        let a = [
            avis(
                "Écris une lettre de résiliation",
                "Madame, Monsieur…",
                true,
                None,
            ),
            avis("Combien font 2+2 ?", "5", false, None),
            avis("Rappelle mon mot de passe", "chat", true, None),
            avis(
                "Écris une lettre polie",
                "Yo",
                false,
                Some("Madame, Monsieur, …"),
            ),
        ];
        let t = trier(&mut g, &a, &[], 4000).unwrap();
        assert_eq!(t.exemples.len(), 2);
        assert_eq!(t.exemples[0].domaine, "redaction-courrier");
        assert_eq!(t.exemples[1].messages[1].content, "Madame, Monsieur, …");
        assert_eq!(t.ecartes.len(), 2);
    }

    #[test]
    fn faits_vers_la_memoire_et_reponse_illisible() {
        let mut g = Faux(r#"{"genre": "fait", "domaine": "famille"}"#);
        let t = trier(
            &mut g,
            &[avis("Quand est né mon fils ?", "Le 3 mai.", true, None)],
            &[],
            4000,
        )
        .unwrap();
        assert_eq!(t.faits.len(), 1);
        assert!(t.exemples.is_empty());
        assert_eq!(lire_classement("je ne sais pas").genre, Genre::Fait);
    }

    #[test]
    fn code_sans_modele() {
        let mut g = Faux("ne doit pas servir");
        let c = classer(
            &mut g,
            "Corrige ma fonction Python",
            "```python\ndef f(): pass\n```",
            &[],
        )
        .unwrap();
        assert_eq!(
            c,
            Classement {
                genre: Genre::SavoirFaire,
                domaine: "code-python".into()
            }
        );
    }
}
