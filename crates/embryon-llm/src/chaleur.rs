//! Dernier recours contre la chaleur : à 100 °C de point chaud, le calcul souffle un instant
//! entre deux lots, et la fenêtre le dit (demande de Jérémie, 30/12).
//!
//! Une lecture qui a touché ce seuil se finit dosée : un court repos toutes les deux couches du
//! modèle, au lieu de s'arrêter puis de repartir à fond, ce qui refaisait un pic à chaque fois.
//! Dès 80 °C, une lecture commence ainsi, sauf très courte (choix de Jérémie, 30/12).
//!
//! Rien ne change dans les réponses : mêmes calculs, mêmes mots, un peu plus tard. En dessous
//! du seuil, rien n'est ralenti. La carte n'est regardée que pendant un calcul.

use std::ffi::c_int;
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

/// À partir d'ici, la carte est chaude : la regarder plus souvent.
const CHAUDE: i32 = 60;

// Interrupteur ajouté à llama.cpp (vendor/llama-cpp-sys-2/build.rs) : à 1, il rend la main entre
// deux couches ; à 0, il calcule d'une traite, comme si de rien n'était.
unsafe extern "C" {
    static ggml_embryon_par_etapes: AtomicI32;
}
const _: () = assert!(size_of::<c_int>() == size_of::<AtomicI32>());

fn par_etapes(oui: bool) {
    // SAFETY: entier de 32 bits aligné, défini par llama.cpp, seulement lu là-bas.
    unsafe { ggml_embryon_par_etapes.store(i32::from(oui), Ordering::SeqCst) };
}

/// Une lecture qui commence à cette température est dosée dès le début : à fond, elle prendrait
/// 15 degrés en 0,2 s.
const DEJA_CHAUDE: i32 = 80;
/// Elle le reste ce temps-là après l'avoir été : entre une longue écriture et la lecture suivante,
/// le point chaud tombe de 81 à 75 °C en 0,1 s, puis remonte à 101 (30/12).
const ENCORE_CHAUDE: Duration = Duration::from_secs(10);
/// Une lecture plus courte, un message de quelques phrases, se fait toujours d'une traite.
const TRES_COURTE: usize = 100;
/// Quand personne n'attend, presque rien n'est trop court : s'étaler ne coûte rien à personne. En
/// dessous, les experts en mémoire vive sont calculés par le processeur, sans pic.
const MINUSCULE: usize = 32;

/// Mesuré le 30/12 sur une lecture entière : pics de 78 à 82 °C, contre 97 à 98 d'une traite.
const DOSE: &str = "2,45";
/// Premier lot d'une lecture attendue : 0,3 s de plus avec 30 couches. Mesuré le 31/12 avec les
/// messages allégés : 9 pics au-dessus de 80 °C sur dix messages, contre 13.
const DEPART: &str = "2,20";
/// Dès cette température, le résultat d'un son (~60 tokens) part en douceur aussi. Mesuré le 31/12 :
/// aucun pic après dix sons, contre 7, pour 0,3 s de plus. « 0 » l'éteint.
const TIEDE: i32 = 55;

/// Une lecture dosée : un repos toutes les quelques couches du modèle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Dose {
    couches: u32,
    repos: Duration,
}

/// « 2,45 » : 45 ms de repos toutes les 2 couches.
fn lire_dose(s: &str) -> Option<Dose> {
    let (couches, ms) = s.split_once(',')?;
    let couches: u32 = couches.trim().parse().ok()?;
    let ms: u64 = ms.trim().parse().ok()?;
    ((1..=30).contains(&couches) && ms <= 200).then(|| Dose {
        couches,
        repos: Duration::from_millis(ms),
    })
}

/// Fin de la couche `couche`, comptée depuis 0 : faut-il s'y reposer ?
fn repos_apres(dose: Dose, couche: u32) -> bool {
    (couche + 1) % dose.couches == 0
}

