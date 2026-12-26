//! Apprendre la voix de l'utilisateur au fil de la conversation, sans phrases à lire.
//!
//! WeSpeaker donne un vecteur par extrait de parole. Ici on garde ceux qui vont ensemble ;
//! quand il y en a assez, ils servent à `VoicePrint::enroll`, comme les phrases de
//! l'enregistrement classique ([`crate::enrolement`]). Sert pendant la naissance d'Embryon.
//!
//! À n'alimenter qu'avec le coffre ouvert par mot de passe, et jamais pendant qu'Embryon parle :
//! sans empreinte, sa propre voix dans le haut-parleur passerait pour la sienne.

/// Un extrait plus court est trop imprécis (secondes).
pub const EXTRAIT_MIN_S: f32 = 2.0;
/// Extraits de la même voix nécessaires.
pub const EXTRAITS: usize = 6;
/// Durée totale nécessaire (secondes).
pub const DUREE_S: f32 = 20.0;
/// Un extrait ressemble assez à la moyenne d'un groupe, ou deux groupes l'un à l'autre, pour
/// être de la même personne. Mesuré sur 13 lecteurs français de MLS, extraits de 2 à 5 s : une
/// personne seule est toujours apprise ; à deux qui parlent autant, une fois sur 50 environ
/// l'empreinte garde un extrait de l'autre.
const MEME_VOIX: f32 = 0.5;
/// Extraits gardés au plus.
const GARDES: usize = 60;

/// Où en est l'apprentissage.
#[derive(Debug, Clone, PartialEq)]
pub enum Avancee {
    /// Il faut l'entendre encore ; de 0 à 1.
    Ecoute(f32),
    /// Assez entendu, une seule voix : vecteurs à donner à `VoicePrint::enroll`.
    Prete(Vec<Vec<f32>>),
    /// Deux voix sont bien présentes : demander laquelle est la sienne plutôt que deviner.
    PlusieursVoix,
}

/// Extraits d'une même voix.
#[derive(Debug, Clone)]
struct Groupe {
    vecteurs: Vec<Vec<f32>>,
    duree: f32,
}

impl Groupe {
    /// Vecteur moyen : bien plus sûr qu'un extrait seul.
    fn moyenne(&self) -> Vec<f32> {
        let mut m = vec![0.0; self.vecteurs[0].len()];
        for v in &self.vecteurs {
            let n = norme(v);
            m.iter_mut().zip(v).for_each(|(m, x)| *m += x / n);
        }
        m
    }

    /// Ressemblance d'un vecteur avec le groupe.
    fn proche(&self, v: &[f32]) -> f32 {
        cosinus(&self.moyenne(), v)
    }

    fn avancee(&self) -> f32 {
        (self.vecteurs.len() as f32 / EXTRAITS as f32)
            .min(self.duree / DUREE_S)
            .min(1.0)
    }
}

/// L'apprentissage en cours (en mémoire vive seulement).
#[derive(Debug, Clone, Default)]
pub struct VoixApprise {
    groupes: Vec<Groupe>,
}

impl VoixApprise {
    /// Ajoute un extrait et dit où on en est.
    pub fn entendre(&mut self, vecteur: Vec<f32>, secondes: f32) -> Avancee {
        let total: usize = self.groupes.iter().map(|g| g.vecteurs.len()).sum();
        if total >= GARDES {
            // Trop de voix éparses : la moins entendue laisse la place.
            let i = (0..self.groupes.len())
                .min_by(|a, b| self.groupes[*a].duree.total_cmp(&self.groupes[*b].duree));
            if let Some(i) = i {
                self.groupes.remove(i);
            }
        }
        let valable = secondes >= EXTRAIT_MIN_S
            && vecteur.iter().all(|x| x.is_finite())
            && vecteur.iter().any(|x| *x != 0.0)
            && self
                .groupes
                .iter()
                .all(|g| g.vecteurs[0].len() == vecteur.len());
        if valable {
            let meilleur = self
                .groupes
                .iter_mut()
                .map(|g| (g.proche(&vecteur), g))
                .max_by(|a, b| a.0.total_cmp(&b.0))
                .filter(|(s, _)| *s >= MEME_VOIX);
            match meilleur {
                Some((_, g)) => {
                    g.vecteurs.push(vecteur);
                    g.duree += secondes;
                }
                None => self.groupes.push(Groupe {
                    vecteurs: vec![vecteur],
                    duree: secondes,
                }),
            }
            self.reunir();
        }
        self.avancee()
    }

