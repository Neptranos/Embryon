//! Élan : son corps vit de lui-même, sans passer par le modèle.
//!
//! Jérémie (26/12) : la lumière est le corps d'Embryon et doit être autonome. Le
//! modèle est lent et occupe la carte : il ne peut pas piloter chaque mouvement. Ici,
//! des réflexes composent ses gestes sur le moment, à partir de principes et non
//! d'une liste figée (chaque geste est tiré au hasard dans ses amplitudes, durées,
//! nombres de rebonds, et coloré par son humeur) :
//! - **accueil** : il lui écrit ou lui parle → elle se tourne vers lui, s'avance un peu ;
//! - **contentement** : réponse gaie → petits rebonds, une onde ; plus vive si elle
//!   est énergique ;
//! - **déception** : un échec → elle s'affaisse et pâlit un instant ;
//! - **curiosité** : quelque chose l'intrigue → elle se penche, ses rayons s'allongent ;
//! - **effort** : une longue réflexion → elle tourne doucement sur elle-même ;
//! - **vie au repos** : de temps en temps, elle s'étire, dérive, scintille.
//!
//! Des moments calmes sont gardés : un réflexe au plus toutes les quelques secondes,
//! la vie au repos toutes les une à quelques minutes (plus souvent si elle est vive).
//! Les gestes qu'elle compose elle-même (outil) gardent la priorité.

use crate::apparence::Apparence;
use crate::geste::{Etape, Geste};
use crate::hasard::Hasard;
use crate::humeur::Humeur;

/// Ce qui vient de se passer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Evenement {
    /// Jérémie lui écrit ou lui parle.
    Message,
    /// Elle vient de finir une réponse (ce que son texte dit de son humeur).
    ReponseFinie { valence: f32, energie: f32 },
    /// Quelque chose a échoué.
    Echec,
    /// Quelque chose l'intrigue (0 à 1).
    Intrigue(f32),
}

/// Écart minimal entre deux réflexes (s).
const ECART_REFLEXE: f64 = 6.0;

#[derive(Debug, Clone)]
pub struct Elan {
    hasard: Hasard,
    dernier: f64,
    prochain_spontane: f64,
}

fn etape(duree: f32, x: f32, y: f32) -> Etape {
    Etape {
        duree,
        apparence: Apparence::default(),
        ecart: (x, y),
        onde: false,
    }
}

impl Elan {
    pub fn new(hasard: Hasard) -> Self {
        Self {
            hasard,
            dernier: f64::NEG_INFINITY,
            prochain_spontane: 20.0,
        }
    }

