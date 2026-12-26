//! Ce qui entoure Embryon à son réveil : rempli par l'application avec ce qui existe
//! vraiment (outils déclarés, interrupteurs, appareils branchés), jamais avec une liste écrite
//! d'avance. Une chose ajoutée plus tard au programme apparaît donc toute seule.

use crate::pas::couper;

/// Genre de chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Nature {
    /// Écran, caméra, micro.
    Sens,
    /// Sa lumière, sa voix.
    Corps,
    /// Ce qu'elle sait faire.
    Outil,
    /// Appareils branchés, le PC lui-même.
    Accessoire,
}

impl Nature {
    fn nom(self) -> &'static str {
        match self {
            Nature::Sens => "sens",
            Nature::Corps => "corps",
            Nature::Outil => "outils",
            Nature::Accessoire => "accessoires",
        }
    }
}

/// Ce qu'elle a le droit d'en faire. Seulement pour l'informer : ce sont les outils qui
/// appliquent la règle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Acces {
    /// S'en sert librement.
    Libre,
    /// Chaque usage demande un accord.
    Accord,
    /// Interrupteur coupé.
    Eteint,
}

/// Une chose à découvrir.
#[derive(Debug, Clone, PartialEq)]
pub struct Chose {
    /// Nom court.
    pub nom: String,
    /// Genre.
    pub nature: Nature,
    /// À quoi elle sert, en une phrase.
    pub quoi: String,
    /// Droit.
    pub acces: Acces,
}

/// Tout ce qui l'entoure.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Inventaire {
    /// Les choses, dans l'ordre d'ajout.
    pub choses: Vec<Chose>,
}

impl Inventaire {
    /// Ajoute une chose (une seule fois par nom).
    pub fn ajouter(&mut self, nom: &str, nature: Nature, quoi: &str, acces: Acces) {
        let nom = couper(nom, 60);
        if nom.is_empty() || self.choses.iter().any(|c| c.nom == nom) {
            return;
        }
        // La première phrase suffit : le mode d'emploi complet vient avec l'outil.
        let quoi = quoi.split_inclusive(". ").next().unwrap_or("");
        self.choses.push(Chose {
            nom,
            nature,
            quoi: couper(quoi, 110),
            acces,
        });
    }

    /// Une ligne par genre, pour l'invite.
    pub fn lignes(&self) -> String {
        let mut natures: Vec<Nature> = self.choses.iter().map(|c| c.nature).collect();
        natures.sort();
        natures.dedup();
        let mut s = String::new();
        for n in natures {
            let v: Vec<String> = self
                .choses
                .iter()
                .filter(|c| c.nature == n)
                .map(|c| {
                    let droit = match c.acces {
                        Acces::Libre => "",
                        Acces::Accord => ", avec accord",
                        Acces::Eteint => ", éteint",
                    };
                    format!("{} ({}{droit})", c.nom, c.quoi.trim_end_matches(['.', ' ']))
                })
                .collect();
            s.push_str(&format!("- {} : {}\n", n.nom(), v.join(" ; ")));
        }
        if s.is_empty() {
            s.push_str("- rien que tu perçoives pour l'instant\n");
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lignes_par_genre() {
        let mut i = Inventaire::default();
        assert!(i.lignes().contains("rien"));
        i.ajouter(
            "chercher_web",
            Nature::Outil,
            "Cherche sur le web. Donne une requête courte.",
            Acces::Libre,
        );
        i.ajouter("caméra", Nature::Sens, "voir", Acces::Eteint);
        i.ajouter("cle_ranger", Nature::Outil, "Range une clé", Acces::Accord);
        i.ajouter("caméra", Nature::Sens, "doublon", Acces::Libre);
        assert_eq!(
            i.lignes(),
            "- sens : caméra (voir, éteint)\n\
             - outils : chercher_web (Cherche sur le web) ; cle_ranger (Range une clé, avec accord)\n"
        );
    }
}
