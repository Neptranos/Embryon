//! Carnet de sa lumière : Embryon apprend à régler son apparence.
//!
//! Pas de table de règles : elle note chaque réglage qu'elle choisit, dans quel
//! contexte (humeur, moment, météo) et pourquoi, puis ce que Jérémie en dit quand il en
//! parle juste après. Ce carnet lui est relu quand elle change sa lumière et quand
//! Jérémie en parle, pour qu'elle s'en serve. Il est gardé dans le coffre chiffré.
//!
//! La forme donnée au départ (une boule aujourd'hui) n'en fait jamais partie : aucun
//! réglage ne la touche, quelle que soit la peau (voir `apparence::cadre`).

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

/// Nombre de réglages gardés.
pub const TAILLE: usize = 40;
/// Délai pendant lequel ce que dit Jérémie de sa lumière se rattache au dernier réglage.
pub const AVIS_S: i64 = 20 * 60;

/// Un réglage qu'elle a essayé.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Essai {
    /// Heure (secondes Unix).
    pub quand: i64,
    /// Le réglage, en clair (« couleur bleu pâle, rayons 1.4 »).
    pub reglage: String,
    /// Pourquoi elle l'a choisi (ce qu'elle a dit).
    #[serde(default)]
    pub pourquoi: String,
    /// Le contexte : humeur, moment, météo.
    #[serde(default)]
    pub contexte: String,
    /// Ce que Jérémie en a dit juste après.
    #[serde(default)]
    pub avis: Option<String>,
}

/// Le carnet.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Carnet {
    pub essais: VecDeque<Essai>,
}

/// Jérémie parle-t-il de sa lumière ?
pub fn parle_de_la_lumiere(texte: &str) -> bool {
    const MOTS: &[&str] = &[
        "lumière",
        "lumiere",
        "avatar",
        "boule",
        "couleur",
        "rayon",
        "auréole",
        "aureole",
        "halo",
        "couronne",
        "éclat",
        "eclat",
        "brille",
        "scintill",
        "étincelle",
        "etincelle",
    ];
    let t = texte.to_lowercase();
    MOTS.iter().any(|m| t.contains(m))
}

impl Carnet {
    /// Lit le carnet gardé (vide s'il est absent ou illisible).
    pub fn depuis_json(json: Option<&str>) -> Carnet {
        json.and_then(|j| serde_json::from_str(j).ok())
            .unwrap_or_default()
    }

    pub fn vers_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".into())
    }

    /// Note un réglage.
    pub fn noter(&mut self, essai: Essai) {
        self.essais.push_back(essai);
        // Ses avis comptent plus que ses essais : on oublie d'abord les essais sans avis.
        while self.essais.len() > TAILLE {
            match self.essais.iter().position(|e| e.avis.is_none()) {
                Some(i) => {
                    self.essais.remove(i);
                }
                None => {
                    self.essais.pop_front();
                }
            }
        }
    }

    /// Ce que Jérémie vient d'écrire : s'il parle de sa lumière peu après un réglage,
    /// c'est son avis sur ce réglage. Renvoie vrai si le carnet a changé.
    pub fn avis(&mut self, texte: &str, maintenant: i64) -> bool {
        if !parle_de_la_lumiere(texte) {
            return false;
        }
        let Some(dernier) = self.essais.back_mut() else {
            return false;
        };
        if maintenant - dernier.quand > AVIS_S {
            return false;
        }
        let extrait: String = texte.trim().chars().take(240).collect();
        dernier.avis = Some(match dernier.avis.take() {
            Some(a) => format!("{a} / {extrait}"),
            None => extrait,
        });
        true
    }

    /// Ce qu'elle a appris, en quelques lignes : d'abord les réglages commentés par
    /// Jérémie (les plus récents), puis ses derniers essais.
    pub fn resume(&self, lignes: usize) -> String {
        let ligne = |e: &Essai| {
            let mut s = format!("« {} »", e.reglage);
            if !e.contexte.is_empty() {
                s.push_str(&format!(" ({})", e.contexte));
            }
            if !e.pourquoi.is_empty() {
                s.push_str(&format!(", pour : {}", e.pourquoi));
            }
            if let Some(a) = &e.avis {
                s.push_str(&format!(" → Jérémie : « {a} »"));
            }
            s
        };
        let mut choisis: Vec<&Essai> = self
            .essais
            .iter()
            .rev()
            .filter(|e| e.avis.is_some())
            .take(lignes)
            .collect();
        for e in self.essais.iter().rev().filter(|e| e.avis.is_none()) {
            if choisis.len() >= lignes {
                break;
            }
            choisis.push(e);
        }
        choisis.sort_by_key(|e| e.quand);
        choisis
            .into_iter()
            .map(ligne)
            .collect::<Vec<_>>()
            .join(" ; ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn essai(quand: i64, reglage: &str) -> Essai {
        Essai {
            quand,
            reglage: reglage.into(),
            pourquoi: "contente".into(),
            contexte: "soir, pluie".into(),
            avis: None,
        }
    }

    #[test]
    fn retient_l_avis_de_jeremie_et_le_relit() {
        let mut c = Carnet::default();
        c.noter(essai(1000, "couleur rose vif"));
        assert!(!c.avis("on mange quoi ce soir ?", 1100));
        assert!(c.avis("Ta lumière rose est trop flashy", 1200));
        assert_eq!(
            c.essais[0].avis.as_deref(),
            Some("Ta lumière rose est trop flashy")
        );
        // Trop tard : l'avis ne se rattache plus.
        c.noter(essai(5000, "rayons 1.5"));
        assert!(!c.avis("j'aime bien ta couleur", 5000 + AVIS_S + 1));
        let r = c.resume(5);
        assert!(r.contains("trop flashy") && r.contains("rayons 1.5"), "{r}");
        // Il se garde et se relit.
        let relu = Carnet::depuis_json(Some(&c.vers_json()));
        assert_eq!(relu, c);
        assert_eq!(
            Carnet::depuis_json(Some("n'importe quoi")),
            Carnet::default()
        );
    }

    #[test]
    fn garde_les_avis_plutot_que_les_vieux_essais() {
        let mut c = Carnet::default();
        c.noter(essai(0, "bleu"));
        c.avis("j'adore cette couleur", 10);
        for i in 1..=TAILLE as i64 + 5 {
            c.noter(essai(i * 100_000, "essai"));
        }
        assert_eq!(c.essais.len(), TAILLE);
        // Le vieil avis est resté (taille bornée) ; le résumé reste court et le cite.
        assert!(c.essais.iter().any(|e| e.avis.is_some()));
        let r = c.resume(3);
        assert!(
            r.contains("j'adore") && r.matches("« essai »").count() == 2,
            "{r}"
        );
    }
}