    /// Un extrait bref ou bruité a pu ouvrir un groupe à part : le réunir au bon dès que les
    /// moyennes se ressemblent.
    fn reunir(&mut self) {
        while let Some((i, j)) = (0..self.groupes.len())
            .flat_map(|i| (i + 1..self.groupes.len()).map(move |j| (i, j)))
            .map(|(i, j)| (self.groupes[i].proche(&self.groupes[j].moyenne()), i, j))
            .filter(|(s, ..)| *s >= MEME_VOIX)
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, i, j)| (i, j))
        {
            let g = self.groupes.remove(j);
            self.groupes[i].vecteurs.extend(g.vecteurs);
            self.groupes[i].duree += g.duree;
        }
    }

    /// Où on en est.
    pub fn avancee(&self) -> Avancee {
        let mut v: Vec<&Groupe> = self.groupes.iter().collect();
        v.sort_by(|a, b| b.duree.total_cmp(&a.duree));
        let Some(premier) = v.first() else {
            return Avancee::Ecoute(0.0);
        };
        if premier.avancee() < 1.0 {
            return Avancee::Ecoute(premier.avancee());
        }
        // Un mot d'un passant ou de la télé n'empêche rien ; une deuxième voix qui parle
        // presque autant, si.
        match v.get(1) {
            Some(g) if g.vecteurs.len() >= 3 && g.duree >= premier.duree / 3.0 => {
                Avancee::PlusieursVoix
            }
            _ => Avancee::Prete(premier.vecteurs.clone()),
        }
    }

    /// Recommence (il a dit que ce n'était pas lui, ou plusieurs voix se mêlaient).
    pub fn recommencer(&mut self) {
        self.groupes.clear();
    }
}

fn norme(v: &[f32]) -> f32 {
    v.iter().map(|x| x * x).sum::<f32>().sqrt()
}

fn cosinus(a: &[f32], b: &[f32]) -> f32 {
    let d = norme(a) * norme(b);
    if d > 0.0 {
        a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>() / d
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lui(i: usize) -> Vec<f32> {
        vec![1.0, 0.1 * (i % 3) as f32, 0.0]
    }

    fn autre(i: usize) -> Vec<f32> {
        vec![0.0, 0.1 * (i % 2) as f32, 1.0]
    }

    #[test]
    fn une_voix_au_fil_de_la_conversation() {
        let mut v = VoixApprise::default();
        assert_eq!(v.entendre(lui(0), 0.8), Avancee::Ecoute(0.0), "trop court");
        for i in 0..5 {
            assert!(matches!(v.entendre(lui(i), 4.0), Avancee::Ecoute(a) if a < 1.0));
        }
        // Un passant ne se glisse pas dans l'empreinte.
        v.entendre(autre(0), 3.0);
        match v.entendre(lui(5), 4.0) {
            Avancee::Prete(e) => {
                assert_eq!(e.len(), 6);
                assert!(e.iter().all(|x| x[0] == 1.0));
            }
            a => panic!("{a:?}"),
        }
    }

    #[test]
    fn deux_voix_on_demande() {
        let mut v = VoixApprise::default();
        for i in 0..6 {
            v.entendre(lui(i), 4.0);
            v.entendre(autre(i), 3.0);
        }
        assert_eq!(v.avancee(), Avancee::PlusieursVoix);
        v.recommencer();
        assert_eq!(v.avancee(), Avancee::Ecoute(0.0));
    }

    #[test]
    fn un_extrait_bruite_rejoint_sa_voix() {
        let mut v = VoixApprise::default();
        // Même personne, deux extraits qui se ressemblent peu ; le troisième fait le lien.
        v.entendre(vec![1.0, 0.0, 0.0], 3.0);
        v.entendre(vec![0.4, 1.0, 0.0], 3.0);
        assert_eq!(v.groupes.len(), 2);
        v.entendre(vec![1.0, 0.6, 0.0], 3.0);
        assert_eq!(v.groupes.len(), 1);
        assert_eq!(v.groupes[0].vecteurs.len(), 3);
    }

    #[test]
    fn vecteurs_abimes_ignores() {
        let mut v = VoixApprise::default();
        v.entendre(lui(0), 4.0);
        v.entendre(vec![f32::NAN, 0.0, 0.0], 4.0);
        v.entendre(vec![1.0, 0.0], 4.0);
        assert_eq!(v.groupes.len(), 1);
        assert_eq!(v.groupes[0].vecteurs.len(), 1);
    }
}
