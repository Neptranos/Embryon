//! L'état d'esprit : ce qu'Embryon a choisi de prendre en compte, pourquoi, et ce que ça change.
//!
//! C'est le modèle qui l'écrit, en JSON, après avoir lu le tableau des facteurs, son carnet
//! d'avis et son état précédent. Le code ne fait que vérifier la forme et borner les valeurs :
//! aucune règle du type « s'il pleut, alors… ».

use chrono::{DateTime, Duration, FixedOffset};
use serde::{Deserialize, Serialize};

use crate::facteurs::couper;

/// Durée de validité minimale et maximale d'un état d'esprit (minutes).
pub const DUREE_MIN: i64 = 10;
/// Voir [`DUREE_MIN`].
pub const DUREE_MAX: i64 = 240;
/// Nombre maximal de facteurs retenus.
pub const RETENUS_MAX: usize = 6;
/// Nombre maximal d'envies.
pub const ENVIES_MAX: usize = 3;

/// Un facteur retenu et son poids (0 à 1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Retenu {
    /// Nom de la source (`meteo`, `humeur`, `nuit`…), ou ce qu'elle veut.
    pub nom: String,
    /// Importance qu'elle lui donne.
    #[serde(default = "un")]
    pub poids: f32,
}

fn un() -> f32 {
    1.0
}

/// Humeur de fond demandée à l'avatar (le point de repos de la boule).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Fond {
    /// -1 (sombre) à 1 (joyeuse).
    pub valence: f32,
    /// 0 (calme) à 1 (vive).
    pub energie: f32,
}

/// L'état d'esprit choisi.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EtatEsprit {
    /// Quand il a été choisi.
    pub quand: DateTime<FixedOffset>,
    /// Facteurs retenus, du plus au moins important.
    pub retenus: Vec<Retenu>,
    /// Pourquoi, en une ou deux phrases (sert à répondre « pourquoi ? »).
    pub pourquoi: String,
    /// Combien de temps il tient avant d'être revu (minutes).
    pub duree_min: i64,
    /// Ton voulu dans la conversation.
    pub ton: String,
    /// Ce qu'elle a en tête, en une phrase (ligne de contexte de la conversation).
    pub en_tete: String,
    /// Humeur de fond pour l'avatar.
    pub fond: Option<Fond>,
    /// Envies d'initiatives (sans risque ; les actions sensibles passent toujours par une carte).
    pub envies: Vec<String>,
    /// Événement qui a déclenché ce choix, s'il y en a un.
    pub evenement: Option<String>,
}

impl EtatEsprit {
    /// Encore valable à `maintenant` ?
    pub fn valable(&self, maintenant: DateTime<FixedOffset>) -> bool {
        maintenant - self.quand <= Duration::minutes(self.duree_min)
    }