/// Ce que la carte va faire. La lecture calcule bien plus à la fois que l'écriture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Travail {
    /// Premier lot d'une lecture de tant de tokens.
    Lecture(usize),
    /// Le même, lu d'avance ou entre deux morceaux d'un long texte : toujours dosé.
    Avance(usize),
    /// Lot suivant de la même lecture.
    Suite,
    Ecriture,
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
        }
    }

    /// Une lecture dosée est ralentie, même sans pause.
    fn doser(&mut self, t: Duration) {
        self.fin = Some(t);
        self.ralenti = true;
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
    /// Dernière fois à [`DEJA_CHAUDE`] ou plus, de même ; 0 : jamais.
    chaude: AtomicU64,
    debut: Instant,
    /// Comment finir une lecture qui a trop chauffé ; rien : seulement des pauses entre les lots.
    dose: Option<Dose>,
    /// Départ en douceur : repos du premier lot d'une lecture attendue.
    depart: Option<Dose>,
    /// Départ en douceur aussi pour une lecture très courte, dès cette température.
    courtes: Option<i32>,
    /// À l'essai, éteint : une lecture attendue d'au moins tant de tokens est dosée dès le début.
    longues: Option<usize>,
    en_depart: AtomicBool,
    /// La lecture en cours est dosée.
    dosee: AtomicBool,
    /// Dosée sans que personne n'attende : rien à dire à l'écran.
    muette: AtomicBool,
    /// Pauses faites depuis le début, et leur nombre quand la lecture en cours a commencé.
    pauses: AtomicU64,
    avant: AtomicU64,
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

/// Plus haute lecture de la garde depuis la dernière demande.
static PIC: AtomicI32 = AtomicI32::new(0);

/// Plus haut point chaud lu par la garde depuis le dernier appel, pour la boîte noire : une montée
/// dure moins d'une seconde. `None` : aucun calcul depuis.
pub fn pic_recent() -> Option<i32> {
    Some(PIC.swap(0, Ordering::SeqCst)).filter(|d| *d > 0)
}

/// La température de la carte se lit, et le calcul ralentira si besoin.
pub fn lisible() -> bool {
    matches!(GARDE.get(), Some(Some(_)))
}

/// Les lectures pourront s'arrêter entre deux couches.
pub(crate) fn par_couches() -> bool {
    matches!(GARDE.get(), Some(Some(g)) if g.dose.is_some())
}

/// Commence à surveiller la carte, si sa température se lit. `avertir` reçoit chaque changement.
/// `EMBRYON_CHALEUR_DOSE` change la dose pour un essai (« couches,millisecondes », 0 : aucune).
pub fn surveiller(avertir: impl Fn(Etat) + Send + 'static) {
    let dose = std::env::var("EMBRYON_CHALEUR_DOSE").unwrap_or_else(|_| DOSE.into());
    surveiller_avec(
        || {
            let carte = PointChaud::ouvrir()?;
            Some(Box::new(move || carte.lire()) as Thermometre)
        },
        &dose,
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
    dose: &str,
    avertir: impl Fn(Etat) + Send + 'static,
) {
    let dose = lire_dose(dose);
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
            chaude: AtomicU64::new(0),
            debut: Instant::now(),
            dose,
            // Éteint avec « 0 ». Autre dose à l'essai : « 2,30 ».
            depart: match std::env::var("EMBRYON_CHALEUR_DEPART") {
                Ok(v) => lire_dose(&v),
                Err(_) => lire_dose(DEPART),
            },
            courtes: std::env::var("EMBRYON_CHALEUR_COURTES")
                .map_or(Some(TIEDE), |v| v.trim().parse().ok())
                .filter(|c| *c > 0),
            longues: std::env::var("EMBRYON_CHALEUR_LONGUES")
                .ok()
                .and_then(|v| v.trim().parse().ok())
                .filter(|n| *n > 0),
            en_depart: AtomicBool::new(false),
            dosee: AtomicBool::new(false),
            muette: AtomicBool::new(false),
            pauses: AtomicU64::new(0),
            avant: AtomicU64::new(0),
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
                    "point chaud de la carte : {d} °C, pause à {} °C, puis lecture dosée : {dose:?}",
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
            PIC.fetch_max(d.unwrap_or(0), Ordering::SeqCst);
            if g.dosee.load(Ordering::SeqCst) && !g.muette.load(Ordering::SeqCst) {
                r.doser(t0.elapsed());
            }
            r.noter(d, t0.elapsed());
            g.degres.store(d.unwrap_or(0), Ordering::SeqCst);
            let heure = g.debut.elapsed().as_millis() as u64;
            g.lue.store(heure, Ordering::SeqCst);
            if d.is_some_and(|d| d >= DEJA_CHAUDE.min(seuil())) {
                g.chaude.store(heure.max(1), Ordering::SeqCst);
            }
        }
        if g.pause.load(Ordering::SeqCst) {
            arret += avant.elapsed();
        }
        avant = Instant::now();
        if r.pause.is_some() && !g.pause.swap(true, Ordering::SeqCst) {
            g.pauses.fetch_add(1, Ordering::SeqCst);
        } else if r.pause.is_none() {
            g.pause.store(false, Ordering::SeqCst);
        }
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
            let chaud = g.degres.load(Ordering::SeqCst) >= CHAUDE;
            std::thread::sleep(if chaud { PAS_CHAUD } else { PAS });
        }
    }
}

