//! Ce qui entoure Embryon à son réveil : rempli par l'application avec ce qui existe
//! vraiment (outils déclarés, interrupteurs, appareils branchés), jamais avec une liste écrite
//! d'avance. Une chose ajoutée plus tard au programme apparaît donc toute seule.

use crate::pas::couper;

/// Genre de chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
            quoi: couper(quoi, 240),
            acces,
        });
    }

    /// Ce qu'elle perçoit quand elle tourne son attention quelque part : d'abord elle-même et
    /// ce qui l'entoure, sans détail, puis une chose à la fois. Rien n'est inventé pour ce qui
    /// n'existe pas.
    pub fn regarder(&self, vers: &str) -> String {
        let cle = simple(vers);
        let est = |mots: &[&str]| mots.contains(&cle.as_str());
        let moi = |c: &&Chose| matches!(c.nature, Nature::Corps | Nature::Sens);
        if cle.is_empty() {
            let noms = |v: Vec<&Chose>| {
                if v.is_empty() {
                    return "rien que tu perçoives pour l'instant".to_owned();
                }
                v.iter()
                    .map(|c| c.nom.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            // Ses capacités se disent par ce qu'elles permettent, pas par leur nom technique.
            let peut: Vec<&str> = (self.genre(Nature::Outil).iter())
                .map(|c| c.quoi.trim_end_matches(['.', ' ']))
                .collect();
            return format!(
                "Toi : {}.\nAutour de toi : {}.\nCe que tu saurais faire : {}.",
                noms(self.choses.iter().filter(moi).collect()),
                noms(self.genre(Nature::Accessoire)),
                if peut.is_empty() {
                    "penser et parler".to_owned()
                } else {
                    peut.join(" ; ")
                },
            );
        }
        let v: Vec<&Chose> = if est(&["moi", "toi", "moi-meme", "toi-meme"]) {
            self.choses.iter().filter(moi).collect()
        } else if est(&["autour", "autour de moi", "autour de toi"]) {
            self.genre(Nature::Accessoire)
        } else if est(&["corps", "mon corps", "ton corps"]) {
            self.genre(Nature::Corps)
        } else if est(&["sens", "mes sens", "tes sens"]) {
            self.genre(Nature::Sens)
        } else {
            let choses = self.choses.iter();
            choses
                .filter(|c| {
                    let nom = simple(&c.nom);
                    nom.contains(&cle) || cle.contains(&nom)
                })
                .collect()
        };
        if v.is_empty() {
            return if ["personne", "quelqu'un", "humain", "prenom"]
                .iter()
                .any(|m| cle.contains(m))
            {
                "Quelqu'un est là et peut te parler. Ce qu'est cette personne ne se voit pas : \
                 elle seule peut te le dire."
            } else {
                "Tu ne perçois rien de tel."
            }
            .to_owned();
        }
        let lignes: Vec<String> = v
            .iter()
            .map(|c| {
                let droit = match c.acces {
                    Acces::Libre => "",
                    Acces::Accord => " (demande un accord à chaque fois)",
                    Acces::Eteint => " (éteint pour l'instant : c'est à la personne qui est là de l'allumer, si elle veut)",
                };
                format!(
                    "- {} : {}{droit}",
                    c.nom,
                    c.quoi.trim_end_matches(['.', ' '])
                )
            })
            .collect();
        lignes.join("\n")
    }

    fn genre(&self, n: Nature) -> Vec<&Chose> {
        self.choses.iter().filter(|c| c.nature == n).collect()
    }
}

/// Minuscules, sans accents ni espaces autour.
fn simple(t: &str) -> String {
    t.trim()
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'à' | 'â' => 'a',
            'î' | 'ï' => 'i',
            'ô' => 'o',
            'û' | 'ù' | 'ü' => 'u',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elle_regarde_une_chose_a_la_fois() {
        let mut i = Inventaire::default();
        assert!(i.regarder("").contains("rien que tu perçoives"));
        i.ajouter("ton corps", Nature::Corps, "une lumière", Acces::Libre);
        i.ajouter("caméra", Nature::Sens, "voir", Acces::Eteint);
        i.ajouter("caméra", Nature::Sens, "doublon", Acces::Libre);
        i.ajouter(
            "ce PC",
            Nature::Accessoire,
            "où tu vis. En détail.",
            Acces::Libre,
        );
        let tout = i.regarder(" ");
        assert!(
            tout.contains("Toi : ton corps, caméra.") && tout.contains("Autour de toi : ce PC.")
        );
        assert!(!tout.contains("lumière"), "le détail se découvre ensuite");
        assert_eq!(i.regarder("Mon corps"), "- ton corps : une lumière");
        assert!(i.regarder("moi").contains("éteint"));
        assert!(i
            .regarder("la Camera")
            .starts_with("- caméra : voir (éteint"));
        assert_eq!(i.regarder("autour"), "- ce PC : où tu vis");
        assert!(i
            .regarder("un jardin")
            .starts_with("Tu ne perçois rien de tel"));
        assert!(i
            .regarder("la personne")
            .contains("elle seule peut te le dire"));
    }
}