    /// Facteurs retenus, en clair : « météo, humeur ».
    pub fn noms(&self) -> String {
        self.retenus
            .iter()
            .map(|r| r.nom.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// Forme attendue du modèle (tout est facultatif sauf ce qui a un sens par défaut).
#[derive(Debug, Default, Deserialize)]
struct Brut {
    #[serde(default)]
    facteurs: Vec<RetenuBrut>,
    #[serde(default)]
    pourquoi: String,
    #[serde(default)]
    duree_min: Option<f64>,
    #[serde(default)]
    ton: String,
    #[serde(default)]
    en_tete: String,
    #[serde(default)]
    avatar: Option<FondBrut>,
    #[serde(default)]
    envies: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum RetenuBrut {
    Nom(String),
    Pese {
        nom: String,
        #[serde(default)]
        poids: Option<f64>,
    },
}

#[derive(Debug, Deserialize)]
struct FondBrut {
    valence: f64,
    #[serde(alias = "énergie")]
    energie: f64,
}

/// Premier objet JSON équilibré du texte (le modèle peut l'entourer de mots ou de ```).
pub fn objet_json(texte: &str) -> Option<&str> {
    let debut = texte.find('{')?;
    let mut profondeur = 0usize;
    let mut dans_chaine = false;
    let mut echappe = false;
    for (i, c) in texte[debut..].char_indices() {
        if dans_chaine {
            match c {
                _ if echappe => echappe = false,
                '\\' => echappe = true,
                '"' => dans_chaine = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => dans_chaine = true,
            '{' => profondeur += 1,
            '}' => {
                profondeur -= 1;
                if profondeur == 0 {
                    return Some(&texte[debut..debut + i + 1]);
                }
            }
            _ => {}
        }
    }
    None
}

/// Lit la réponse du modèle. `None` si elle n'a pas la forme attendue.
pub fn lire(
    reponse: &str,
    maintenant: DateTime<FixedOffset>,
    evenement: Option<String>,
) -> Option<EtatEsprit> {
    let brut: Brut = serde_json::from_str(objet_json(reponse)?).ok()?;
    let mut retenus: Vec<Retenu> = brut
        .facteurs
        .into_iter()
        .filter_map(|r| {
            let (nom, poids) = match r {
                RetenuBrut::Nom(n) => (n, None),
                RetenuBrut::Pese { nom, poids } => (nom, poids),
            };
            let nom = couper(&nom, 40);
            let poids = poids.unwrap_or(1.0);
            (!nom.is_empty() && poids.is_finite()).then(|| Retenu {
                nom,
                poids: poids.clamp(0.0, 1.0) as f32,
            })
        })
        .collect();
    retenus.sort_by(|a, b| b.poids.total_cmp(&a.poids));
    retenus.truncate(RETENUS_MAX);
    let en_tete = couper(&brut.en_tete, 160);
    let pourquoi = couper(&brut.pourquoi, 300);
    if en_tete.is_empty() && pourquoi.is_empty() {
        return None;
    }
    let fond = brut.avatar.and_then(|f| {
        (f.valence.is_finite() && f.energie.is_finite()).then(|| Fond {
            valence: f.valence.clamp(-1.0, 1.0) as f32,
            energie: f.energie.clamp(0.0, 1.0) as f32,
        })
    });
    let duree_min = brut
        .duree_min
        .filter(|d| d.is_finite())
        .map(|d| d.round() as i64)
        .unwrap_or(30)
        .clamp(DUREE_MIN, DUREE_MAX);
    Some(EtatEsprit {
        quand: maintenant,
        retenus,
        pourquoi,
        duree_min,
        ton: couper(&brut.ton, 60),
        en_tete,
        fond,
        envies: brut
            .envies
            .iter()
            .map(|e| couper(e, 160))
            .filter(|e| !e.is_empty())
            .take(ENVIES_MAX)
            .collect(),
        evenement,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t() -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339("2026-12-26T10:00:00+01:00").unwrap()
    }

    #[test]
    fn lit_une_reponse_entouree() {
        let r = r#"Voilà :
```json
{"facteurs":[{"nom":"humeur","poids":0.4},{"nom":"meteo","poids":0.9},"nuit"],
 "pourquoi":"Il pleut et il a l'air fatigué {un peu}.","duree_min":500,
 "ton":"doux","en_tete":"Je pense à la pluie.","avatar":{"valence":-3,"énergie":0.2},
 "envies":["lui proposer un thé", ""]}
```"#;
        let e = lire(r, t(), Some("météo".into())).unwrap();
        assert_eq!(e.retenus[0].nom, "nuit");
        assert_eq!(e.retenus[1].nom, "meteo");
        assert_eq!(e.duree_min, DUREE_MAX);
        assert_eq!(
            e.fond,
            Some(Fond {
                valence: -1.0,
                energie: 0.2
            })
        );
        assert_eq!(e.envies, vec!["lui proposer un thé"]);
        assert!(e.valable(t() + Duration::minutes(200)));
        assert!(!e.valable(t() + Duration::minutes(241)));
    }

    #[test]
    fn refuse_le_vide() {
        assert!(lire("rien", t(), None).is_none());
        assert!(lire("{\"ton\":\"gai\"}", t(), None).is_none());
        assert!(lire("{\"en_tete\":\"ok\"", t(), None).is_none());
    }
}
