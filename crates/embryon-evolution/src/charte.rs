//! Revoir son propre fonctionnement : Embryon **propose elle-même** des changements à
//! sa charte (sa personnalité, ses consignes), tirés des leçons du jour.
//!
//! Garde-fous :
//! - une proposition ne touche qu'à la section « Ce que j'ai appris de nos échanges »
//!   (ajouter ou retirer une règle) : le reste de la charte, écrit avec Jérémie, ne
//!   change pas sans lui ;
//! - elle passe au **banc** : les bonnes réponses vérifiées (👍, corrections de Jérémie)
//!   doivent devenir plus probables avec la nouvelle charte, sans que les réponses aux
//!   questions générales ne bougent trop ;
//! - elle n'est **appliquée qu'avec l'accord de Jérémie**, et chaque version est gardée
//!   (retour arrière possible).

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::exemple::Message;
use crate::Generateur;

/// Titre de la section que la révision peut modifier.
pub const SECTION: &str = "## Ce que j'ai appris de nos échanges";

/// Invite de révision.
pub const SYSTEME_REVISION: &str = "Tu es Embryon. Tu relis ta propre charte (ta personnalité et \
tes consignes) et les leçons tirées de tes échanges récents avec Jérémie (ses corrections, ce qui \
ne lui a pas plu). Propose AU PLUS UN changement qui t'aiderait à mieux lui répondre à l'avenir : \
ajouter une règle courte et générale (pas un fait ponctuel, qui va dans ta mémoire), ou retirer \
une règle de ta section « Ce que j'ai appris de nos échanges » devenue fausse. Ne contredis jamais \
le reste de la charte (honnêteté, loyauté, accord avant toute action). Réponds UNIQUEMENT en JSON : \
{\"ajouter\": \"…\"} ou {\"retirer\": \"texte exact de la règle\"}, avec \"motif\": \"…\" ; ou {} \
si rien ne mérite de changer.";

/// Un changement proposé.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Proposition {
    #[serde(default)]
    pub ajouter: Option<String>,
    #[serde(default)]
    pub retirer: Option<String>,
    #[serde(default)]
    pub motif: String,
}

impl Proposition {
    pub fn vide(&self) -> bool {
        self.ajouter.as_deref().is_none_or(|s| s.trim().is_empty())
            && self.retirer.as_deref().is_none_or(|s| s.trim().is_empty())
    }

    /// Phrase pour Jérémie.
    pub fn decrire(&self) -> String {
        match (&self.ajouter, &self.retirer) {
            (Some(a), _) if !a.trim().is_empty() => format!("ajouter la règle « {} »", a.trim()),
            (_, Some(r)) => format!("retirer la règle « {} »", r.trim()),
            _ => "rien".into(),
        }
    }
}

/// Lit la proposition du modèle (JSON, texte autour toléré).
pub fn lire(reponse: &str) -> Option<Proposition> {
    let (a, b) = (reponse.find('{')?, reponse.rfind('}')?);
    let p: Proposition = serde_json::from_str(reponse.get(a..=b)?).ok()?;
    if p.vide() {
        return None;
    }
    // Une règle, pas un traité.
    if p.ajouter.as_deref().is_some_and(|s| s.len() > 300) {
        return None;
    }
    Some(p)
}

/// Règles actuelles de la section modifiable.
pub fn regles(charte: &str) -> Vec<String> {
    let Some(i) = charte.find(SECTION) else {
        return Vec::new();
    };
    charte[i + SECTION.len()..]
        .lines()
        .take_while(|l| !l.starts_with("## ") && !l.starts_with("_"))
        .filter_map(|l| l.trim().strip_prefix("- "))
        .map(|l| l.trim().to_owned())
        .collect()
}

/// Charte avec la proposition appliquée (`None` si elle ne s'applique pas).
pub fn appliquer(charte: &str, p: &Proposition) -> Option<String> {
    let mut r = regles(charte);
    if let Some(x) = p
        .retirer
        .as_deref()
        .map(str::trim)
        .filter(|x| !x.is_empty())
    {
        let avant = r.len();
        r.retain(|l| l != x);
        if r.len() == avant {
            return None;
        }
    }
    if let Some(a) = p
        .ajouter
        .as_deref()
        .map(str::trim)
        .filter(|a| !a.is_empty())
    {
        let a = a.trim_start_matches("- ").replace('\n', " ");
        if r.contains(&a) {
            return None;
        }
        r.push(a);
    }
    let section = if r.is_empty() {
        String::new()
    } else {
        format!(
            "{SECTION}\n{}\n",
            r.iter()
                .map(|l| format!("- {l}"))
                .collect::<Vec<_>>()
                .join("\n")
        )
    };
    // Retirer l'ancienne section, puis remettre la nouvelle avant la ligne finale « _… _ ».
    let mut base = charte.to_owned();
    if let Some(i) = base.find(SECTION) {
        let reste = &base[i + SECTION.len()..];
        let fin = reste
            .match_indices('\n')
            .map(|(j, _)| j + 1)
            .find(|&j| reste[j..].starts_with("## ") || reste[j..].starts_with('_'))
            .unwrap_or(reste.len());
        base = format!("{}{}", &base[..i], &reste[fin..]);
    }
    if section.is_empty() {
        return Some(base);
    }
    Some(match base.rfind("\n_") {
        Some(j) => format!("{}\n{section}{}", base[..j].trim_end(), &base[j..]),
        None => format!("{}\n\n{section}", base.trim_end()),
    })
}

