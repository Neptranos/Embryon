//! Temps où le programme entier était suspendu (carte mise en pause pour refroidir).
//!
//! Un fil bat toutes les 50 ms : un long trou entre deux battements est une pause, que les
//! mesures de vitesse retirent.

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const BATTEMENT: Duration = Duration::from_millis(50);
/// Au-delà, ce n'est plus un simple retard du système. Les pauses durent environ 2 s.
const TROU: Duration = Duration::from_millis(500);

struct Coeur {
    dernier: Instant,
    total: Duration,
}

impl Coeur {
    fn battre(&mut self, maintenant: Instant) -> Duration {
        let trou = maintenant.saturating_duration_since(self.dernier);
        if trou > TROU {
            self.total += trou - BATTEMENT;
        }
        self.dernier = maintenant;
        self.total
    }
}

/// Secondes de pause depuis le premier appel, qui démarre la mesure.
pub fn total() -> f64 {
    static COEUR: OnceLock<Mutex<Coeur>> = OnceLock::new();
    let mut nouveau = false;
    let coeur = COEUR.get_or_init(|| {
        nouveau = true;
        Mutex::new(Coeur {
            dernier: Instant::now(),
            total: Duration::ZERO,
        })
    });
    let battre = move || {
        coeur
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .battre(Instant::now())
    };
    if nouveau {
        std::thread::spawn(move || loop {
            std::thread::sleep(BATTEMENT);
            battre();
        });
    }
    // Battre aussi ici : juste après une pause, le fil n'a pas forcément déjà repris.
    battre().as_secs_f64()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seuls_les_longs_trous_comptent() {
        let t = Instant::now();
        let mut c = Coeur {
            dernier: t,
            total: Duration::ZERO,
        };
        let ms = Duration::from_millis;
        c.battre(t + ms(60));
        c.battre(t + ms(400));
        assert_eq!(c.battre(t + ms(450)), Duration::ZERO);
        assert_eq!(c.battre(t + ms(2500)), ms(2000));
        assert_eq!(c.battre(t + ms(2550)), ms(2000));
    }
}
