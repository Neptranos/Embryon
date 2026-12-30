//! Combien réfléchir avant de répondre : selon des mots clés, ou selon son propre jugement
//! (`core.reflexion_jugee`, à l'essai). L'agent et l'examen passent par ici.

use std::sync::atomic::AtomicBool;

use anyhow::Result;
use embryon_core::config::ModelSpec;
use embryon_llm::ChatSession;

use crate::contexte::reflexion_pour;

/// La question qu'elle se pose. Le message reste lu : la réponse ne le relit pas. En anglais et
/// en deux mots, parce qu'en français ou par oui et non, un petit modèle répondait au message
/// au lieu de le classer (essai avec Gemma E2B, 21 messages).
const CONSIGNE: &str = "[Stop: do not answer the message above. Classify it with one word. \
hard = needs step-by-step work (math, logic, counting, code, proof, planning). \
easy = greeting, known fact, opinion, simple action. Word:]";
const MOTS: (&str, &str) = ("hard", "easy");

/// À partir de cette part de « hard », elle réfléchit. À régler d'après l'examen.
const SEUIL: f32 = 0.5;
/// À l'oral, personne n'attend longtemps.
const ORAL: usize = 512;
/// Moins ne laisse pas le temps d'une seule idée.
const MIN: usize = 128;
/// Vitesse supposée avant la première réponse, en tokens par seconde.
const VITESSE: f64 = 45.0;

/// Tokens de réflexion permis pour ce message (0 : réponse immédiate). `pose` est le message tel
/// qu'il sera lu, notes comprises ; `texte`, ce que Jérémie a dit ; `vitesse`, celle de la
/// dernière réponse (0 si inconnue).
pub fn choisir(
    session: &mut ChatSession<'_>,
    spec: &ModelSpec,
    pose: &str,
    texte: &str,
    oral: bool,
    vitesse: f64,
    stop: &AtomicBool,
) -> Result<usize> {
    let max = spec.reflexion as usize;
    if max == 0 {
        return Ok(0);
    }
    let avis = if spec.reflexion_jugee {
        session.juger(pose, CONSIGNE, MOTS, stop)?
    } else {
        None
    };
    let voulu = match avis {
        Some(p) => {
            tracing::info!("réflexion utile : {:.0} %", p * 100.0);
            match (p >= SEUIL, oral) {
                (true, false) => max,
                (true, true) => ORAL,
                (false, _) => 0,
            }
        }
        None => reflexion_pour(texte, oral),
    };
    Ok(plafonner(voulu.min(max), spec.reflexion_secondes, vitesse))
}

fn plafonner(voulu: usize, secondes: u32, vitesse: f64) -> usize {
    if voulu == 0 || secondes == 0 {
        return voulu;
    }
    let v = if vitesse > 1.0 { vitesse } else { VITESSE };
    voulu.min(((f64::from(secondes) * v) as usize).max(MIN))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plafond_en_secondes() {
        assert_eq!(plafonner(2048, 0, 50.0), 2048);
        assert_eq!(plafonner(2048, 20, 50.0), 1000);
        assert_eq!(plafonner(2048, 10, 0.0), 450);
        assert_eq!(plafonner(512, 20, 50.0), 512);
        assert_eq!(plafonner(0, 10, 50.0), 0);
        assert_eq!(plafonner(2048, 1, 5.0), MIN);
    }
}