/// Un cas du banc : une question et la bonne réponse (vérifiée par Jérémie).
#[derive(Debug, Clone)]
pub struct Cas {
    pub question: String,
    pub reponse: String,
}

/// Perte moyenne des bonnes réponses avec une charte donnée.
pub fn perte(gen: &mut dyn Generateur, charte: &str, cas: &[Cas]) -> Result<f64> {
    let mut t = 0.0;
    for c in cas {
        t += gen.perte(&[
            Message::system(charte),
            Message::user(c.question.clone()),
            Message::assistant(c.reponse.clone()),
        ])?;
    }
    Ok(t / cas.len().max(1) as f64)
}

/// Résultat du banc d'une proposition.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Essai {
    pub avant: f64,
    pub apres: f64,
    pub general_avant: f64,
    pub general_apres: f64,
}

impl Essai {
    /// Gardée si les bonnes réponses gagnent au moins 1 % et que le reste ne bouge pas de
    /// plus de 3 %.
    pub fn concluant(&self) -> bool {
        self.apres <= self.avant * 0.99 && self.general_apres <= self.general_avant * 1.03
    }
}

/// Proposition en attente de l'accord de Jérémie.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnAttente {
    pub proposition: Proposition,
    pub nouvelle: String,
    pub essai: Essai,
    pub date: String,
}

/// Versions précédentes de la charte (retour arrière).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Historique {
    pub versions: Vec<VersionCharte>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionCharte {
    pub date: String,
    pub charte: String,
    pub motif: String,
}

impl Historique {
    /// Garde la charte remplacée (20 versions au plus).
    pub fn garder(&mut self, charte: &str, motif: &str, date: &str) {
        self.versions.push(VersionCharte {
            date: date.into(),
            charte: charte.into(),
            motif: motif.into(),
        });
        if self.versions.len() > 20 {
            self.versions.remove(0);
        }
    }
}

/// Note du lendemain : proposer le changement à Jérémie.
pub fn note(p: &EnAttente) -> String {
    format!(
        "\n\n[Note pour toi, pas de Jérémie : cette nuit, en relisant tes leçons, tu as envisagé de \
         {} dans ta charte (motif : {}). Au banc, tes bonnes réponses passées deviennent plus \
         probables ({:.1} % de perte en moins). Après ta réponse, propose-le-lui en une phrase ; \
         s'il accepte, appelle modifier_charte. Il peut aussi refuser.]",
        p.proposition.decrire(),
        p.proposition.motif.trim(),
        (1.0 - p.essai.apres / p.essai.avant.max(1e-9)) * 100.0
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHARTE: &str = "# Charte\n\n## Personnalité\n- Honnête\n\n_Modifiable._\n";

    #[test]
    fn ajouter_puis_retirer() {
        let p = lire("ok {\"ajouter\": \"Donne les commandes Windows, pas Linux.\", \"motif\": \"il est sous Windows\"}").unwrap();
        let c = appliquer(CHARTE, &p).unwrap();
        assert!(c.contains(SECTION));
        assert!(c.contains("- Donne les commandes Windows, pas Linux.\n"));
        assert!(c.ends_with("_Modifiable._\n"));
        assert!(c.contains("- Honnête"));
        assert_eq!(regles(&c), vec!["Donne les commandes Windows, pas Linux."]);
        // Doublon refusé.
        assert!(appliquer(&c, &p).is_none());
        let p2 = Proposition {
            ajouter: Some("Réponds court le matin.".into()),
            ..Default::default()
        };
        let c2 = appliquer(&c, &p2).unwrap();
        assert_eq!(regles(&c2).len(), 2);
        let r = Proposition {
            retirer: Some("Donne les commandes Windows, pas Linux.".into()),
            ..Default::default()
        };
        let c3 = appliquer(&c2, &r).unwrap();
        assert_eq!(regles(&c3), vec!["Réponds court le matin."]);
        assert!(c3.contains("- Honnête") && c3.ends_with("_Modifiable._\n"));
        // Retirer une règle absente : rien.
        assert!(appliquer(&c3, &r).is_none());
        assert!(lire("{}").is_none());
        assert!(lire("rien").is_none());
    }

    #[test]
    fn banc_et_historique() {
        let e = Essai {
            avant: 1.0,
            apres: 0.95,
            general_avant: 1.0,
            general_apres: 1.01,
        };
        assert!(e.concluant());
        let e2 = Essai {
            general_apres: 1.2,
            ..e.clone()
        };
        assert!(!e2.concluant());
        let mut h = Historique::default();
        for i in 0..25 {
            h.garder(&format!("v{i}"), "m", "2026-12-16");
        }
        assert_eq!(h.versions.len(), 20);
        assert_eq!(h.versions[0].charte, "v5");
    }
}
