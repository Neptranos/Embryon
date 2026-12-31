//! Les devinettes de l'assistant valent-elles leur coût, en ce moment ?
//!
//! Un pas avec devinette dure plus longtemps, mais écrit un token de plus quand elle est juste :
//! elle fait gagner du temps si la part de justes dépasse `durée avec / durée sans - 1`. Ce seuil
//! est mesuré sur la machine, pendant l'écriture. Un passage difficile à deviner ne coupe
//! l'assistant que quelques phrases : il réessaie ensuite.

/// Devinettes jugées avant de décider.
const ESSAI: f64 = 48.0;
/// Au-delà, les anciennes comptent deux fois moins : seul le passage en cours importe.
const FENETRE: f64 = 96.0;
/// Pas sans devinette avant un nouvel essai ; double à chaque échec de suite.
const PAUSE: u32 = 128;
const PAUSE_MAX: u32 = 512;
/// Seuil tant que les deux durées ne sont pas connues (mesuré sur RX 6900 XT : 0,39).
const SEUIL: f64 = 0.40;
/// Pas mesurés de chaque sorte avant de se fier aux durées.
const ASSEZ: u32 = 16;
/// Quand l'assistant réussit, il n'y a jamais de pas sans devinette : quelques-uns sont faits
/// exprès, 16 au début puis 8 tous les 512, pour connaître leur durée (moins de 1 % du temps).
const REMESURE: u32 = 512;

/// Durée moyenne d'une sorte de pas, qui suit lentement les changements.
#[derive(Default)]
struct Duree {
    moyenne: f64,
    vus: u32,
}

impl Duree {
    /// `memoire` : pas dont la moyenne se souvient.
    fn noter(&mut self, secondes: f64, memoire: u32) {
        self.vus = self.vus.saturating_add(1);
        // Un pas retardé par un autre programme ne doit pas fausser la suite.
        let s = if self.vus > ASSEZ {
            secondes.min(self.moyenne * 3.0)
        } else {
            secondes
        };
        self.moyenne += (s - self.moyenne) / f64::from(self.vus.min(memoire));
    }
}

#[derive(Default)]
pub(crate) struct Rentabilite {
    jugees: f64,
    justes: f64,
    avec: Duree,
    sans: Duree,
    /// Pas sans devinette qui restent avant de réessayer.
    pause: u32,
    prochaine: u32,
    /// Pas avec devinette depuis le dernier sans.
    depuis: u32,
}

impl Rentabilite {
    /// Une réponse commence : son texte n'a rien à voir avec le précédent, les durées si.
    pub(crate) fn commencer(&mut self) {
        self.jugees = 0.0;
        self.justes = 0.0;
        self.pause = 0;
        self.prochaine = PAUSE;
    }

    /// Faut-il deviner au prochain pas ?
    pub(crate) fn deviner(&self) -> bool {
        self.pause == 0
    }

    pub(crate) fn seuil(&self) -> f64 {
        if self.avec.vus < ASSEZ || self.sans.vus < ASSEZ || self.sans.moyenne <= 0.0 {
            return SEUIL;
        }
        (self.avec.moyenne / self.sans.moyenne - 1.0).clamp(0.2, 0.7)
    }

    /// Un pas sans devinette, alors que l'assistant aurait pu en faire une.
    pub(crate) fn sans_devinette(&mut self, secondes: f64) {
        self.depuis = 0;
        self.sans.noter(secondes, ASSEZ);
        self.pause = self.pause.saturating_sub(1);
    }

    pub(crate) fn avec_devinette(&mut self, secondes: f64) {
        self.depuis += 1;
        self.avec.noter(secondes, 64);
    }

    /// La devinette a été jugée.
    pub(crate) fn juger(&mut self, juste: bool) {
        self.jugees += 1.0;
        self.justes += f64::from(u8::from(juste));
        if self.jugees < ESSAI {
            return;
        }
        let part = self.justes / self.jugees;
        // Marge du hasard : 20 justes sur 51 ne prouvent pas qu'on est sous 0,40.
        let hasard = (part * (1.0 - part) / self.jugees).sqrt();
        if part + hasard < self.seuil() {
            self.pause = self.prochaine.max(PAUSE);
            self.prochaine = (self.pause * 2).min(PAUSE_MAX);
            self.jugees = 0.0;
            self.justes = 0.0;
        } else if self.jugees >= FENETRE {
            self.jugees /= 2.0;
            self.justes /= 2.0;
            self.prochaine = PAUSE;
        }
        if self.pause == 0 && self.sans.vus < ASSEZ {
            self.pause = ASSEZ - self.sans.vus;
        } else if self.pause == 0 && self.depuis >= REMESURE {
            self.pause = ASSEZ / 2;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Écrit `pas` pas où une devinette sur `sur` est juste `justes` fois ; rend ceux devinés.
    fn ecrire(r: &mut Rentabilite, pas: u32, justes: u32, sur: u32, avec: f64) -> u32 {
        let mut devines = 0;
        for i in 0..pas {
            if r.deviner() {
                devines += 1;
                r.avec_devinette(avec);
                r.juger(i * justes % sur < justes);
            } else {
                r.sans_devinette(0.018);
            }
        }
        devines
    }

    #[test]
    fn un_mauvais_debut_ne_coupe_pas_l_assistant() {
        let mut r = Rentabilite::default();
        r.commencer();
        for i in 0..51 {
            r.juger(i * 20 % 51 < 20);
        }
        assert!(r.pause <= ASSEZ, "20 sur 51 : dans la marge du hasard");
    }

    #[test]
    fn il_reessaie_apres_un_passage_difficile() {
        let mut r = Rentabilite::default();
        r.commencer();
        let devines = ecrire(&mut r, 2_000, 1, 10, 0.025);
        assert!((100..400).contains(&devines), "{devines}");
        // Le texte redevient facile : l'assistant revient et reste.
        ecrire(&mut r, 600, 6, 10, 0.025);
        assert!(ecrire(&mut r, 500, 6, 10, 0.025) >= 492);
        assert_eq!(r.prochaine, PAUSE);
    }

    /// Un assistant qui réussit toujours connaît quand même son vrai seuil, presque sans perte.
    #[test]
    fn le_seuil_se_mesure_meme_sans_echec() {
        let mut r = Rentabilite::default();
        r.commencer();
        let devines = ecrire(&mut r, 5_000, 6, 10, 0.0243);
        assert!((r.seuil() - 0.35).abs() < 0.01, "{}", r.seuil());
        assert!((4_900..5_000).contains(&devines), "{devines}");
    }

    #[test]
    fn le_seuil_vient_des_durees_mesurees() {
        let mut r = Rentabilite::default();
        assert_eq!(r.seuil(), SEUIL);
        for _ in 0..50 {
            r.sans_devinette(0.018);
            r.avec_devinette(0.0243);
        }
        assert!((r.seuil() - 0.35).abs() < 0.01, "{}", r.seuil());
        // Un pas retardé par un autre programme ne le déplace presque pas.
        r.avec_devinette(2.0);
        assert!(r.seuil() < 0.45, "{}", r.seuil());
        // Devinette trop chère ici : une part de 45 % n'y suffit plus.
        for _ in 0..200 {
            r.avec_devinette(0.030);
        }
        r.commencer();
        assert!(ecrire(&mut r, 400, 45, 100, 0.030) < 400);
    }
}
