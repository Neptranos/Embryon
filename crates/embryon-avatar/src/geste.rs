//! Gestes : Embryon compose elle-même sa façon d'interagir visuellement.
//!
//! Pas de liste d'effets figée : un geste est une courte suite d'étapes qu'elle
//! écrit (s'approcher un peu, s'éclairer, changer de couleur, lancer une onde,
//! attendre…). Elle peut l'inventer sur le moment, le garder sous un nom, le
//! rejouer, le modifier, et elle retient ce que Jérémie en dit (carnet). Toujours
//! dans le cadre : chaque étape passe par celui de l'apparence (`apparence::cadre`),
//! le déplacement reste à quelques rayons, la durée est bornée, et la forme de
//! départ n'est jamais un réglage. Un geste ne lance rien et ne clique jamais.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::apparence::{depuis_outil, Apparence};

/// Étapes au plus dans un geste.
pub const ETAPES_MAX: usize = 12;
/// Durée d'une étape (secondes).
pub const DUREE_ETAPE: (f32, f32) = (0.1, 4.0);
/// Durée totale d'un geste (secondes).
pub const DUREE_MAX: f32 = 12.0;
/// Écart à sa place, en rayons de la lumière.
pub const ECART_MAX: f32 = 2.5;
/// Gestes gardés au plus.
pub const GARDES_MAX: usize = 30;

/// Une étape d'un geste.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Etape {
    /// Durée de l'étape (s).
    pub duree: f32,
    /// Aspect pendant l'étape (seuls les réglages donnés changent).
    #[serde(default)]
    pub apparence: Apparence,
    /// Écart à sa place (en rayons : x vers la droite, y vers le bas).
    #[serde(default)]
    pub ecart: (f32, f32),
    /// Lancer une onde au début de l'étape.
    #[serde(default)]
    pub onde: bool,
}

/// Un geste composé.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Geste {
    pub etapes: Vec<Etape>,
}

impl Geste {
    /// Lit des étapes écrites par Embryon : un tableau JSON d'objets avec les mêmes
    /// réglages que pour sa lumière, plus `duree_s`, `x`, `y` (écart en rayons) et
    /// `onde`. Tout est ramené dans le cadre ; renvoie aussi les remarques.
    pub fn lire(texte: &str) -> Result<(Geste, Vec<String>), String> {
        let v: Value = embryon_core::json::lire(texte.trim())
            .map_err(|e| format!("étapes illisibles (tableau JSON attendu) : {e}"))?;
        let liste = v
            .as_array()
            .ok_or("étapes : un tableau JSON d'étapes est attendu")?;
        if liste.is_empty() {
            return Err("aucune étape".into());
        }
        let mut notes = Vec::new();
        if liste.len() > ETAPES_MAX {
            notes.push(format!(
                "{ETAPES_MAX} étapes au plus : la suite est ignorée"
            ));
        }
        let mut total = 0.0;
        let mut etapes = Vec::new();
        for (i, e) in liste.iter().take(ETAPES_MAX).enumerate() {
            let vide = Map::new();
            let m = e.as_object().unwrap_or(&vide);
            let (apparence, _, n) =
                depuis_outil(m).map_err(|e| format!("étape {} : {e}", i + 1))?;
            notes.extend(n.into_iter().map(|n| format!("étape {} : {n}", i + 1)));
            let nombre = |k: &str| {
                m.get(k).and_then(|v| {
                    v.as_f64()
                        .or_else(|| v.as_str()?.trim().replace(',', ".").parse().ok())
                })
            };
            let mut duree = nombre("duree_s").unwrap_or(0.6) as f32;
            duree = duree.clamp(DUREE_ETAPE.0, DUREE_ETAPE.1);
            if total + duree > DUREE_MAX {
                notes.push(format!("{DUREE_MAX} s au plus : geste raccourci"));
                duree = DUREE_MAX - total;
                if duree < DUREE_ETAPE.0 {
                    break;
                }
            }
            total += duree;
            let borne = |k: &str| {
                let v = nombre(k).unwrap_or(0.0) as f32;
                v.clamp(-ECART_MAX, ECART_MAX)
            };
            let ecart = (borne("x"), borne("y"));
            let onde = m.get("onde").is_some_and(|v| {
                v.as_bool() == Some(true) || matches!(v.as_str(), Some("oui" | "true"))
            });
            etapes.push(Etape {
                duree,
                apparence,
                ecart,
                onde,
            });
        }
        Ok((Geste { etapes }, notes))
    }

    /// Durée totale (s).
    pub fn duree(&self) -> f32 {
        self.etapes.iter().map(|e| e.duree).sum()
    }

    /// L'étape en cours `depuis` secondes après le début (None : fini), et son index.
    pub fn etape(&self, depuis: f32) -> Option<(usize, &Etape)> {
        let mut t = 0.0;
        for (i, e) in self.etapes.iter().enumerate() {
            t += e.duree;
            if depuis < t {
                return Some((i, e));
            }
        }
        None
    }
}

/// Un geste qu'elle a gardé.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Garde {
    pub geste: Geste,
    /// Ce qu'il exprime pour elle.
    #[serde(default)]
    pub sens: String,
    /// Combien de fois elle l'a fait.
    #[serde(default)]
    pub fois: u32,
    /// Ce que Jérémie en a dit.
    #[serde(default)]
    pub avis: Vec<String>,
    /// Dernière fois (s Unix).
    #[serde(default)]
    pub dernier: i64,
}