/// Quelqu'un attend, jusqu'à [`detendre`].
static PRESSEE: AtomicBool = AtomicBool::new(false);

/// Plus personne n'attend : les lectures de fond s'étalent de nouveau.
pub fn detendre() {
    PRESSEE.store(false, Ordering::SeqCst);
}

pub(crate) fn pressee() -> bool {
    PRESSEE.load(Ordering::SeqCst)
}

/// Quelqu'un attend maintenant : la lecture faite d'avance finit son lot sans se reposer, et celles
/// qui la suivraient ne s'étalent pas non plus.
pub fn presser() {
    PRESSEE.store(true, Ordering::SeqCst);
    if let Some(Some(g)) = GARDE.get() {
        if g.muette.load(Ordering::SeqCst) {
            g.dosee.store(false, Ordering::SeqCst);
        }
    }
}

/// Le calcul est ralenti : ne pas préparer un lot pendant que le précédent chauffe encore.
pub(crate) fn ralentit() -> bool {
    matches!(GARDE.get(), Some(Some(g)) if g.ralenti.load(Ordering::SeqCst))
}

/// Pendant une lecture dosée, llama.cpp demande avant chaque nœud (`avant`) s'il doit s'y arrêter,
/// puis rend la main une fois la carte arrivée là. `couche` : numéro de la couche que ce nœud finit.
pub(crate) fn tranche(couche: impl FnOnce() -> Option<u32>, avant: bool) -> bool {
    let Some(Some(g)) = GARDE.get() else {
        return !avant;
    };
    let dose = if g.dosee.load(Ordering::Relaxed) {
        g.dose
    } else {
        g.depart.filter(|_| g.en_depart.load(Ordering::Relaxed))
    };
    let Some(dose) = dose else {
        return !avant;
    };
    if avant {
        return couche().is_some_and(|c| repos_apres(dose, c));
    }
    std::thread::sleep(dose.repos);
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

/// Pour le journal : d'où part le pic d'une lecture. Rien pour les plus petites.
pub(crate) fn noter_lecture(travail: Travail) {
    let (n, comment) = match travail {
        Travail::Lecture(n) => (n, "attendue"),
        Travail::Avance(n) => (n, "sans attente"),
        _ => return,
    };
    if n >= MINUSCULE {
        let degres = match GARDE.get() {
            Some(Some(g)) => g.degres.load(Ordering::SeqCst),
            _ => 0,
        };
        tracing::info!("lecture de {n} tokens, {comment}, à {degres} °C");
    }
}

/// À appeler avant chaque calcul : attend si la carte est trop chaude, sauf `stop`, et choisit
/// si une lecture se fait d'une traite ou dosée.
pub(crate) fn souffler(stop: Option<&AtomicBool>, travail: Travail) {
    let Some(Some(g)) = GARDE.get() else { return };
    if let Travail::Lecture(_) | Travail::Avance(_) = travail {
        let avance = matches!(travail, Travail::Avance(_));
        g.muette.store(avance, Ordering::SeqCst);
        g.avant
            .store(g.pauses.load(Ordering::SeqCst), Ordering::SeqCst);
    }
    attendre(g, stop);
    let Some(dose) = g.dose else { return };
    let en_route = || g.pauses.load(Ordering::SeqCst) != g.avant.load(Ordering::SeqCst);
    let degres = g.degres.load(Ordering::SeqCst);
    let encore = || match g.chaude.load(Ordering::SeqCst) {
        0 => false,
        t => {
            (g.debut.elapsed().as_millis() as u64).saturating_sub(t)
                < ENCORE_CHAUDE.as_millis() as u64
        }
    };
    let dosee = match travail {
        Travail::Lecture(n) => {
            n > TRES_COURTE && (degres >= DEJA_CHAUDE.min(seuil()) || encore() || en_route())
                || g.longues.is_some_and(|l| n >= l)
        }
        Travail::Avance(n) => n >= MINUSCULE,
        Travail::Suite => g.dosee.load(Ordering::SeqCst) || en_route(),
        Travail::Ecriture => false,
    };
    if dosee && !g.dosee.load(Ordering::SeqCst) {
        tracing::info!(
            "lecture dosée à {degres} °C : {} ms de repos toutes les {} couches",
            dose.repos.as_millis(),
            dose.couches
        );
    }
    let en_depart = g.depart.is_some()
        && !dosee
        && matches!(travail, Travail::Lecture(n) if n > TRES_COURTE
            || (n >= MINUSCULE && g.courtes.is_some_and(|c| degres >= c)));
    g.en_depart.store(en_depart, Ordering::SeqCst);
    g.dosee.store(dosee, Ordering::SeqCst);
    par_etapes(dosee || en_depart);
}

fn attendre(g: &Garde, stop: Option<&AtomicBool>) {
    rafraichir(g);
    let debut = Instant::now();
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
        if !pause || stop.is_some_and(|s| s.load(Ordering::SeqCst)) {
            break;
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

    #[test]
    fn la_dose_se_lit_et_se_place() {
        let d = lire_dose(DOSE).unwrap();
        assert_eq!((d.couches, d.repos), (2, ms(45)));
        let repos: Vec<u32> = (0..6).filter(|c| repos_apres(d, *c)).collect();
        assert_eq!(repos, [1, 3, 5]);
        assert!(["0", "", "0,45", "2", "2,9000", "a,b"]
            .iter()
            .all(|s| lire_dose(s).is_none()));
    }

    /// Une longue lecture dosée ne repasse pas à fond en route, et l'avertissement ne clignote pas.
    #[test]
    fn dosee_jusqu_au_bout() {
        let mut r = Regulateur::new(100);
        r.noter(Some(101), ms(0));
        r.noter(Some(93), ms(200));
        for i in 0..300 {
            r.doser(ms(200 + 50 * i));
            r.noter(Some(80), ms(200 + 50 * i));
            assert!(r.ralenti && r.pause.is_none());
        }
        r.noter(Some(70), ms(20_200));
        assert!(!r.ralenti, "finie depuis 5 s");
        r.doser(ms(20_300));
        assert!(
            r.ralenti,
            "dosée dès le début : elle le dit, même sans pause"
        );
    }

    /// Sans garde, llama.cpp ne s'arrête nulle part, et n'est jamais interrompu.
    #[test]
    fn sans_garde_aucune_tranche() {
        assert!(!tranche(|| Some(1), true));
        assert!(tranche(|| Some(1), false));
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
        (0..1000).for_each(|_| souffler(None, Travail::Lecture(500)));
        assert!(t.elapsed() < ms(500));
    }
}
