//! Adopter un meilleur modèle de base.
//!
//! Quand un nouveau modèle ouvert sort (téléchargé par le script d'installation,
//! l'application ne va jamais sur Internet), Embryon le passe au même banc que le
//! modèle actuel. S'il est nettement meilleur, Embryon **propose** le changement à
//! Jérémie (jamais d'office : c'est un choix lourd). Une fois accepté, chaque expert
//! est reconstruit pour le nouveau modèle à partir de ses exemples vérifiés, gardés
//! pour cela (action `Reconstruire` du plan de la nuit).

use serde::{Deserialize, Serialize};

/// Mesures d'un modèle de base.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Profil {
    pub fichier: String,
    /// pass@1 au banc de code.
    pub code: f64,
    /// Perte sur le jeu général (plus bas = mieux).
    pub perte_generale: f64,
    /// Vitesse de génération mesurée (tokens/s).
    pub vitesse: f64,
    /// Mémoire de la carte graphique occupée (octets).
    pub vram: u64,
}

/// Recommandation.
#[derive(Debug, Clone, PartialEq)]
pub enum Avis {
    Garder(String),
    Proposer(String),
}

/// Compare le modèle actuel à un candidat. Le candidat est proposé s'il gagne au moins
/// `marge` au code (priorité de Jérémie) sans perdre en général, tient dans la carte
/// graphique et reste assez rapide pour discuter (`vitesse_min`).
pub fn comparer(
    actuel: &Profil,
    candidat: &Profil,
    marge: f64,
    vram_max: u64,
    vitesse_min: f64,
) -> Avis {
    if candidat.vram > vram_max {
        return Avis::Garder(format!(
            "{} ne tient pas dans la carte graphique",
            candidat.fichier
        ));
    }
    if candidat.vitesse < vitesse_min {
        return Avis::Garder(format!(
            "{} trop lent ({:.1} tokens/s, minimum {vitesse_min:.0})",
            candidat.fichier, candidat.vitesse
        ));
    }
    if candidat.code < actuel.code + marge {
        return Avis::Garder(format!(
            "{} pas assez meilleur en code ({:.3} contre {:.3})",
            candidat.fichier, candidat.code, actuel.code
        ));
    }
    if candidat.perte_generale > actuel.perte_generale * 1.05 {
        return Avis::Garder(format!("{} moins bon en général", candidat.fichier));
    }
    Avis::Proposer(format!(
        "{} : code {:.1} % contre {:.1} %, {:.1} tokens/s",
        candidat.fichier,
        candidat.code * 100.0,
        actuel.code * 100.0,
        candidat.vitesse
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(code: f64, perte: f64, vitesse: f64, vram: u64) -> Profil {
        Profil {
            fichier: "x.gguf".into(),
            code,
            perte_generale: perte,
            vitesse,
            vram,
        }
    }

    #[test]
    fn decisions() {
        let a = p(0.60, 1.0, 40.0, 14 << 30);
        assert!(matches!(
            comparer(&a, &p(0.70, 1.0, 35.0, 15 << 30), 0.03, 16 << 30, 15.0),
            Avis::Proposer(_)
        ));
        assert!(matches!(
            comparer(&a, &p(0.70, 1.0, 35.0, 17 << 30), 0.03, 16 << 30, 15.0),
            Avis::Garder(_)
        ));
        assert!(matches!(
            comparer(&a, &p(0.61, 1.0, 35.0, 15 << 30), 0.03, 16 << 30, 15.0),
            Avis::Garder(_)
        ));
        assert!(matches!(
            comparer(&a, &p(0.70, 1.2, 35.0, 15 << 30), 0.03, 16 << 30, 15.0),
            Avis::Garder(_)
        ));
        assert!(matches!(
            comparer(&a, &p(0.70, 1.0, 5.0, 15 << 30), 0.03, 16 << 30, 15.0),
            Avis::Garder(_)
        ));
    }
}
