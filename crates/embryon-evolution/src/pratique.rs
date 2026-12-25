//! S'exercer : résoudre des exercices de code et garder ses propres solutions **qui
//! passent les tests** (« expert iteration » / rejection sampling : STaR, ReST-EM, RFT).
//!
//! Ce que font aujourd'hui les meilleurs modèles de code, à la mesure d'une carte de
//! 16 Go (audit E3 : elle apprenait surtout ce qu'elle réussissait déjà) :
//! - **à la limite de son niveau** : un exercice réussi du premier coup est contrôlé par
//!   quelques réponses variées. S'il les réussit toutes, il est **acquis** et ne sert plus
//!   d'exemple (rien à y apprendre, et il prendrait la place des autres) ; s'il en rate,
//!   la réussite est fragile et devient un exemple (le « filtrage par difficulté » des
//!   entraînements par renforcement, DAPO, Absolute Zero…) ;
//! - **apprendre de ses erreurs** : après un échec, jusqu'à `corrections` tours de
//!   correction à partir de la vraie trace d'erreur (auto-débogage). La version corrigée
//!   devient un exemple, et le dialogue « code faux → erreur → code juste » aussi : elle
//!   apprend à se corriger, pas seulement la réponse ;
//! - **un professeur** : les exemples sont communs aux deux niveaux ; ce que le cœur 26B
//!   résout (vérifié par les tests) sert aussi à entraîner E4B (distillation vérifiée).
//!
//! Seules les solutions qui passent **tous** les tests (jusqu'à la marque de fin)
//! deviennent des exemples.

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
    /// Tours de correction au plus.
    pub corrections: usize,
    /// Réponses variées qui contrôlent une réussite du premier coup (0 : pas de contrôle,
    /// toute réussite devient un exemple).
    pub controles: usize,
}

impl Default for Seance {
    fn default() -> Self {
        Self {
            essais: 3,
            temperature: 0.8,
            max_tokens: 768,
            correction: true,
            corrections: 2,
            controles: 2,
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
    /// Réussis du premier coup et à chaque contrôle : acquis, pas d'exemple.
    pub acquis: usize,
    /// Identifiants des exercices acquis (à ne plus proposer).
    #[serde(skip)]
    pub acquis_ids: Vec<String>,
    /// Identifiants des exercices ratés (le professeur s'y essaiera).
    #[serde(skip)]
    pub echecs_ids: Vec<String>,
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
            let mut fragile = false;
            for _ in 0..s.controles {
                let r = gen.repondre(ex.systeme(), &consigne, s.temperature, s.max_tokens)?;
                if !juger(verif, ex, &r)?.reussi {
                    fragile = true;
                    break;
                }
            }
            if fragile || s.controles == 0 {
                exemples.push(ex.exemple(&rep, date));
            } else {
                b.acquis += 1;
                b.acquis_ids.push(ex.id.clone());
            }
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
            let (mut rep, mut erreur) = derniere;
            let mut dialogue = vec![Message::user(ex.consigne())];
            for _ in 0..s.corrections.max(1) {
                dialogue.push(Message::assistant(format!(
                    "```{}\n{}\n```",
                    ex.langage.bloc(),
                    extraire_code(&rep)
                )));
                dialogue.push(Message::user(format!(
                    "Ce code échoue aux tests. Erreur :\n```\n{}\n```\nCorrige-le et renvoie le code complet.",
                    erreur.trim()
                )));
                let corrige = gen.repondre(ex.systeme(), &dialogue, 0.0, s.max_tokens)?;
                let issue = juger(verif, ex, &corrige)?;
                if issue.reussi {
                    trouve = true;
                    b.apres_correction += 1;
                    exemples.push(ex.exemple(&corrige, date));
                    exemples.push(ex.exemple_correction(&dialogue, &corrige, date));
                    break;
                }
                (rep, erreur) = (corrige, issue.erreur);
            }
            if trouve {
                continue;
            }
        }
        b.echecs += 1;
        b.echecs_ids.push(ex.id.clone());
    }
    progres(a_faire.len(), a_faire.len(), &b);
    Ok((exemples, b))
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::time::Duration;

    use super::*;
    use crate::code::{charger_mbpp, Issue, Langage};

    /// Répond dans l'ordre donné.
    struct Script(VecDeque<&'static str>);

    impl Generateur for Script {
        fn repondre(&mut self, _: &str, _: &[Message], _: f32, _: usize) -> Result<String> {
            Ok(self.0.pop_front().unwrap_or("FAUX").to_owned())
        }
        fn perte(&mut self, _: &[Message]) -> Result<f64> {
            Ok(0.0)
        }
    }

    /// Juste si la réponse contient « JUSTE » (et affiche la marque de fin, ajoutée à la fin).
    struct Juge;

    impl Verificateur for Juge {
        fn executer(&self, _: Langage, p: &str, _: Duration) -> Result<Issue> {
            let marque = p
                .lines()
                .last()
                .and_then(|l| l.split('"').nth(1))
                .unwrap_or("")
                .to_owned();
            let ok = p.contains("JUSTE");
            Ok(Issue {
                reussi: ok,
                erreur: if ok {
                    String::new()
                } else {
                    "AssertionError".into()
                },
                sortie: if ok { marque } else { String::new() },
            })
        }
        fn langages(&self) -> Vec<Langage> {
            vec![Langage::Python]
        }
    }

    fn exercices(n: usize) -> Vec<Exercice> {
        let l = r#"{"text": "t", "code": "", "task_id": 700, "test_setup_code": "", "test_list": ["assert True"], "challenge_test_list": []}"#;
        let e = charger_mbpp(l).unwrap().remove(0);
        (0..n)
            .map(|i| {
                let mut x = e.clone();
                x.id = format!("e{i}");
                x
            })
            .collect()
    }

    #[test]
    fn limite_du_niveau_et_corrections() {
        let ex = exercices(3);
        let s = Seance::default(); // 2 contrôles, 3 essais, 2 corrections
        let mut g = Script(VecDeque::from([
            // e0 : juste du premier coup et aux 2 contrôles → acquis, pas d'exemple.
            "JUSTE", "JUSTE", "JUSTE",
            // e1 : juste, mais un contrôle raté → fragile → exemple.
            "JUSTE", "FAUX",
            // e2 : faux, 3 essais faux, 1re correction fausse, 2e juste → 2 exemples.
            "FAUX", "FAUX", "FAUX", "FAUX", "FAUX", "JUSTE",
        ]));
        let (v, b) = s_exercer(
            &mut g,
            &Juge,
            &ex,
            &HashSet::new(),
            &s,
            "2026-12-25",
            |_, _, _| {},
        )
        .unwrap();
        assert_eq!(
            (b.premier_coup, b.acquis, b.apres_correction, b.echecs),
            (2, 1, 1, 0)
        );
        assert_eq!(b.acquis_ids, vec!["e0"]);
        assert_eq!(v.len(), 3);
        assert_eq!(v[0].origine, "e1");
        assert_eq!(v[2].origine, "e2#correction");
        // Dialogue : système, consigne, 2 essais faux avec leurs erreurs, puis le code juste.
        assert_eq!(v[2].messages.len(), 7);
        assert!(v[2].messages[3].content.contains("AssertionError"));
        assert!(v[2].valide());
    }
}
