//! Banc de tests : mesurer avant / après, et ne garder un expert que s'il est meilleur.
//!
//! Deux sortes de mesures, toutes deux objectives (aucun modèle ne se juge lui-même) :
//! - **code** : part des exercices du banc dont la solution passe les tests (pass@1,
//!   réponse gloutonne) ;
//! - **autres domaines** : vraisemblance de réponses vérifiées mises de côté (jamais
//!   apprises) : `exp(-perte moyenne par token)`, entre 0 et 1, plus c'est haut mieux
//!   c'est.
//!
//! Plus une mesure d'**anti-oubli** : la perte sur des réponses du modèle de base à des
//! questions générales ne doit pas trop monter quand l'expert est actif.

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::code::{juger, Exercice, Verificateur, SYSTEME_CODE};
use crate::exemple::{Exemple, Message};
use crate::Generateur;

/// Résultat d'une mesure.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Mesure {
    /// Score du domaine (0 à 1, plus haut = mieux).
    pub score: f64,
    /// Nombre d'éléments mesurés.
    pub n: usize,
    /// Perte moyenne sur le jeu d'anti-oubli (plus bas = mieux), si mesurée.
    pub perte_generale: Option<f64>,
    /// Détail (id, réussi) pour le rapport.
    #[serde(default)]
    pub detail: Vec<(String, bool)>,
}

/// Mesure le code : pass@1 en réponse gloutonne.
pub fn mesurer_code(
    gen: &mut dyn Generateur,
    verif: &dyn Verificateur,
    exercices: &[Exercice],
    max_tokens: usize,
    mut progres: impl FnMut(usize, usize),
) -> Result<Mesure> {
    let mut ok = 0;
    let mut detail = Vec::new();
    for (i, ex) in exercices.iter().enumerate() {
        progres(i, exercices.len());
        let rep = gen.repondre(
            SYSTEME_CODE,
            &[Message::user(ex.consigne())],
            0.0,
            max_tokens,
        )?;
        let reussi = juger(verif, ex, &rep)?.reussi;
        ok += reussi as usize;
        detail.push((ex.id.clone(), reussi));
    }
    Ok(Mesure {
        score: ok as f64 / exercices.len().max(1) as f64,
        n: exercices.len(),
        perte_generale: None,
        detail,
    })
}

/// Perte moyenne (par token de réponse) sur des exemples.
pub fn perte_moyenne(gen: &mut dyn Generateur, exemples: &[Exemple]) -> Result<f64> {
    let mut total = 0.0;
    let mut n = 0usize;
    for e in exemples.iter().filter(|e| e.valide()) {
        total += gen.perte(&e.messages)?;
        n += 1;
    }
    Ok(if n == 0 { 0.0 } else { total / n as f64 })
}

/// Mesure un domaine par la vraisemblance de réponses vérifiées mises de côté.
pub fn mesurer_vraisemblance(gen: &mut dyn Generateur, exemples: &[Exemple]) -> Result<Mesure> {
    let p = perte_moyenne(gen, exemples)?;
    Ok(Mesure {
        score: (-p).exp(),
        n: exemples.len(),
        perte_generale: None,
        detail: Vec::new(),
    })
}

/// Règles de décision.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Regles {
    /// Gain minimal de score pour remplacer la version en service.
    pub marge: f64,
    /// Hausse maximale permise de la perte générale (anti-oubli), en part de la perte
    /// du modèle de base (0,05 = +5 %).
    pub oubli_max: f64,
}

impl Default for Regles {
    fn default() -> Self {
        Self {
            marge: 0.01,
            oubli_max: 0.05,
        }
    }
}

/// Verdict du banc.
#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    Garder,
    Rejeter(String),
}

/// Compare la version candidate à la référence (version en service, ou modèle de base
/// pour une création). `base` est la mesure du modèle de base seul (pour l'oubli).
pub fn decider(reference: &Mesure, candidat: &Mesure, base: &Mesure, r: &Regles) -> Verdict {
    if candidat.score < reference.score + r.marge {
        return Verdict::Rejeter(format!(
            "pas assez meilleur : {:.3} contre {:.3} (marge {:.3})",
            candidat.score, reference.score, r.marge
        ));
    }
    if let (Some(pc), Some(pb)) = (candidat.perte_generale, base.perte_generale) {
        if pb > 0.0 && pc > pb * (1.0 + r.oubli_max) {
            return Verdict::Rejeter(format!(
                "oubli : perte générale {pc:.3} contre {pb:.3} pour le modèle de base"
            ));
        }
    }
    Verdict::Garder
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(score: f64, perte: Option<f64>) -> Mesure {
        Mesure {
            score,
            n: 10,
            perte_generale: perte,
            detail: vec![],
        }
    }

    #[test]
    fn decisions() {
        let r = Regles::default();
        let base = m(0.40, Some(1.0));
        assert_eq!(
            decider(&base, &m(0.45, Some(1.02)), &base, &r),
            Verdict::Garder
        );
        assert!(matches!(
            decider(&base, &m(0.405, Some(1.0)), &base, &r),
            Verdict::Rejeter(_)
        ));
        assert!(matches!(
            decider(&base, &m(0.60, Some(1.2)), &base, &r),
            Verdict::Rejeter(m) if m.starts_with("oubli")
        ));
        // Perte générale inconnue : seul le score compte.
        assert_eq!(decider(&base, &m(0.45, None), &base, &r), Verdict::Garder);
    }
}