    /// Réflexe à un événement. `vers` : direction (unitaire) de l'écran vers lequel se
    /// tourner (le centre, ou Jérémie). None : rester calme cette fois.
    pub fn reagir(&mut self, ev: Evenement, h: &Humeur, vers: (f32, f32), t: f64) -> Option<Geste> {
        if t - self.dernier < ECART_REFLEXE {
            return None;
        }
        let vif = (0.4 + 0.8 * h.energie).clamp(0.3, 1.2);
        let r = &mut self.hasard;
        let mut etapes = Vec::new();
        match ev {
            Evenement::Message => {
                if !r.chance(0.55 + 0.3 * h.energie) {
                    return None;
                }
                let d = r.entre(0.5, 1.2) * vif;
                let mut a = etape(r.entre(0.35, 0.6), vers.0 * d, vers.1 * d);
                a.apparence.eclat = Some(r.entre(0.85, 1.0));
                a.apparence.rayons = Some(r.entre(1.1, 1.6));
                etapes.push(a);
                etapes.push(etape(r.entre(0.8, 1.6), vers.0 * d * 0.6, vers.1 * d * 0.6));
                etapes.push(etape(r.entre(0.5, 0.9), 0.0, 0.0));
            }
            Evenement::ReponseFinie { valence, energie } => {
                if valence > 0.25 {
                    let n = 1 + (r.entre(0.0, 2.0) * (0.5 + energie)) as usize;
                    for i in 0..n.min(3) {
                        let mut haut = etape(r.entre(0.16, 0.26), 0.0, -r.entre(0.4, 0.9) * vif);
                        haut.onde = i == 0;
                        haut.apparence.eclat = Some(1.0);
                        etapes.push(haut);
                        etapes.push(etape(r.entre(0.16, 0.26), 0.0, 0.0));
                    }
                } else if valence < -0.25 {
                    let mut bas = etape(r.entre(0.8, 1.4), 0.0, r.entre(0.3, 0.6));
                    bas.apparence.eclat = Some(r.entre(0.35, 0.5));
                    bas.apparence.rayons = Some(r.entre(0.4, 0.7));
                    etapes.push(bas);
                    etapes.push(etape(r.entre(1.0, 1.8), 0.0, 0.0));
                } else if r.chance(0.35) {
                    // Un simple hochement.
                    etapes.push(etape(0.25, 0.0, 0.35));
                    etapes.push(etape(0.35, 0.0, 0.0));
                } else {
                    return None;
                }
            }
            Evenement::Echec => {
                let mut bas = etape(r.entre(0.7, 1.2), 0.0, r.entre(0.4, 0.7));
                bas.apparence.eclat = Some(0.35);
                bas.apparence.taille = Some(r.entre(0.85, 0.92));
                etapes.push(bas);
                etapes.push(etape(r.entre(1.2, 2.0), 0.0, 0.0));
            }
            Evenement::Intrigue(f) => {
                if !r.chance(0.3 + 0.6 * f) {
                    return None;
                }
                let d = r.entre(0.6, 1.4) * vif;
                let mut a = etape(r.entre(0.5, 0.9), vers.0 * d, vers.1 * d);
                a.apparence.rayons = Some(r.entre(1.5, 2.2));
                a.apparence.vivacite = Some(r.entre(1.8, 3.0));
                a.apparence.etincelles = Some(0.9);
                etapes.push(a);
                etapes.push(etape(r.entre(1.0, 2.0), vers.0 * d * 0.8, vers.1 * d * 0.8));
                etapes.push(etape(0.8, 0.0, 0.0));
            }
        }
        self.dernier = t;
        Some(Geste { etapes })
    }

    /// Vie au repos ou pendant un effort : de temps en temps, un geste à elle.
    /// `reflechit` : elle réfléchit en ce moment. `endormie` : rien.
    pub fn spontane(
        &mut self,
        h: &Humeur,
        reflechit: bool,
        endormie: bool,
        t: f64,
    ) -> Option<Geste> {
        if endormie || t < self.prochain_spontane || t - self.dernier < ECART_REFLEXE {
            return None;
        }
        let r = &mut self.hasard;
        // Plus elle est vive, plus elle bouge souvent ; jamais en continu.
        let attente = r.entre(45.0, 150.0) * (1.4 - 0.8 * h.energie);
        self.prochain_spontane = t + attente as f64;
        self.dernier = t;
        let mut etapes = Vec::new();
        if reflechit {
            // Elle tourne doucement sur elle-même, rayons ramassés.
            let n = 6;
            let rayon = r.entre(0.35, 0.7);
            let sens = if r.chance(0.5) { 1.0 } else { -1.0 };
            for i in 1..=n {
                let a = sens * i as f32 / n as f32 * std::f32::consts::TAU;
                let mut e = etape(0.35, rayon * a.cos() - rayon, rayon * a.sin());
                e.apparence.rayons = Some(0.8);
                etapes.push(e);
            }
            etapes.push(etape(0.5, 0.0, 0.0));
        } else {
            match r.suivant() % 4 {
                0 => {
                    // S'étirer.
                    let mut a = etape(r.entre(0.8, 1.4), 0.0, -0.2);
                    a.apparence.taille = Some(r.entre(1.1, 1.22));
                    a.apparence.rayons = Some(r.entre(1.5, 2.2));
                    etapes.push(a);
                    let mut b = etape(r.entre(0.6, 1.0), 0.0, 0.1);
                    b.apparence.taille = Some(0.95);
                    etapes.push(b);
                    etapes.push(etape(0.8, 0.0, 0.0));
                }
                1 => {
                    // Dériver un peu, puis revenir.
                    let (x, y) = (r.entre(-1.2, 1.2), r.entre(-1.0, 1.0));
                    etapes.push(etape(r.entre(1.5, 3.0), x, y));
                    etapes.push(etape(r.entre(1.5, 3.0), 0.0, 0.0));
                }
                2 => {
                    // Scintiller.
                    let mut a = etape(r.entre(1.0, 2.0), 0.0, 0.0);
                    a.apparence.etincelles = Some(1.0);
                    a.apparence.vivacite = Some(r.entre(2.0, 3.5));
                    a.onde = r.chance(0.5);
                    etapes.push(a);
                    etapes.push(etape(1.0, 0.0, 0.0));
                }
                _ => {
                    // Respirer plus fort, cœur qui ondule.
                    let mut a = etape(r.entre(2.0, 3.5), 0.0, 0.0);
                    a.apparence.coeur = Some(r.entre(1.3, 1.8));
                    a.apparence.ondulation = Some(r.entre(2.0, 3.5));
                    etapes.push(a);
                    etapes.push(etape(1.0, 0.0, 0.0));
                }
            }
        }
        Some(Geste { etapes })
    }

