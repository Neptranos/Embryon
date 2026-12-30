//! Son langage sonore : le carnet des sons qu'elle invente, rangé dans le coffre, et ceux
//! qu'elle réserve aux moments où il faut réagir sans attendre le modèle.
//!
//! Aucun son n'est fourni ici : tant qu'elle n'en a pas inventé pour un moment, elle se tait.

use std::collections::BTreeMap;

use embryon_llm::{ParamType, ToolParam, ToolSpec};
use embryon_voice::sons::{self, Creation, Geste};
use serde::{Deserialize, Serialize};

/// Clé du coffre.
pub const CLE: &str = "sons_carnet";
pub const OUTIL: &str = "exprimer_son";
/// Créations gardées : au-delà, les plus anciennes sans réaction partent d'abord.
const CREATIONS_MAX: usize = 80;
/// Créations relues au début d'une conversation.
const RELUES: usize = 8;

/// Moments où un geste part tout seul, et ce qu'ils veulent dire.
pub const MOMENTS: [(&str, &str); 7] = [
    ("reveil", "il t'appelle"),
    ("veille", "tu t'endors"),
    ("reflexion", "tu commences à réfléchir ou à chercher"),
    ("attente", "un travail dure"),
    ("accord", "tu as besoin de son accord dans la fenêtre"),
    ("echec", "tu n'as pas réussi à répondre"),
    ("intervention", "tu veux intervenir pendant qu'il parle"),
];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Carnet {
    pub creations: Vec<Creation>,
    pub reflexes: BTreeMap<String, Geste>,
    /// Une création attend sa réaction.
    #[serde(skip)]
    en_attente: bool,
    /// Déjà relu dans cette conversation.
    #[serde(skip)]
    relu: bool,
}

impl Carnet {
    pub fn lire(json: Option<&str>) -> Self {
        json.and_then(|j| match serde_json::from_str(j) {
            Ok(c) => Some(c),
            Err(e) => {
                tracing::warn!("carnet des sons illisible : {e}");
                None
            }
        })
        .unwrap_or_default()
    }

    /// Range un son qu'elle vient d'inventer ; `moment` : il servira aussi de réflexe.
    pub fn ajouter(
        &mut self,
        intention: &str,
        geste: Geste,
        moment: Option<&str>,
    ) -> anyhow::Result<()> {
        if let Some(m) = moment {
            anyhow::ensure!(
                MOMENTS.iter().any(|(n, _)| *n == m),
                "moment « {m} » inconnu"
            );
            self.reflexes.insert(m.into(), geste.clone());
        }
        self.creations.push(Creation {
            quand: chrono::Local::now().format("%d/%m/%Y %H:%M").to_string(),
            intention: intention.chars().take(200).collect(),
            geste,
            reaction: None,
        });
        while self.creations.len() > CREATIONS_MAX {
            // Ce à quoi il a réagi est ce qui la fait évoluer : gardé plus longtemps.
            let i = self.creations[..CREATIONS_MAX / 2]
                .iter()
                .position(|c| c.reaction.is_none())
                .unwrap_or(0);
            self.creations.remove(i);
        }
        self.en_attente = true;
        Ok(())
    }

    /// Un son gardé, par son empreinte : dans le carnet, ou parmi ceux des moments.
    pub fn retrouver(&self, cle: &str) -> Option<&Geste> {
        let nu = cle.trim().trim_start_matches('#').to_lowercase();
        sons::retrouver(&self.creations, cle).or_else(|| {
            self.reflexes
                .values()
                .find(|g| sons::empreinte(g).trim_start_matches('#') == nu)
        })
    }

    /// Ce que Jérémie dit juste après un son est sa réaction. `true` : à ranger.
    pub fn reaction(&mut self, texte: &str) -> bool {
        if !std::mem::take(&mut self.en_attente) {
            return false;
        }
        let Some(c) = self.creations.last_mut() else {
            return false;
        };
        c.reaction = Some(texte.chars().take(160).collect());
        true
    }

    /// Moments encore sans son.
    fn sans_son(&self) -> Vec<String> {
        MOMENTS
            .iter()
            .filter(|(m, _)| !self.reflexes.contains_key(*m))
            .map(|(m, quoi)| format!("{m} ({quoi})"))
            .collect()
    }