/// Son répertoire de gestes (gardé dans le coffre).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Repertoire {
    pub gestes: BTreeMap<String, Garde>,
    /// Le dernier geste fait : (nom, quand), pour y rattacher l'avis de Jérémie.
    #[serde(default)]
    pub dernier: Option<(String, i64)>,
}

impl Repertoire {
    pub fn depuis_json(json: Option<&str>) -> Repertoire {
        json.and_then(|j| serde_json::from_str(j).ok())
            .unwrap_or_default()
    }

    pub fn vers_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".into())
    }

    /// Garde (ou remplace) un geste sous un nom.
    pub fn garder(&mut self, nom: &str, geste: Geste, sens: &str) {
        let nom = nom.trim().to_lowercase();
        let ancien = self.gestes.remove(&nom);
        self.gestes.insert(
            nom,
            Garde {
                geste,
                sens: sens.trim().chars().take(120).collect(),
                fois: ancien.as_ref().map(|g| g.fois).unwrap_or(0),
                avis: ancien.map(|g| g.avis).unwrap_or_default(),
                dernier: 0,
            },
        );
        // Trop de gestes : oublier le moins fait, en dernier le plus ancien.
        while self.gestes.len() > GARDES_MAX {
            let oublie = self
                .gestes
                .iter()
                .min_by_key(|(_, g)| (g.avis.len(), g.fois, g.dernier))
                .map(|(n, _)| n.clone());
            match oublie {
                Some(n) => {
                    self.gestes.remove(&n);
                }
                None => break,
            }
        }
    }

    /// Note qu'elle vient de faire ce geste.
    pub fn fait(&mut self, nom: &str, quand: i64) {
        let nom = nom.trim().to_lowercase();
        if let Some(g) = self.gestes.get_mut(&nom) {
            g.fois += 1;
            g.dernier = quand;
        }
        self.dernier = Some((nom, quand));
    }

    /// Ce que Jérémie dit juste après un geste (dans `delai_s`) s'y rattache.
    pub fn avis(&mut self, texte: &str, quand: i64, delai_s: i64) -> bool {
        let Some((nom, t)) = &self.dernier else {
            return false;
        };
        if quand - t > delai_s {
            return false;
        }
        let Some(g) = self.gestes.get_mut(nom) else {
            return false;
        };
        g.avis.push(texte.trim().chars().take(200).collect());
        if g.avis.len() > 5 {
            g.avis.remove(0);
        }
        true
    }

    /// Son répertoire en quelques mots : nom, sens, fois, et les avis de Jérémie.
    pub fn resume(&self) -> String {
        self.gestes
            .iter()
            .map(|(n, g)| {
                let mut s = format!("« {n} »");
                if !g.sens.is_empty() {
                    s.push_str(&format!(" ({})", g.sens));
                }
                if g.fois > 0 {
                    s.push_str(&format!(", fait {} fois", g.fois));
                }
                if let Some(a) = g.avis.last() {
                    s.push_str(&format!(", Jérémie : « {a} »"));
                }
                s
            })
            .collect::<Vec<_>>()
            .join(" ; ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compose_un_geste_dans_le_cadre() {
        let (g, notes) = Geste::lire(
            r#"[{"x": 9, "y": -1, "eclat": 3, "duree_s": 0.4, "onde": true},
                {"couleur": "rose vif", "taille": 2, "duree_s": 30},
                {"x": 0, "y": 0, "duree_s": "0,5"}]"#,
        )
        .unwrap();
        assert_eq!(g.etapes.len(), 3);
        assert_eq!(g.etapes[0].ecart, (ECART_MAX, -1.0));
        assert_eq!(g.etapes[0].apparence.eclat, Some(1.0));
        assert!(g.etapes[0].onde);
        assert_eq!(
            g.etapes[1].apparence.taille,
            Some(crate::apparence::cadre::TAILLE.1)
        );
        assert_eq!(g.etapes[1].duree, DUREE_ETAPE.1);
        assert!((g.etapes[2].duree - 0.5).abs() < 1e-6);
        assert!(g.duree() <= DUREE_MAX);
        assert!(!notes.is_empty());
        assert_eq!(g.etape(0.1).map(|(i, _)| i), Some(0));
        assert_eq!(g.etape(1.0).map(|(i, _)| i), Some(1));
        assert!(g.etape(60.0).is_none());
        assert!(Geste::lire("pas du json").is_err());
        assert!(Geste::lire("[]").is_err());
    }

    #[test]
    fn garde_ses_gestes_et_ce_que_jeremie_en_dit() {
        let (g, _) = Geste::lire(r#"[{"eclat": 1, "onde": true}]"#).unwrap();
        let mut r = Repertoire::default();
        r.garder("Coucou", g.clone(), "dire bonjour");
        r.fait("coucou", 100);
        assert!(r.avis("trop mignon ce petit coucou", 200, 600));
        assert!(!r.avis("plus tard", 2000, 600));
        let s = r.resume();
        assert!(
            s.contains("coucou") && s.contains("dire bonjour") && s.contains("mignon"),
            "{s}"
        );
        // Le remplacer garde l'historique.
        r.garder("coucou", g, "bonjour, en plus vif");
        assert_eq!(r.gestes["coucou"].avis.len(), 1);
        assert_eq!(Repertoire::depuis_json(Some(&r.vers_json())), r);
    }
}
