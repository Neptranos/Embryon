//! S'exercer : résoudre des exercices de code et garder ses propres solutions **qui
//! passent les tests** (« expert iteration » / rejection sampling : STaR, ReST, RFT).
//!
//! Pour chaque exercice d'entraînement pas encore réussi :
//! 1. une réponse gloutonne ;
//! 2. si elle échoue : jusqu'à `essais` réponses variées (température) ;
//! 3. si tout échoue : une tentative de **correction** à partir du message d'erreur
//!    (comme un programmeur qui relit sa trace) ; la version corrigée, si elle passe,
//!    devient l'exemple.
//!
//! Seules les solutions qui passent **tous** les tests deviennent des exemples.

use std::collections::HashSet;

use anyhow::Result;
use serde::Serialize;

use crate::code::{extraire_code, juger, Exercice, Verificateur};
use crate::exemple::{Exemple, Message};
use crate::Generateur;

/// Réglages d'une séance.
#[derive(Debug, Clone)]
pub struct Seance {
    /// Réponses variées après un échec de la réponse gloutonne.
    pub essais: usize,
    pub temperature: f32,
    pub max_tokens: usize,
    /// Tenter une correction à partir du message d'erreur.
    pub correction: bool,
}

impl Default for Seance {
    fn default() -> Self {
        Self {
            essais: 3,
            temperature: 0.8,
            max_tokens: 768,
            correction: true,
        }
    }
}

/// Bilan d'une séance.
#[derive(Debug, Clone, Default, Serialize)]
pub struct BilanSeance {
    pub tentes: usize,
    /// Réussis du premier coup (réponse gloutonne).
    pub premier_coup: usize,
    /// Réussis après plusieurs essais.
    pub apres_essais: usize,
    /// Réussis après correction de l'erreur.
    pub apres_correction: usize,
    pub echecs: usize,
}

impl BilanSeance {
    pub fn reussis(&self) -> usize {
        self.premier_coup + self.apres_essais + self.apres_correction
    }
}

/// Résout les exercices (sauf ceux de `deja`), renvoie les exemples vérifiés.
pub fn s_exercer(
    gen: &mut dyn Generateur,
    verif: &dyn Verificateur,
    exercices: &[Exercice],
    deja: &HashSet<String>,
    s: &Seance,
    date: &str,
    mut progres: impl FnMut(usize, usize, &BilanSeance),
) -> Result<(Vec<Exemple>, BilanSeance)> {
    let mut b = BilanSeance::default();
    let mut exemples = Vec::new();
    let a_faire: Vec<&Exercice> = exercices.iter().filter(|e| !deja.contains(&e.id)).collect();
    for (i, ex) in a_faire.iter().enumerate() {
        progres(i, a_faire.len(), &b);
        b.tentes += 1;
        let consigne = [Message::user(ex.consigne())];
        let rep = gen.repondre(ex.systeme(), &consigne, 0.0, s.max_tokens)?;
        let issue = juger(verif, ex, &rep)?;
        if issue.reussi {
            b.premier_coup += 1;
            exemples.push(ex.exemple(&rep, date));
            continue;
        }
        let mut derniere = (rep, issue.erreur);
        let mut trouve = false;
        for _ in 0..s.essais {
            let rep = gen.repondre(ex.systeme(), &consigne, s.temperature, s.max_tokens)?;
            let issue = juger(verif, ex, &rep)?;
            if issue.reussi {
                b.apres_essais += 1;
                exemples.push(ex.exemple(&rep, date));
                trouve = true;
                break;
            }
            derniere = (rep, issue.erreur);
        }
        if trouve {
            continue;
        }
        if s.correction {
            let (rep, erreur) = derniere;
            let dialogue = [
                Message::user(ex.consigne()),
                Message::assistant(format!("```{}\n{}\n```", ex.langage.bloc(), extraire_code(&rep))),
                Message::user(format!(
                    "Ce code échoue aux tests. Erreur :\n```\n{}\n```\nCorrige-le et renvoie le code complet.",
                    erreur.trim()
                )),
            ];
            let rep = gen.repondre(ex.systeme(), &dialogue, 0.0, s.max_tokens)?;
            if juger(verif, ex, &rep)?.reussi {
                b.apres_correction += 1;
                exemples.push(ex.exemple(&rep, date));
                continue;
            }
        }
        b.echecs += 1;
    }
    progres(a_faire.len(), a_faire.len(), &b);
    Ok((exemples, b))
}