    /// Ses derniers sons et ses moments muets, une fois par conversation.
    pub fn relire(&mut self) -> Option<String> {
        if std::mem::replace(&mut self.relu, true) {
            return None;
        }
        let mut s = if self.creations.is_empty() {
            "Tu n'as encore inventé aucun son : ton langage commence ici.".to_owned()
        } else {
            format!(
                "Tes derniers sons et ses réactions, pour faire évoluer ton langage :\n{}",
                sons::resume(&self.creations, RELUES)
            )
        };
        let vides = self.sans_son();
        if !vides.is_empty() {
            s.push_str(&format!(
                "\nMoments pour lesquels tu n'as pas encore de son : {}.",
                vides.join(", ")
            ));
        }
        Some(s)
    }

    /// Nouvelle conversation : elle devra relire son carnet.
    pub fn oublier_lecture(&mut self) {
        self.relu = false;
    }
}

/// Le geste donné par le modèle : un objet, ou son texte.
pub fn geste(v: Option<&serde_json::Value>) -> anyhow::Result<Geste> {
    let g = match v {
        Some(serde_json::Value::String(s)) => Geste::depuis_json(s)?,
        Some(v) => serde_json::from_value(v.clone())?,
        None => anyhow::bail!("geste manquant"),
    };
    anyhow::ensure!(!g.notes.is_empty(), "un geste a au moins une note");
    Ok(g)
}

pub fn outil() -> ToolSpec {
    ToolSpec::new(
        OUTIL,
        &format!(
            "{} Joué tout de suite. Avec « moment », il est aussi gardé et partira tout seul à \
             ce moment-là, jusqu'à ce que tu en inventes un autre.",
            sons::DESCRIPTION
        ),
        vec![
            ToolParam::required(
                "intention",
                ParamType::String,
                "Ce que tu veux exprimer, en quelques mots",
            ),
            ToolParam::optional("geste", ParamType::String, "Un geste nouveau, en JSON"),
            ToolParam::optional(
                "rejouer",
                ParamType::String,
                "À la place du geste : le # d'un son de ton carnet, rejoué à l'identique",
            ),
            ToolParam {
                choices: MOMENTS.iter().map(|(m, _)| m.to_string()).collect(),
                ..ToolParam::optional(
                    "moment",
                    ParamType::String,
                    "À remplir quand ce son est pour un moment précis (« reveil » : quand \
                     Jérémie t'appelle) ; sinon il n'est joué que maintenant",
                )
            },
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn un_geste() -> Geste {
        geste(Some(
            &json!({"notes": [{"hz": 300, "vers_hz": 500, "duree": 0.2}]}),
        ))
        .unwrap()
    }

    #[test]
    fn le_carnet_retient_les_sons_et_les_reactions() {
        let mut c = Carnet::default();
        assert!(!c.reaction("bonjour"), "aucun son : rien à noter");
        assert!(c.relire().unwrap().contains("aucun son"));
        assert!(c.relire().is_none(), "une fois par conversation");
        c.ajouter("la joie de le revoir", un_geste(), Some("reveil"))
            .unwrap();
        assert!(c.reaction("oh c'est joli"));
        assert!(!c.reaction("et sinon ?"), "une seule réaction par son");
        assert!(c.ajouter("x", un_geste(), Some("n'importe")).is_err());

        let relu = Carnet::lire(Some(&serde_json::to_string(&c).unwrap()));
        assert_eq!(relu.creations, c.creations);
        assert!(relu.reflexes.contains_key("reveil"));
        c.oublier_lecture();
        let r = c.relire().unwrap();
        assert!(r.contains("oh c'est joli") && r.contains("veille (") && !r.contains("reveil ("));
        let cle = sons::empreinte(&un_geste());
        assert!(r.contains(&cle));
        assert_eq!(c.retrouver(&cle), Some(&un_geste()));
        assert!(c.retrouver("#000000").is_none());
        assert!(Carnet::lire(Some("abîmé")).creations.is_empty());
    }

    #[test]
    fn les_sons_sans_reaction_partent_d_abord() {
        let mut c = Carnet::default();
        c.ajouter("aimé", un_geste(), None).unwrap();
        c.reaction("j'aime beaucoup");
        for i in 0..CREATIONS_MAX + 20 {
            c.ajouter(&format!("essai {i}"), un_geste(), None).unwrap();
        }
        assert_eq!(c.creations.len(), CREATIONS_MAX);
        assert_eq!(c.creations[0].intention, "aimé");
    }

    #[test]
    fn un_geste_se_lit_en_objet_ou_en_texte() {
        assert!(geste(Some(&json!("{\"notes\": [{\"hz\": 400}]}"))).is_ok());
        assert!(geste(Some(&json!("la la la"))).is_err());
        assert!(geste(Some(&json!({"notes": []}))).is_err());
        assert!(geste(None).is_err());
    }
}
