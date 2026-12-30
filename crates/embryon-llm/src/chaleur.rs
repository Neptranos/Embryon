//! Dernier recours contre la chaleur : à 100 °C de point chaud, le calcul souffle un instant
//! entre deux lots, et la fenêtre le dit (demande de Jérémie, 30/12).
//!
//! Rien ne change dans les réponses : mêmes calculs, mêmes mots, un peu plus tard. En dessous
//! du seuil, rien n'est ralenti. La carte n'est regardée que pendant un calcul.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use embryon_core::adl::PointChaud;

/// Point chaud à partir duquel le calcul s'arrête un instant.
const SEUIL: i32 = 100;
/// Il reprend quand la carte est redescendue d'autant.
const ECART: i32 = 3;
/// Entre deux lectures. Un lot de lecture dure environ 0,2 s.
const PAS: Duration = Duration::from_millis(50);
/// Une pause plus longue ne sert à rien : la chaleur vient d'un autre programme.
const PAUSE_MAX: Duration = Duration::from_secs(3);
/// Travail laissé après une pause sans effet, pour qu'une réponse finisse toujours.
const REPRISE: Duration = Duration::from_secs(1);
/// Sans pause depuis ce temps, la vitesse est redevenue normale.
const CALME: Duration = Duration::from_secs(3);
/// Sans calcul depuis ce temps, il n'y a plus rien à surveiller.
const REPOS: Duration = Duration::from_secs(1);

/// Décide des pauses, sans horloge ni carte : `t` est le temps écoulé.
struct Regulateur {
    seuil: i32,
    /// Début de la pause en cours.
    pause: Option<Duration>,
    /// Fin de la dernière pause.
    fin: Option<Duration>,
    /// Pas de pause avant ce moment.
    reprise: Duration,
    /// Il faut le dire à l'écran.
    ralenti: bool,
}

impl Regulateur {
    fn new(seuil: i32) -> Self {
        Self {
            seuil,
            pause: None,
            fin: None,
            reprise: Duration::ZERO,
            ralenti: false,
        }
    }

    /// Tient compte d'une lecture. Sans température, jamais de pause.
    fn noter(&mut self, degres: Option<i32>, t: Duration) {
        match (self.pause, degres) {
            (None, Some(d)) if d >= self.seuil && t >= self.reprise => {
                self.pause = Some(t);
                self.ralenti = true;
            }
            (Some(debut), d) => {
                let assez = d.is_none_or(|d| d <= self.seuil - ECART);
                if assez || t - debut >= PAUSE_MAX {
                    self.pause = None;
                    self.fin = Some(t);
                    self.reprise = if assez { t } else { t + REPRISE };
                }
            }
            _ => {}
        }
        if self.pause.is_none() && self.fin.is_none_or(|f| t - f >= CALME) {
            self.ralenti = false;
        }
    }

    /// Plus aucun calcul : rien n'est ralenti.
    fn reposer(&mut self) {
        *self = Self::new(self.seuil);
    }
}

type Avertir = Box<dyn Fn(bool) + Send>;

struct Garde {
    /// Dernier signe d'un calcul.
    actif: Mutex<Instant>,
    reveil: Condvar,
    pause: AtomicBool,
    avertir: Mutex<Option<Avertir>>,
}

/// La garde, si la température se lit. Une seule carte, donc une seule garde.
static GARDE: OnceLock<Option<Arc<Garde>>> = OnceLock::new();

/// Seuil en vigueur. `EMBRYON_CHALEUR` le baisse pour un essai, sans jamais le monter.
fn seuil() -> i32 {
    std::env::var("EMBRYON_CHALEUR")
        .ok()
        .and_then(|v| v.trim().parse::<i32>().ok())
        .map_or(SEUIL, |s| s.clamp(50, SEUIL))
}

/// La température de la carte se lit, et le calcul ralentira si besoin.
pub fn lisible() -> bool {
    matches!(GARDE.get(), Some(Some(_)))
}

/// Commence à surveiller la carte, si sa température se lit. `avertir(true)` quand le calcul
/// ralentit, `avertir(false)` quand il reprend.
pub fn surveiller(avertir: impl Fn(bool) + Send + 'static) {
    let garde = GARDE.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel();
        let garde = Arc::new(Garde {
            actif: Mutex::new(Instant::now()),
            reveil: Condvar::new(),
            pause: AtomicBool::new(false),
            avertir: Mutex::new(None),
        });
        let g = Arc::clone(&garde);
        std::thread::Builder::new()
            .name("embryon-chaleur".into())
            .spawn(move || {
                let carte = PointChaud::ouvrir();
                let premier = carte.as_ref().and_then(PointChaud::lire);
                let _ = tx.send(premier);
                if let (Some(carte), Some(_)) = (carte, premier) {
                    veiller(&g, &carte);
                }
            })
            .ok()?;
        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Some(d)) => {
                tracing::info!("point chaud de la carte : {d} °C, pause à {} °C", seuil());
                Some(garde)
            }
            _ => {
                tracing::warn!("point chaud illisible : aucune pause si la carte chauffe trop");
                None
            }
        }
    });
    if let Some(g) = garde {
        *g.avertir.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(avertir));
    }
}

