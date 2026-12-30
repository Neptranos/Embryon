//! Dernier recours contre la chaleur : à 100 °C de point chaud, le calcul souffle un instant
//! entre deux lots, et la fenêtre le dit (demande de Jérémie, 30/12).
//!
//! Rien ne change dans les réponses : mêmes calculs, mêmes mots, un peu plus tard. En dessous
//! du seuil, rien n'est ralenti. La carte n'est regardée que pendant un calcul.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use embryon_core::adl::PointChaud;

/// Point chaud à partir duquel le calcul s'arrête un instant.
const SEUIL: i32 = 100;
/// Il reprend quand la carte est redescendue d'autant.
const ECART: i32 = 6;
/// Le thermomètre a un peu de retard : une fois ralenti, on s'arrête d'autant de degrés plus tôt
/// que le sommet d'avant a dépassé le seuil, sans aller plus loin que ceci.
const AVANCE_MAX: i32 = 12;
/// Entre deux lectures. Un lot de lecture dure environ 0,2 s.
const PAS: Duration = Duration::from_millis(50);
/// La carte est chaude : une lecture y gagne 15 degrés en 0,2 s.
const PAS_CHAUD: Duration = Duration::from_millis(20);
/// Une pause plus longue ne sert à rien : la chaleur vient d'un autre programme.
const PAUSE_MAX: Duration = Duration::from_secs(3);
/// Une température plus vieille ne dit plus rien.
const PERIMEE: Duration = Duration::from_millis(300);
/// Travail laissé après une pause sans effet, pour qu'une réponse finisse toujours.
const REPRISE: Duration = Duration::from_secs(1);
/// Sans pause depuis ce temps, la vitesse est redevenue normale.
const CALME: Duration = Duration::from_secs(5);
/// Sans calcul depuis ce temps, il n'y a plus rien à surveiller.
const REPOS: Duration = Duration::from_secs(1);

/// Lecture perdue depuis ce temps : le dire, et rouvrir le thermomètre (le pilote a pu repartir).
const PERDUE: Duration = Duration::from_secs(2);

/// Le seuil doux freine peu à peu sur ces derniers degrés, au lieu d'arrêter puis de reprendre.
const BANDE: f32 = 4.0;
/// Attente par durée de travail, une fois le seuil doux atteint.
const FREIN: f32 = 2.0;
/// Les pensées de fond n'ont personne qui attend : elles freinent plus tôt.
const FOND: i32 = 10;
/// Attente douce qui vaut d'être dite à l'écran, si elle se répète sans retour au calme.
const SENSIBLE: Duration = Duration::from_secs(1);
/// À moins de tant de degrés du seuil doux, une lecture se calcule couche par couche : elle peut
/// s'arrêter en une dizaine de millisecondes, au lieu d'attendre la fin du lot. Seulement avec
/// le seuil doux : au PC (30/12), la puce chauffe de 30 degrés en 0,16 s, plus vite que son
/// thermomètre ne le montre, et la lecture y perdait sans que le pic baisse.
const PROCHE: i32 = 20;

/// Ce que la carte va faire. La lecture calcule bien plus à la fois que l'écriture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Travail {
    Lecture,
    Ecriture,
}

/// Attente après `travail`, à `d` degrés, pour rester sous `cible`.
fn attente_douce(cible: i32, d: i32, travail: Duration) -> Duration {
    let trop = (d as f32 - (cible as f32 - BANDE)) / BANDE;
    travail.mul_f32(trop.clamp(0.0, 2.0) * FREIN)
}

/// Ce que la fenêtre doit montrer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Etat {
    Normale,
    /// La carte est trop chaude, le calcul ralentit.
    Ralentie,
    /// La température ne se lit plus : rien ne ralentira.
    Illisible,
}

