//! Enregistrement de l'empreinte vocale : phrases à lire, et tri de ce qui est lu.
//! Utilisé par la fenêtre et par `embryon-voix enroler`.

use anyhow::Result;

use crate::text::{levenshtein, phonetic};
use crate::voiceprint::VoicePrint;

/// Phrases variées (sons du français) à lire à voix normale.
pub const PHRASES: &[&str] = &[
    "Réveille-toi Embryon, c'est moi qui te parle.",
    "Le soleil se lève doucement sur la ville encore endormie.",
    "J'aimerais que tu retiennes ma voix pour me reconnaître.",
    "Quatre-vingt-dix-neuf chats gris jouent dans le jardin humide.",
    "Ce soir, nous parlerons de musique, de science et de voyages.",
];

/// Cohérence en dessous de laquelle l'empreinte est à refaire au calme.
pub const COHERENCE_MIN: f32 = 0.7;

#[derive(Debug, Default)]
pub struct Enrolement {
    vecteurs: Vec<Vec<f32>>,
}

/// Résultat d'une lecture.
#[derive(Debug)]
pub enum Lecture {
    /// Pas la bonne phrase, ou trop courte : la redemander.
    ARefaire,
    /// Passer à la phrase suivante.
    Suivante(usize),
    /// Toutes les phrases sont lues.
    Finie(Result<VoicePrint>),
}

impl Enrolement {
    /// Numéro (depuis 0) de la phrase attendue.
    pub fn numero(&self) -> usize {
        self.vecteurs.len()
    }

    pub fn phrase(&self) -> &'static str {
        PHRASES[self.numero().min(PHRASES.len() - 1)]
    }

    /// Un extrait a été entendu ; `vecteur` calcule sa signature.
    pub fn lire(
        &mut self,
        texte: &str,
        secondes: f32,
        vecteur: impl FnOnce() -> Option<Vec<f32>>,
    ) -> Lecture {
        let voulu = phonetic(self.phrase());
        let ecart = levenshtein(&phonetic(texte), &voulu) as f32 / voulu.len() as f32;
        if secondes < 1.5 || ecart > 0.5 {
            return Lecture::ARefaire;
        }
        let Some(v) = vecteur() else {
            return Lecture::ARefaire;
        };
        self.vecteurs.push(v);
        if self.vecteurs.len() < PHRASES.len() {
            Lecture::Suivante(self.vecteurs.len())
        } else {
            Lecture::Finie(VoicePrint::enroll(&self.vecteurs))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cinq_phrases_puis_l_empreinte() {
        let mut e = Enrolement::default();
        assert!(matches!(
            e.lire("Il fait beau.", 2.0, || Some(vec![1.0, 0.0])),
            Lecture::ARefaire
        ));
        for (i, phrase) in PHRASES.iter().enumerate() {
            assert!(matches!(
                e.lire(phrase, 0.5, || Some(vec![1.0, 0.0])),
                Lecture::ARefaire
            ));
            match e.lire(phrase, 3.0, || Some(vec![1.0, 0.1 * i as f32])) {
                Lecture::Suivante(n) => assert_eq!(n, i + 1),
                Lecture::Finie(p) => {
                    assert_eq!(i, PHRASES.len() - 1);
                    assert!(p.unwrap().self_score > 0.9);
                }
                Lecture::ARefaire => panic!("phrase {i} refusée"),
            }
        }
    }
}