    /// Le prochain geste spontané n'arrivera pas avant `t` (après un geste voulu).
    pub fn calmer(&mut self, t: f64) {
        self.dernier = t;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reagit_sans_s_agiter_sans_cesse() {
        let mut e = Elan::new(Hasard::new(7));
        let h = Humeur {
            energie: 0.9,
            ..Humeur::default()
        };
        let joie = Evenement::ReponseFinie {
            valence: 0.8,
            energie: 0.9,
        };
        let g = e.reagir(joie, &h, (-1.0, 0.0), 100.0).expect("contente");
        assert!(g.etapes.iter().any(|s| s.ecart.1 < 0.0 && s.onde));
        // Trop tôt : moment calme.
        assert!(e.reagir(Evenement::Echec, &h, (-1.0, 0.0), 102.0).is_none());
        let g = e.reagir(Evenement::Echec, &h, (-1.0, 0.0), 120.0).unwrap();
        assert!(g.etapes[0].ecart.1 > 0.0 && g.etapes[0].apparence.eclat < Some(0.5));
        // Tous les gestes restent dans le cadre des gestes.
        for t in 0..200 {
            for ev in [Evenement::Message, Evenement::Intrigue(1.0), joie] {
                if let Some(g) = e.reagir(ev, &h, (0.7, -0.7), 200.0 + t as f64 * 10.0) {
                    assert!(g.duree() <= crate::geste::DUREE_MAX);
                    assert!(g
                        .etapes
                        .iter()
                        .all(|s| s.ecart.0.abs() <= crate::geste::ECART_MAX
                            && s.ecart.1.abs() <= crate::geste::ECART_MAX));
                }
            }
        }
    }

    #[test]
    fn vit_au_repos_avec_des_moments_calmes() {
        let mut e = Elan::new(Hasard::new(3));
        let h = Humeur::default();
        let mut gestes = 0;
        let mut differents = std::collections::HashSet::new();
        for s in 0..3600 {
            if let Some(g) = e.spontane(&h, false, false, s as f64) {
                gestes += 1;
                differents.insert(format!("{:.2}", g.duree()));
            }
            assert!(e.spontane(&h, false, true, s as f64 + 0.5).is_none());
        }
        // Une heure : quelques dizaines de gestes au plus, jamais deux fois le même.
        assert!((15..=80).contains(&gestes), "{gestes}");
        assert!(differents.len() > gestes / 2);
    }
}