/// Décide des pauses, sans horloge ni carte : `t` est le temps écoulé.
struct Regulateur {
    seuil: i32,
    /// Début de la pause en cours.
    pause: Option<Duration>,
    /// Fin de la dernière pause.
    fin: Option<Duration>,
    /// Pas de pause avant ce moment.
    reprise: Duration,
    /// Plus haute température depuis la dernière reprise.
    sommet: i32,
    /// Degrés d'avance sur le seuil, tant qu'elle est ralentie. Mesuré le 30/12 sans avance :
    /// les sommets grimpaient à chaque reprise, jusqu'à 9 degrés au-dessus du seuil.
    avance: i32,
    /// Il faut le dire à l'écran.
    ralenti: bool,
    /// Première lecture manquée de la série en cours.
    sans: Option<Duration>,
    /// Attente douce de la série en cours.
    doux: Duration,
}

impl Regulateur {
    fn new(seuil: i32) -> Self {
        Self {
            seuil,
            pause: None,
            fin: None,
            reprise: Duration::ZERO,
            sommet: 0,
            avance: 0,
            ralenti: false,
            sans: None,
            doux: Duration::ZERO,
        }
    }

    /// Compte une attente douce : sensible, elle se dit comme une pause.
    fn souffle(&mut self, us: i32, t: Duration) {
        if us <= 0 {
            return;
        }
        self.doux += Duration::from_micros(us as u64);
        self.fin = Some(t);
        self.ralenti |= self.doux >= SENSIBLE;
    }

    fn etat(&self, t: Duration) -> Etat {
        if self.sans.is_some_and(|s| t - s >= PERDUE) {
            Etat::Illisible
        } else if self.ralenti {
            Etat::Ralentie
        } else {
            Etat::Normale
        }
    }

    /// Tient compte d'une lecture. Sans température, jamais de pause.
    fn noter(&mut self, degres: Option<i32>, t: Duration) {
        self.sans = degres.is_none().then(|| self.sans.unwrap_or(t));
        self.sommet = self.sommet.max(degres.unwrap_or(0));
        let arret = self.seuil - self.avance;
        match (self.pause, degres) {
            (None, Some(d)) if d >= arret && t >= self.reprise => {
                self.pause = Some(t);
                self.ralenti = true;
            }
            (Some(debut), d) => {
                let assez = d.is_none_or(|d| d <= arret - ECART);
                if assez || t - debut >= PAUSE_MAX {
                    self.pause = None;
                    self.fin = Some(t);
                    // Refroidie, mais pas assez : elle vient de son travail, pas d'un autre.
                    let utile = d.is_some_and(|d| d < self.seuil - ECART);
                    self.reprise = if assez || utile { t } else { t + REPRISE };
                    let trop = self.sommet - self.seuil;
                    let pas = if trop > 0 { trop } else { -1 };
                    self.avance = (self.avance + pas).clamp(0, AVANCE_MAX);
                    self.sommet = d.unwrap_or(0);
                }
            }
            _ => {}
        }
        if self.pause.is_none() && self.fin.is_none_or(|f| t - f >= CALME) {
            self.ralenti = false;
            self.avance = 0;
            self.sommet = 0;
            self.doux = Duration::ZERO;
        }
    }

    /// Plus aucun calcul : rien n'est ralenti. Un thermomètre perdu le reste.
    fn reposer(&mut self) {
        let sans = self.sans;
        *self = Self::new(self.seuil);
        self.sans = sans;
    }
}

type Avertir = Box<dyn Fn(Etat) + Send>;

