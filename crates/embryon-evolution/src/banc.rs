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
//!
//! **Décision** (audit E1) : comparer deux moyennes sur 80 exercices relève du hasard
//! (erreur de mesure de 4 à 5 points). Les deux versions sont donc comparées **exercice
//! par exercice** : seuls comptent les exercices où l'une réussit et l'autre échoue, et
//! la nouvelle n'est gardée que si elle en gagne nettement plus qu'elle n'en perd (test
//! des signes, exact, unilatéral : moins de 5 % de chances que ce soit le hasard).

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::code::{juger, Exercice, Verificateur};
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
    /// Score de chaque élément (id, score : 1/0 en code, vraisemblance ailleurs), pour la
    /// comparaison appariée.
    #[serde(default)]
    pub scores: Vec<(String, f64)>,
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
            ex.systeme(),
            &[Message::user(ex.consigne())],
            0.0,
            max_tokens,
        )?;
        let reussi = juger(verif, ex, &rep)?.reussi;
        ok += reussi as usize;
        detail.push((ex.id.clone(), reussi));
    }
    let scores = detail
        .iter()
        .map(|(id, r)| (id.clone(), if *r { 1.0 } else { 0.0 }))
        .collect();
    Ok(Mesure {
        score: ok as f64 / exercices.len().max(1) as f64,
        n: exercices.len(),
        perte_generale: None,
        detail,
        scores,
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
    let mut scores = Vec::new();
    let mut total = 0.0;
    for (i, e) in exemples.iter().enumerate().filter(|(_, e)| e.valide()) {
        let p = gen.perte(&e.messages)?;
        total += p;
        let id = if e.origine.is_empty() {
            format!("#{i}")
        } else {
            format!("{}#{i}", e.origine)
        };
        scores.push((id, (-p).exp()));
    }
    let p = if scores.is_empty() {
        0.0
    } else {
        total / scores.len() as f64
    };
    Ok(Mesure {
        score: (-p).exp(),
        n: exemples.len(),
        perte_generale: None,
        detail: Vec::new(),
        scores,
    })
}

/// Comparaison appariée de deux mesures sur les mêmes éléments.
#[derive(Debug, Clone, PartialEq)]
pub struct Appariement {
    /// Éléments en commun.
    pub n: usize,
    /// Éléments où la nouvelle version fait mieux.
    pub gains: usize,
    /// Éléments où elle fait moins bien.
    pub pertes: usize,
    /// Chance d'obtenir au moins autant de gains par pur hasard (test des signes).
    pub p: f64,
}

/// Compare `candidat` à `reference` élément par élément (écarts relatifs sous 0,1 % :
/// égalité). `None` sans élément commun.
pub fn apparier(reference: &Mesure, candidat: &Mesure) -> Option<Appariement> {
    let r: std::collections::HashMap<&str, f64> = reference
        .scores
        .iter()
        .map(|(id, s)| (id.as_str(), *s))
        .collect();
    let (mut n, mut gains, mut pertes) = (0, 0, 0);
    for (id, c) in &candidat.scores {
        let Some(&a) = r.get(id.as_str()) else {
            continue;
        };
        n += 1;
        let seuil = 1e-3 * a.abs().max(c.abs()).max(1e-9);
        if c - a > seuil {
            gains += 1;
        } else if a - c > seuil {
            pertes += 1;
        }
    }
    (n > 0).then(|| Appariement {
        n,
        gains,
        pertes,
        p: queue_binomiale(gains, gains + pertes),
    })
}

/// P(X ≥ k) pour X ~ Binomiale(n, 1/2), exacte.
pub fn queue_binomiale(k: usize, n: usize) -> f64 {
    if k == 0 {
        return 1.0;
    }
    if k > n {
        return 0.0;
    }
    // log C(n, i) calculé de proche en proche.
    let mut log_c = 0.0f64; // log C(n, 0)
    let mut termes = Vec::with_capacity(n + 1);
    for i in 0..=n {
        if i > 0 {
            log_c += ((n - i + 1) as f64).ln() - (i as f64).ln();
        }
        if i >= k {
            termes.push(log_c);
        }
    }
    let max = termes.iter().cloned().fold(f64::MIN, f64::max);
    let somme: f64 = termes.iter().map(|t| (t - max).exp()).sum();
    (max + somme.ln() - n as f64 * std::f64::consts::LN_2)
        .exp()
        .min(1.0)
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
    /// Risque maximal de garder une version qui n'est pas meilleure (test des signes).
    pub risque: f64,
}

impl Default for Regles {
    fn default() -> Self {
        Self {
            marge: 0.01,
            oubli_max: 0.05,
            risque: 0.05,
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
    if let Some(a) = apparier(reference, candidat) {
        if a.gains <= a.pertes || a.p > r.risque {
            return Verdict::Rejeter(format!(
                "pas nettement meilleure : {} gagnés, {} perdus sur {} (hasard possible à {:.0} %, \
                 {:.0} % au plus)",
                a.gains,
                a.pertes,
                a.n,
                a.p * 100.0,
                r.risque * 100.0
            ));
        }
    }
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
            scores: vec![],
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

    fn code(reussis: &[bool]) -> Mesure {
        let scores: Vec<(String, f64)> = reussis
            .iter()
            .enumerate()
            .map(|(i, r)| (format!("e{i}"), if *r { 1.0 } else { 0.0 }))
            .collect();
        Mesure {
            score: reussis.iter().filter(|r| **r).count() as f64 / reussis.len() as f64,
            n: reussis.len(),
            perte_generale: None,
            detail: vec![],
            scores,
        }
    }

    #[test]
    fn binomiale() {
        assert!((queue_binomiale(0, 10) - 1.0).abs() < 1e-12);
        assert!((queue_binomiale(10, 10) - 1.0 / 1024.0).abs() < 1e-12);
        assert!((queue_binomiale(5, 10) - 638.0 / 1024.0).abs() < 1e-9);
        assert!(queue_binomiale(150, 200) < 1e-10);
    }

    #[test]
    fn decision_appariee() {
        let r = Regles::default();
        // 80 exercices, 40 réussis par la référence.
        let ref_: Vec<bool> = (0..80).map(|i| i % 2 == 0).collect();
        // +2 points de moyenne, mais 6 gagnés pour 4 perdus : hasard possible → rejetée
        // (l'ancienne règle « +1 % » l'aurait gardée).
        let mut bruit = ref_.clone();
        for i in [1, 3, 5, 7, 9, 11] {
            bruit[i] = true;
        }
        for i in [0, 2, 4, 6] {
            bruit[i] = false;
        }
        let v = decider(&code(&ref_), &code(&bruit), &code(&ref_), &r);
        assert!(
            matches!(&v, Verdict::Rejeter(m) if m.starts_with("pas nettement")),
            "{v:?}"
        );
        // 12 gagnés pour 1 perdu : nettement meilleure.
        let mut net = ref_.clone();
        for i in (1..24).step_by(2) {
            net[i] = true;
        }
        net[0] = false;
        assert_eq!(
            decider(&code(&ref_), &code(&net), &code(&ref_), &r),
            Verdict::Garder
        );
        let a = apparier(&code(&ref_), &code(&net)).unwrap();
        assert_eq!((a.n, a.gains, a.pertes), (80, 12, 1));
        assert!(a.p < 0.01);
    }
}
