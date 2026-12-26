//! Couper la parole d'Embryon : décision, indépendante de l'audio (testable).
//!
//! Dès qu'une voix se fait entendre pendant qu'elle parle, elle **suspend** sa phrase.
//! Une fois le haut-parleur muet, ce que le micro capte ne peut plus être son écho :
//! si la voix continue, c'est quelqu'un, et elle se tait pour de bon ; sinon, elle
//! reprend où elle en était. Cela marche avec ou sans casque, avec ou sans empreinte.

/// Ce qu'il faut faire du son en cours.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Geste {
    Rien,
    /// Suspendre la lecture, le temps d'écouter.
    Suspendre,
    /// Fausse alerte : reprendre où elle en était.
    Reprendre,
    /// Quelqu'un lui parle : se taire.
    Couper,
}

/// Ce que l'empreinte vocale dit de la voix entendue.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Voix {
    /// Pas d'empreinte : toute voix compte.
    Inconnue,
    /// Encore trop courte pour être comparée.
    TropCourte,
    Jeremie,
    Autre,
}

/// Parole continue avant de suspendre (s).
const DEBUT_S: f32 = 0.1;
/// Queue du haut-parleur après la suspension (tampon audio, casque sans fil) (s).
const QUEUE_S: f32 = 0.2;
/// Parole entendue haut-parleur muet qui confirme (s).
const CONFIRME_S: f32 = 0.2;
/// Sans parole confirmée, elle reprend après ce délai : le temps de transcrire un
/// « stop » très court, fini avant la confirmation (s).
const ATTENTE_S: f32 = 1.1;
/// Voix qui n'est pas celle de Jérémie : délai avant de reprendre malgré elle (s).
const AUTRE_S: f32 = 1.2;
/// Fausses alertes tolérées par réponse avant de ne plus suspendre.
const FAUSSES_MAX: u32 = 2;
/// Silence d'Embryon après lequel ce qu'elle dit est une nouvelle réponse (s).
const NOUVELLE_S: f32 = 1.0;

#[derive(Debug, Default)]
pub struct Coupure {
    parole: f32,
    /// Depuis quand la lecture est suspendue.
    suspendue: Option<f32>,
    confirmee: f32,
    fausses: u32,
    /// Depuis quand elle se tait.
    muette: f32,
}

impl Coupure {
    /// Elle s'est tue.
    pub fn repartir(&mut self) {
        *self = Self::default();
    }

    pub fn est_suspendue(&self) -> bool {
        self.suspendue.is_some()
    }

    /// `dt` secondes de son viennent d'arriver. `joue` : une phrase est en cours de
    /// lecture (même suspendue) ; `parole` : une voix est détectée en ce moment.
    pub fn avancer(
        &mut self,
        dt: f32,
        joue: bool,
        parole: bool,
        voix: impl FnOnce() -> Voix,
    ) -> Geste {
        if !joue {
            self.parole = 0.0;
            self.muette += dt;
            if self.muette >= NOUVELLE_S {
                self.fausses = 0;
            }
            if self.suspendue.take().is_some() {
                return Geste::Reprendre;
            }
            return Geste::Rien;
        }
        self.muette = 0.0;
        let Some(depuis) = self.suspendue.as_mut() else {
            self.parole = if parole { self.parole + dt } else { 0.0 };
            if self.parole >= DEBUT_S && self.fausses < FAUSSES_MAX {
                self.suspendue = Some(0.0);
                self.confirmee = 0.0;
                return Geste::Suspendre;
            }
            return Geste::Rien;
        };
        *depuis += dt;
        let depuis = *depuis;
        if depuis > QUEUE_S && parole {
            self.confirmee += dt;
            if self.confirmee >= CONFIRME_S {
                match voix() {
                    Voix::Inconnue | Voix::Jeremie => {
                        self.repartir();
                        return Geste::Couper;
                    }
                    Voix::Autre if self.confirmee >= AUTRE_S => return self.fausse_alerte(),
                    // On attend d'en entendre plus.
                    Voix::Autre | Voix::TropCourte => return Geste::Rien,
                }
            }
        }
        if !parole && depuis >= ATTENTE_S + self.confirmee {
            return self.fausse_alerte();
        }
        Geste::Rien
    }