fn veiller(g: &Garde, carte: &PointChaud) {
    let t0 = Instant::now();
    let mut r = Regulateur::new(seuil());
    let mut dit = false;
    let mut pic = 0;
    let mut arret = Duration::ZERO;
    let mut avant = Instant::now();
    loop {
        let actif = *g.actif.lock().unwrap_or_else(|e| e.into_inner());
        let repos = actif.elapsed() >= REPOS;
        if repos {
            r.reposer();
        } else {
            let d = carte.lire();
            pic = pic.max(d.unwrap_or(0));
            r.noter(d, t0.elapsed());
        }
        if g.pause.load(Ordering::SeqCst) {
            arret += avant.elapsed();
        }
        avant = Instant::now();
        g.pause.store(r.pause.is_some(), Ordering::SeqCst);
        if r.ralenti != dit {
            dit = r.ralenti;
            if dit {
                tracing::warn!("carte à {pic} °C : le calcul ralentit");
            } else {
                tracing::info!(
                    "vitesse normale : pic {pic} °C, {:.1} s de pause",
                    arret.as_secs_f32()
                );
                (pic, arret) = (0, Duration::ZERO);
            }
            if let Some(f) = &*g.avertir.lock().unwrap_or_else(|e| e.into_inner()) {
                f(dit);
            }
        }
        if repos {
            let a = g.actif.lock().unwrap_or_else(|e| e.into_inner());
            // Un calcul a pu commencer entre-temps : le verrou empêche de le manquer.
            drop(g.reveil.wait_while(a, |a| a.elapsed() >= REPOS));
            avant = Instant::now();
            pic = 0;
        } else {
            std::thread::sleep(PAS);
        }
    }
}

/// À appeler avant chaque calcul : attend si la carte est trop chaude, sauf `stop`.
pub(crate) fn souffler(stop: Option<&AtomicBool>) {
    let Some(Some(g)) = GARDE.get() else { return };
    loop {
        {
            let mut a = g.actif.lock().unwrap_or_else(|e| e.into_inner());
            let dormait = a.elapsed() >= REPOS;
            *a = Instant::now();
            if dormait {
                g.reveil.notify_one();
            }
        }
        if !g.pause.load(Ordering::SeqCst) || stop.is_some_and(|s| s.load(Ordering::SeqCst)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn sous_le_seuil_rien_ne_ralentit() {
        let mut r = Regulateur::new(100);
        for (i, d) in [60, 85, 97, 99, 99].into_iter().enumerate() {
            r.noter(Some(d), ms(50 * i as u64));
            assert!(r.pause.is_none() && !r.ralenti);
        }
    }

    #[test]
    fn pause_a_cent_puis_reprise_et_avertissement_retire() {
        let mut r = Regulateur::new(100);
        r.noter(Some(101), ms(0));
        assert!(r.pause.is_some() && r.ralenti);
        r.noter(Some(98), ms(50));
        assert!(r.pause.is_some(), "pas encore assez refroidie");
        r.noter(Some(97), ms(100));
        assert!(r.pause.is_none(), "elle reprend");
        assert!(r.ralenti, "l'avertissement ne clignote pas");
        r.noter(Some(100), ms(300));
        r.noter(Some(95), ms(400));
        r.noter(Some(95), ms(3300));
        assert!(r.ralenti);
        r.noter(Some(95), ms(3400));
        assert!(!r.ralenti, "vitesse normale depuis 3 s");
    }

    /// Un jeu chauffe la carte : attendre n'y change rien, la réponse avance quand même.
    #[test]
    fn une_chaleur_venue_d_ailleurs_ne_bloque_jamais() {
        let mut r = Regulateur::new(100);
        let travail = (0..1200)
            .filter(|i| {
                r.noter(Some(104), ms(50 * i));
                r.pause.is_none()
            })
            .count();
        assert!((250..400).contains(&travail), "{travail} sur 1200");
        assert!(r.ralenti);
    }

    #[test]
    fn sans_lecture_ou_sans_calcul_pas_de_pause() {
        let mut r = Regulateur::new(100);
        r.noter(None, ms(0));
        assert!(r.pause.is_none());
        r.noter(Some(103), ms(50));
        r.noter(None, ms(100));
        assert!(r.pause.is_none(), "lecture perdue : elle reprend");
        r.noter(Some(103), ms(150));
        r.reposer();
        assert!(r.pause.is_none() && !r.ralenti);
    }

    /// Sans carte lisible, l'appel ne coûte rien et n'attend jamais.
    #[test]
    fn souffler_sans_garde_ne_bloque_pas() {
        let t = Instant::now();
        (0..1000).for_each(|_| souffler(None));
        assert!(t.elapsed() < ms(500));
    }
}