struct Garde {
    /// Dernier signe d'un calcul.
    actif: Mutex<Instant>,
    reveil: Condvar,
    pause: AtomicBool,
    ralenti: AtomicBool,
    avertir: Mutex<Option<Avertir>>,
    /// Dernière température lue, 0 si aucune, et son heure (millisecondes depuis `debut`).
    degres: AtomicI32,
    lue: AtomicU64,
    debut: Instant,
    /// Seuil doux, 0 s'il est éteint.
    doux: i32,
    /// À partir d'ici, une lecture se calcule par tranches.
    proche: i32,
    /// Le lot en cours est une lecture ; une pensée de fond.
    lecture: AtomicBool,
    fond: AtomicBool,
    /// Début du calcul en cours.
    travail: Mutex<Instant>,
    /// Attente douce pas encore comptée, en microsecondes.
    souffle: AtomicI32,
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

/// Seuil doux. `EMBRYON_CHALEUR_DOUCE` le remplace pour un essai.
fn seuil_doux(regle: i32) -> Option<i32> {
    let s = std::env::var("EMBRYON_CHALEUR_DOUCE")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(regle);
    (s > 0).then(|| s.clamp(70, SEUIL))
}

/// La température de la carte se lit, et le calcul ralentira si besoin.
pub fn lisible() -> bool {
    matches!(GARDE.get(), Some(Some(_)))
}

/// Un seuil doux est allumé : les lectures doivent pouvoir s'arrêter entre deux couches.
pub(crate) fn par_couches() -> bool {
    matches!(GARDE.get(), Some(Some(g)) if g.doux > 0)
}

/// Commence à surveiller la carte, si sa température se lit. `avertir` reçoit chaque changement.
/// `doux` : seuil du freinage doux, 0 pour l'éteindre.
pub fn surveiller(doux: i32, avertir: impl Fn(Etat) + Send + 'static) {
    surveiller_avec(
        || {
            let carte = PointChaud::ouvrir()?;
            Some(Box::new(move || carte.lire()) as Thermometre)
        },
        doux,
        avertir,
    );
}

/// Rend le point chaud, ou rien si la lecture échoue.
#[doc(hidden)]
pub type Thermometre = Box<dyn Fn() -> Option<i32>>;

/// Comme [`surveiller`], avec un autre thermomètre : pour les tests sans carte.
#[doc(hidden)]
pub fn surveiller_avec(
    ouvrir: fn() -> Option<Thermometre>,
    doux: i32,
    avertir: impl Fn(Etat) + Send + 'static,
) {
    let doux = seuil_doux(doux);
    let garde = GARDE.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel();
        let garde = Arc::new(Garde {
            actif: Mutex::new(Instant::now()),
            reveil: Condvar::new(),
            pause: AtomicBool::new(false),
            ralenti: AtomicBool::new(false),
            avertir: Mutex::new(None),
            degres: AtomicI32::new(0),
            lue: AtomicU64::new(0),
            debut: Instant::now(),
            doux: doux.unwrap_or(0),
            proche: doux.unwrap_or_else(seuil) - PROCHE,
            lecture: AtomicBool::new(false),
            fond: AtomicBool::new(false),
            travail: Mutex::new(Instant::now()),
            souffle: AtomicI32::new(0),
        });
        let g = Arc::clone(&garde);
        std::thread::Builder::new()
            .name("embryon-chaleur".into())
            .spawn(move || {
                let carte = ouvrir();
                let premier = carte.as_ref().and_then(|c| c());
                let _ = tx.send(premier);
                if let (Some(carte), Some(_)) = (carte, premier) {
                    veiller(&g, carte, ouvrir);
                }
            })
            .ok()?;
        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Some(d)) => {
                tracing::info!(
                    "point chaud de la carte : {d} °C, pause à {} °C, freinage doux : {doux:?}",
                    seuil()
                );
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

fn veiller(g: &Garde, carte: Thermometre, ouvrir: fn() -> Option<Thermometre>) {
    let mut carte = Some(carte);
    let mut essai = Instant::now();
    let t0 = Instant::now();
    let mut r = Regulateur::new(seuil());
    let mut dit = Etat::Normale;
    let mut pic = 0;
    let mut arret = Duration::ZERO;
    let mut avant = Instant::now();
    loop {
        let actif = *g.actif.lock().unwrap_or_else(|e| e.into_inner());
        // Un court silence entre deux calculs n'efface pas l'avertissement : il clignoterait.
        let repos = actif.elapsed() >= if r.ralenti { CALME } else { REPOS };
        if repos {
            r.reposer();
        } else {
            let d = carte.as_ref().and_then(|c| c());
            if dit == Etat::Illisible && d.is_none() && essai.elapsed() >= 2 * PERDUE {
                carte = ouvrir();
                essai = Instant::now();
            }
            pic = pic.max(d.unwrap_or(0));
            r.noter(d, t0.elapsed());
            g.degres.store(d.unwrap_or(0), Ordering::SeqCst);
            g.lue
                .store(g.debut.elapsed().as_millis() as u64, Ordering::SeqCst);
            r.souffle(g.souffle.swap(0, Ordering::SeqCst), t0.elapsed());
        }
        if g.pause.load(Ordering::SeqCst) {
            arret += avant.elapsed();
        }
        avant = Instant::now();
        g.pause.store(r.pause.is_some(), Ordering::SeqCst);
        g.ralenti.store(r.ralenti, Ordering::SeqCst);
        let etat = r.etat(t0.elapsed());
        if etat != dit {
            dit = etat;
            if dit == Etat::Ralentie {
                tracing::warn!("carte à {pic} °C : le calcul ralentit");
            } else if dit == Etat::Illisible {
                tracing::warn!("point chaud perdu en route : aucune pause possible");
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
            let chaud = g.degres.load(Ordering::SeqCst) >= g.proche - PROCHE;
            std::thread::sleep(if chaud { PAS_CHAUD } else { PAS });
        }
    }
}

/// Le calcul est ralenti : ne pas préparer un lot pendant que le précédent chauffe encore.
pub(crate) fn ralentit() -> bool {
    matches!(GARDE.get(), Some(Some(g)) if g.ralenti.load(Ordering::SeqCst))
}

/// llama.cpp demande, avant chaque nœud d'un calcul (`avant`), s'il doit s'y arrêter, puis rend
/// la main une fois la carte arrivée là. Mêmes calculs, mêmes résultats.
pub(crate) fn tranche(nom: impl FnOnce() -> bool, avant: bool) -> bool {
    let Some(Some(g)) = GARDE.get() else {
        return !avant;
    };
    if avant {
        return g.lecture.load(Ordering::Relaxed)
            && g.degres.load(Ordering::Relaxed) >= g.proche
            && nom();
    }
    attendre(g, None);
    true
}

/// Après un repos ou un arrêt du programme, la dernière température ne vaut plus rien : en
/// attendre une neuve, le temps d'une lecture.
fn rafraichir(g: &Garde) {
    let perimee = || {
        let age =
            (g.debut.elapsed().as_millis() as u64).saturating_sub(g.lue.load(Ordering::SeqCst));
        age > PERIMEE.as_millis() as u64
    };
    if !perimee() {
        return;
    }
    {
        let mut a = g.actif.lock().unwrap_or_else(|e| e.into_inner());
        *a = Instant::now();
        g.reveil.notify_one();
    }
    let debut = Instant::now();
    while perimee() && debut.elapsed() < PAS {
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// À appeler avant chaque calcul : attend si la carte est trop chaude, sauf `stop`.
pub(crate) fn souffler(stop: Option<&AtomicBool>, travail: Travail, fond: bool) {
    let Some(Some(g)) = GARDE.get() else { return };
    g.lecture
        .store(travail == Travail::Lecture, Ordering::Relaxed);
    g.fond.store(fond, Ordering::Relaxed);
    attendre(g, stop);
}

fn attendre(g: &Garde, stop: Option<&AtomicBool>) {
    rafraichir(g);
    let debut = Instant::now();
    let verrou = || g.travail.lock().unwrap_or_else(|e| e.into_inner());
    // Un long repos avant ce calcul n'est pas du travail à compenser.
    let fait = verrou().elapsed().min(Duration::from_millis(100));
    let fond = g.fond.load(Ordering::Relaxed);
    let d = g.degres.load(Ordering::SeqCst);
    let douce = if g.doux > 0 && d > 0 {
        attente_douce(g.doux - if fond { FOND } else { 0 }, d, fait)
    } else {
        Duration::ZERO
    };
    loop {
        {
            let mut a = g.actif.lock().unwrap_or_else(|e| e.into_inner());
            let dormait = a.elapsed() >= REPOS;
            *a = Instant::now();
            if dormait {
                g.reveil.notify_one();
            }
        }
        // Un pilote figé ne doit pas figer la réponse avec lui.
        let pause = g.pause.load(Ordering::SeqCst) && debut.elapsed() < PAUSE_MAX + REPRISE;
        let reste = douce.saturating_sub(debut.elapsed());
        if !(pause || reste > Duration::ZERO) || stop.is_some_and(|s| s.load(Ordering::SeqCst)) {
            break;
        }
        std::thread::sleep(if pause {
            Duration::from_millis(10)
        } else {
            reste
        });
    }
    // Une pensée de fond qui attend ne fait attendre personne : rien à dire.
    if !fond && !douce.is_zero() {
        g.souffle
            .fetch_add(douce.as_micros() as i32, Ordering::SeqCst);
    }
    *verrou() = Instant::now();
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
        r.noter(Some(99), ms(50));
        assert!(r.pause.is_some(), "pas encore assez refroidie");
        r.noter(Some(94), ms(100));
        assert!(r.pause.is_none(), "elle reprend");
        assert!(r.ralenti, "l'avertissement ne clignote pas");
        r.noter(Some(100), ms(300));
        r.noter(Some(90), ms(400));
        r.noter(Some(95), ms(5300));
        assert!(r.ralenti);
        r.noter(Some(95), ms(5400));
        assert!(!r.ralenti, "vitesse normale depuis 5 s");
    }

    /// Carte simulée, réglée pour refaire la mesure du 30/12 (seuil à 88, sommets jusqu'à 97) :
    /// un lot commencé ne s'arrête pas et le radiateur se réchauffe, mais les sommets ne
    /// grimpent plus.
    #[test]
    fn les_sommets_ne_grimpent_pas() {
        let mut r = Regulateur::new(88);
        let (mut radiateur, mut puce, mut lot) = (60.0_f32, 0.0_f32, 0);
        let (mut sommets, mut haut, mut travail) = (Vec::new(), 0.0_f32, 0);
        for i in 0..1200u64 {
            // Un lot dure quatre lectures.
            if lot == 0 && r.pause.is_none() {
                lot = 4;
            }
            let actif = lot > 0;
            lot = lot.max(1) - 1;
            travail += u32::from(actif);
            puce += (if actif { 32.0 } else { 0.0 } - puce) * 0.28;
            radiateur += (if actif { 85.0 } else { 45.0 } - radiateur) * 0.004;
            let t = radiateur + puce;
            let avant = r.pause;
            r.noter(Some(t as i32), ms(50 * i));
            haut = haut.max(t);
            if avant.is_some() && r.pause.is_none() {
                sommets.push(haut);
                haut = 0.0;
            }
        }
        assert!(travail > 500, "elle avance quand même : {travail} sur 1200");
        assert!(sommets.len() > 10);
        assert!(sommets[1..].iter().all(|s| *s < 91.0), "{sommets:?}");
    }

    /// Carte simulée par pas de 5 ms, thermomètre lu toutes les 50 ms : 85 °C après une longue
    /// écriture, puis une longue lecture calculée par tranches de `tranche` ms. Rend le pic et la
    /// part du temps au travail.
    fn longue_lecture(seuil: i32, doux: Option<i32>, tranche: u64) -> (f32, f32) {
        let mut r = Regulateur::new(seuil);
        let (mut radiateur, mut puce, mut lu) = (67.0_f32, 18.0_f32, 85);
        let (mut haut, mut travail) = (0.0_f32, 0);
        let (mut reste, mut attente) = (0_i64, 0_i64);
        for i in 0..4000u64 {
            if i % 10 == 0 {
                lu = (radiateur + puce) as i32;
                r.noter(Some(lu), ms(5 * i));
            }
            if reste <= 0 && attente <= 0 && r.pause.is_none() {
                reste = tranche as i64;
            }
            let actif = reste > 0;
            attente -= 5;
            if actif {
                travail += 1;
                reste -= 5;
                if reste <= 0 {
                    attente =
                        doux.map_or(0, |c| attente_douce(c, lu, ms(tranche)).as_millis() as i64);
                }
            }
            puce += (if actif { 35.0 } else { 0.0 } - puce) * 0.033;
            radiateur += (if actif { 85.0 } else { 45.0 } - radiateur) * 0.0004;
            haut = haut.max(radiateur + puce);
        }
        (haut, travail as f32 / 4000.0)
    }

    #[test]
    fn par_tranches_le_pic_est_tenu() {
        let (lot, part_lot) = longue_lecture(88, None, 300);
        let (fin, part_fin) = longue_lecture(88, None, 10);
        println!("lot entier : {lot:.0} °C, {part_lot:.2} ; tranches : {fin:.0} °C, {part_fin:.2}");
        // Mesuré au PC, seuil baissé à 88 : des pics à 97 par lots entiers.
        assert!(lot > 95.0 && fin < 92.0);
        for doux in [90, 95] {
            let (pic, part) = longue_lecture(100, Some(doux), 10);
            println!("seuil doux {doux} : {pic:.0} °C, {part:.2}");
            assert!(pic < doux as f32 + 3.0 && part > 0.5);
        }
    }

    #[test]
    fn le_frein_doux_est_progressif() {
        let t = ms(10);
        assert_eq!(attente_douce(90, 86, t), Duration::ZERO, "rien avant");
        assert_eq!(attente_douce(90, 88, t), ms(10));
        assert_eq!(attente_douce(90, 90, t), ms(20));
        assert_eq!(
            attente_douce(90, 120, t),
            ms(40),
            "borné : elle avance toujours"
        );
    }

    /// Sans garde, llama.cpp ne s'arrête nulle part, et n'est jamais interrompu.
    #[test]
    fn sans_garde_aucune_tranche() {
        assert!(!tranche(|| true, true));
        assert!(tranche(|| true, false));
    }

    #[test]
    fn un_souffle_sensible_se_dit_puis_s_efface() {
        let mut r = Regulateur::new(100);
        r.souffle(300_000, ms(0));
        assert_eq!(r.etat(ms(0)), Etat::Normale, "imperceptible");
        r.souffle(800_000, ms(500));
        assert_eq!(r.etat(ms(500)), Etat::Ralentie);
        r.noter(Some(70), ms(5600));
        assert_eq!(r.etat(ms(5600)), Etat::Normale);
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

    /// Le pilote ne répond plus en route : on le dit, puis plus rien une fois la lecture revenue.
    #[test]
    fn thermometre_perdu_en_route() {
        let mut r = Regulateur::new(100);
        r.noter(Some(80), ms(0));
        r.noter(None, ms(50));
        assert_eq!(
            r.etat(ms(50)),
            Etat::Normale,
            "une lecture manquée n'est rien"
        );
        r.noter(None, ms(2050));
        assert_eq!(r.etat(ms(2050)), Etat::Illisible);
        r.reposer();
        assert_eq!(r.etat(ms(2100)), Etat::Illisible, "toujours perdu");
        r.noter(Some(80), ms(2150));
        assert_eq!(r.etat(ms(2150)), Etat::Normale);
    }

    /// Sans carte lisible, l'appel ne coûte rien et n'attend jamais.
    #[test]
    fn souffler_sans_garde_ne_bloque_pas() {
        let t = Instant::now();
        (0..1000).for_each(|_| souffler(None, Travail::Lecture, false));
        assert!(t.elapsed() < ms(500));
    }
}