    fn fausse_alerte(&mut self) -> Geste {
        self.fausses += 1;
        self.suspendue = None;
        self.parole = 0.0;
        Geste::Reprendre
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Joue un scénario par pas de 50 ms ; rend les gestes et leur moment.
    fn jouer(
        c: &mut Coupure,
        duree: f32,
        voix: Voix,
        parole: impl Fn(f32, bool) -> bool,
    ) -> Vec<(f32, Geste)> {
        let mut out = Vec::new();
        let mut t = 0.0;
        while t < duree {
            t += 0.05;
            let p = parole(t, c.est_suspendue());
            match c.avancer(0.05, true, p, || voix) {
                Geste::Rien => {}
                g => {
                    out.push((t, g));
                    if g == Geste::Couper {
                        break;
                    }
                }
            }
        }
        out
    }

    #[test]
    fn il_parle_elle_se_tait() {
        for v in [Voix::Inconnue, Voix::Jeremie] {
            let g = jouer(&mut Coupure::default(), 3.0, v, |_, _| true);
            assert_eq!(g[0].1, Geste::Suspendre);
            assert!(g[0].0 < 0.2, "silence presque immédiat : {g:?}");
            assert_eq!(g[1].1, Geste::Couper);
            assert!(g[1].0 < 0.7, "{g:?}");
        }
    }

    #[test]
    fn son_propre_echo_ne_la_coupe_pas() {
        // L'écho s'arrête 150 ms après la suspension, et revient à la reprise.
        let mut c = Coupure::default();
        let muet = std::cell::Cell::new(0.0f32);
        let g = jouer(&mut c, 12.0, Voix::Inconnue, |_, suspendue| {
            muet.set(if suspendue { muet.get() + 0.05 } else { 0.0 });
            muet.get() < 0.15
        });
        assert!(g.iter().all(|(_, g)| *g != Geste::Couper), "{g:?}");
        assert_eq!(g.len(), 4, "deux fausses alertes, puis plus rien : {g:?}");
    }

    #[test]
    fn la_tele_ne_la_coupe_pas() {
        let g = jouer(&mut Coupure::default(), 10.0, Voix::Autre, |_, _| true);
        assert!(g.iter().all(|(_, g)| *g != Geste::Couper));
    }

    #[test]
    fn un_mot_court_laisse_le_temps_de_le_transcrire() {
        // « Stop » : 0,3 s de voix. Elle reste suspendue plus d'une seconde.
        let g = jouer(&mut Coupure::default(), 3.0, Voix::Inconnue, |t, _| t < 0.3);
        assert_eq!(g.len(), 2);
        assert!(g[1].0 - g[0].0 > 1.0 && g[1].1 == Geste::Reprendre, "{g:?}");
    }

    /// Deux bruits pendant une réponse ne la rendent pas sourde pour toutes les suivantes.
    #[test]
    fn les_fausses_alertes_s_oublient_a_la_reponse_suivante() {
        let mut c = Coupure::default();
        let bruits = jouer(&mut c, 8.0, Voix::Inconnue, |_, suspendue| !suspendue);
        assert_eq!(bruits.len(), 4, "{bruits:?}");
        // Entre deux phrases d'une même réponse : toujours prudente.
        for _ in 0..6 {
            c.avancer(0.05, false, false, || Voix::Inconnue);
        }
        assert!(jouer(&mut c, 2.0, Voix::Inconnue, |_, _| true).is_empty());
        // Réponse suivante : il peut de nouveau lui couper la parole.
        for _ in 0..30 {
            c.avancer(0.05, false, false, || Voix::Inconnue);
        }
        let g = jouer(&mut c, 2.0, Voix::Inconnue, |_, _| true);
        assert_eq!(g.last().map(|g| g.1), Some(Geste::Couper), "{g:?}");
    }
}
