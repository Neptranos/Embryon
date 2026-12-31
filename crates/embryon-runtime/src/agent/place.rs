//! Place sur la carte : couches d'experts, contexte et assistant suivent la mémoire libre.

use super::*;

/// Pour comparer deux placements : `EMBRYON_COUCHES_RAM` (0 à 12) et `EMBRYON_ASSISTANT` (0 : jamais
/// branché, 1 : branché même avec peu de marge) remplacent le choix automatique.
pub(super) fn essai(variable: &str) -> Option<u32> {
    std::env::var(variable).ok()?.trim().parse().ok()
}
pub(super) fn couches_forcees() -> Option<u32> {
    essai("EMBRYON_COUCHES_RAM").map(|n| n.min(COUCHES_MAX))
}
pub(super) fn assistant_force() -> Option<bool> {
    essai("EMBRYON_ASSISTANT").map(|n| n > 0)
}

/// Mode travail : `EMBRYON_TRAVAIL` (0 ou 1) remplace le réglage, pour l'essayer.
pub(super) fn travail_permis(spec: &ModelSpec) -> bool {
    essai("EMBRYON_TRAVAIL").map_or(spec.mode_travail, |n| n > 0)
}

/// Couches qui restent toujours en mémoire vive.
pub(super) fn plancher(spec: &ModelSpec) -> u32 {
    if spec.mode_frais {
        embryon_llm::COUCHES_FRAIS
    } else {
        0
    }
}

/// Place sur la carte, hors mode frais : tout le cœur dessus si possible, sinon quelques couches d'experts en
/// RAM (`min` au moins). Choisi de nouveau à chaque chargement.
pub(super) fn placer_couches(
    engine: &Engine,
    cfg: &Config,
    chemin: &Path,
    spec: &ModelSpec,
    min: u32,
) -> u32 {
    let assistant =
        spec.mode_frais && (spec.assistant.as_ref()).is_some_and(|a| cfg.model_path(a).is_file());
    let en_plus = if assistant {
        embryon_llm::PLACE_ASSISTANT
    } else {
        0
    };
    couches_forcees()
        .or(spec.moe_couches_ram)
        .unwrap_or_else(|| {
            let (libre, ram) = (engine.gpu_free_memory(), embryon_llm::ram_libre());
            let poids = Poids::lire(chemin).unwrap_or_default();
            let n = couches_au_chargement(&poids, libre, ram, en_plus, min.max(plancher(spec)));
            let mo = |o: Option<usize>| o.map(|o| o >> 20);
            tracing::info!(
                "placement : {n} couches en RAM ({:?} Mo libres sur la carte, {:?} en mémoire vive)",
                mo(libre),
                mo(ram)
            );
            n
        })
}

/// L'assistant pousse environ deux couches de plus en mémoire vive. Au-delà de
/// [`COUCHES_ASSISTANT`], il ne les rattrape plus : 9 couches avec lui écrivent comme 7 sans lui
/// (38 tokens/s, 31/12) et prennent 800 Mo de mémoire vive de plus à ses programmes.
fn couches_au_chargement(
    poids: &Poids,
    libre: Option<usize>,
    ram: Option<usize>,
    en_plus: u64,
    min: u32,
) -> u32 {
    let n = poids.couches_en_ram(libre, ram, en_plus, min);
    if n > COUCHES_ASSISTANT && en_plus > 0 {
        poids.couches_en_ram(libre, ram, 0, min)
    } else {
        n
    }
}

/// Charge un modèle, en réessayant : juste après une création d'image ou une séance, la
/// carte graphique peut mettre quelques secondes à rendre sa mémoire.
pub(super) fn charger_modele<'e>(
    engine: &'e Engine,
    chemin: &Path,
    spec: &ModelSpec,
    couches_ram: u32,
) -> Result<embryon_llm::Model<'e>> {
    let mut essai = 0;
    loop {
        essai += 1;
        match engine.load(
            chemin,
            &LoadOptions {
                experts_ram: if spec.moe_on_cpu {
                    ExpertsRam::Toutes
                } else {
                    ExpertsRam::Couches(couches_ram)
                },
                ..crate::options_chargement(spec)
            },
        ) {
            Ok(m) => return Ok(m),
            Err(e) if essai >= 3 || !chemin.is_file() => return Err(e),
            Err(e) => {
                tracing::warn!("chargement du modèle, essai {essai} : {e:#}");
                std::thread::sleep(Duration::from_secs(2 * essai));
            }
        }
    }
}

// Place réelle, telle que Windows la compte (voir `embryon_core::carte`).

/// Place libre qu'il faut sur la carte pour brancher l'assistant : il prend ~400 Mo (30/12), et
/// il doit en rester plus que `PLACE_JUSTE` et `PLACE_IMAGE` après les premiers calculs, sinon il
/// serait débranché aussitôt.
pub(super) const PLACE_ASSISTANT: usize = 1_650 << 20;
/// En dessous, l'assistant est rendu. À 850 Mo, un saut de 170 Mo en 4 s menait presque à la
/// carte pleine (30/12) ; 1 000 en laisse encore 800 après un tel saut.
pub(super) const PLACE_JUSTE: usize = 1_000 << 20;
/// Avant de charger le lecteur d'images : ~200 Mo de plus sur la carte, même quand il travaille
/// sur le processeur (30/12).
pub(super) const PLACE_IMAGE: usize = 1_050 << 20;
/// Pour un palier de contexte en plus, en restant loin de `PLACE_SERREE`.
pub(super) const PLACE_CONTEXTE: usize = 950 << 20;
/// En dessous, il faut rendre de la place : le contexte d'abord, s'il suffit. Un autre programme
/// prend parfois 200 Mo d'un coup (30/12), et une carte pleine fait tomber le pilote.
pub(super) const PLACE_SERREE: usize = 750 << 20;
/// Après une réponse, on n'attend pas deux minutes de calme en dessous de cette place.
pub(super) const PLACE_URGENTE: usize = 700 << 20;
/// Place à retrouver quand des experts partent en mémoire vive : de quoi rouvrir tout le
/// contexte et rester loin de `PLACE_SERREE`.
pub(super) const PLACE_VOULUE: usize = 1_300 << 20;
/// Ce que rend un palier de contexte (90 Mo mesurés de 32K à 24K, le 30/12).
pub(super) const GAIN_PALIER: usize = 90 << 20;
/// Minutes de suite où la place doit être là avant de rebrancher l'assistant, ou d'agrandir le
/// contexte.
pub(super) const MINUTES_ASSISTANT: u32 = 2;
pub(super) const MINUTES_REPRISE: u32 = 10;

/// Tailles du contexte, d'un palier à l'autre : rien n'est coupé en deux d'un coup.
pub(super) const PALIERS: [u32; 4] = [8_192, 16_384, 24_576, 32_768];

/// Taille du contexte selon la place libre du moment (`None` : garder celle-ci). `pleine` et
/// `aise` : minutes de suite passées avec trop peu, ou assez de place.
pub(super) fn contexte_adapte(n: u32, libre: usize, pleine: u32, aise: u32) -> Option<u32> {
    if libre < PLACE_SERREE && pleine >= 2 {
        if !paliers_suffisent(n, libre) {
            return None;
        }
        PALIERS.into_iter().rev().find(|p| *p < n)
    } else if (8_192..32_768).contains(&n) && libre >= PLACE_CONTEXTE && aise >= MINUTES_REPRISE {
        PALIERS.into_iter().find(|p| *p > n)
    } else {
        None
    }
}

/// Ce que rend l'assistant (mesuré le 30/12).
pub(super) const RENDU_ASSISTANT: usize = 400 << 20;
/// Entre deux regards sur la place libre, quand elle attend ou qu'elle écrit.
pub(super) const REGARD: Duration = Duration::from_secs(2);

/// Mode travail : il commence sous cette place, avant que la carte soit pleine (un navigateur
/// ouvert suffit), car un programme peut prendre 2 Go en moins de 6 s (31/12).
pub(super) const PLACE_TRAVAIL: usize = 1_100 << 20;
/// Couches en mémoire vive dans ce mode : avec l'assistant rendu, ~1,7 Go de plus sur la carte.
pub(super) const COUCHES_TRAVAIL: u32 = 7;
/// Silence avant d'y passer : recharger prend une dizaine de secondes.
pub(super) const CALME_TRAVAIL: Duration = Duration::from_secs(20);

/// Couches à laisser en mémoire vive pour passer en mode travail, ou `None` : la place ne manque
/// pas, ou la mémoire vive n'y suffit pas.
pub(super) fn passer_au_travail(
    poids: &Poids,
    deja: u32,
    libre: usize,
    ram: Option<usize>,
) -> Option<u32> {
    if libre >= PLACE_TRAVAIL || deja >= COUCHES_TRAVAIL {
        return None;
    }
    let manque = poids.experts_des_couches(COUCHES_TRAVAIL) - poids.experts_des_couches(deja);
    couches_possibles(poids, deja, manque, ram)
}

/// Ses programmes sont partis : à combien de couches en mémoire vive revenir ? Le plus bas nombre
/// qui laisse tenir l'assistant, même si tout ne peut pas être repris. En mode travail, tout ou
/// rien : la place qu'elle vient de rendre suffirait à la faire revenir à moitié. `None` : trop peu à
/// gagner pour recharger.
pub(super) fn couches_de_retour(
    poids: &Poids,
    deja: u32,
    plancher: u32,
    libre: usize,
    assistant: bool,
    travail: bool,
) -> Option<u32> {
    // Branché, il a déjà sa place : ne pas la compter deux fois.
    let libre = libre + if assistant { RENDU_ASSISTANT } else { 0 };
    let fin = if travail {
        deja.min(plancher + 1)
    } else {
        deja
    };
    let n = (plancher..fin).find(|n| {
        let repris = poids.experts_des_couches(deja) - poids.experts_des_couches(*n);
        libre >= repris + PLACE_ASSISTANT + MARGE_RETOUR
    })?;
    // Pour une seule couche, un rechargement coûterait plus qu'il ne rend. L'assistant débranché n'y
    // change rien : avec cette place, il revient sans recharger.
    (deja - n >= 2).then_some(n)
}
const MARGE_RETOUR: usize = 100 << 20;
/// Un retour qui n'a rien rendu n'est pas retenté avant ce temps.
pub(super) const ENTRE_RETOURS: Duration = Duration::from_secs(60 * 60);

/// Place libre stable avant de reprendre la carte, quand ses programmes sont fermés.
const STABLE: Duration = Duration::from_secs(60);
/// Et au plus, si la place vient de repartir plusieurs fois de suite.
const STABLE_MAX: Duration = Duration::from_secs(10 * 60);
/// Une place reprise moins longtemps que cela était un aller-retour.
const ALLER_RETOUR: Duration = Duration::from_secs(15 * 60);
/// Sans un mot de lui, tapé ou dit, ni réponse en cours : recharger prend une dizaine de secondes.
pub(super) const SILENCE_RETOUR: Duration = Duration::from_secs(45);

/// Quand reprendre la carte après la fermeture de ses programmes. Garde sa mémoire d'un
/// chargement du modèle à l'autre.
#[derive(Default)]
pub(super) struct Retour {
    /// Depuis quand la place est là, et le nombre de couches qu'elle permet.
    vu: Option<(Instant, u32)>,
    /// Attente rallongée après un aller-retour.
    delai: Option<Duration>,
    /// Dernier retour, et les couches en RAM juste avant.
    dernier: Option<(Instant, u32)>,
}

impl Retour {
    /// Un regard : `n`, les couches en RAM qui suffiraient. Encore plus de place : d'autres
    /// programmes se ferment, elle attend qu'ils aient fini pour ne recharger qu'une fois.
    /// Vrai au premier regard d'une attente.
    pub(super) fn voir(&mut self, n: Option<u32>, maintenant: Instant) -> bool {
        let nouveau = self.vu.is_none() && n.is_some();
        self.vu = match (self.vu, n) {
            (_, None) => None,
            (Some((t, avant)), Some(n)) if n >= avant => Some((t, avant)),
            (_, Some(n)) => Some((maintenant, n)),
        };
        nouveau
    }

    pub(super) fn pret(&self, silence: Duration, maintenant: Instant) -> bool {
        silence >= SILENCE_RETOUR
            && (self.vu).is_some_and(|(t, _)| maintenant - t >= self.delai.unwrap_or(STABLE))
    }

    /// Le retour précédent n'a rien rendu : pas de nouvel essai avant [`ENTRE_RETOURS`].
    pub(super) fn vain(&self, couches: u32, maintenant: Instant) -> bool {
        (self.dernier).is_some_and(|(t, n)| couches >= n && maintenant - t < ENTRE_RETOURS)
    }

    pub(super) fn fait(&mut self, avant: u32, maintenant: Instant) {
        self.vu = None;
        self.dernier = Some((maintenant, avant));
    }

    /// Des couches repartent en mémoire vive. Juste après un retour, c'était un aller-retour : le
    /// prochain attend deux fois plus. Sinon, de nouveau une minute.
    pub(super) fn repartie(&mut self, maintenant: Instant) {
        self.vu = None;
        self.delai = (self.dernier)
            .filter(|(t, _)| maintenant - *t < ALLER_RETOUR)
            .map(|_| (self.delai.unwrap_or(STABLE) * 2).min(STABLE_MAX));
        // Elle a bien rendu de la place : ce retour-là n'était pas vain.
        self.dernier = None;
    }
}

/// Surveille la place pendant qu'elle attend : quand Jérémie ouvre un programme, elle en rend en
/// quelques secondes. Un seul regard sous le seuil peut être une pointe ; deux de suite, non.
#[derive(Default)]
pub(super) struct Veille {
    pub(super) basse: u32,
    /// Dernière alerte, et la place d'alors.
    pub(super) alerte: Option<(Instant, usize)>,
    /// Place en dessous de laquelle passer en mode travail, s'il est permis.
    pub(super) travail: Option<usize>,
}

impl Veille {
    /// Faut-il rendre de la place maintenant ? Sans effet la dernière fois (mémoire vive pleine
    /// aussi, par exemple), elle n'insiste pas avant une minute, sauf si cela empire.
    pub(super) fn voir(&mut self, libre: usize, assistant: bool, maintenant: Instant) -> bool {
        let seuil = if assistant { PLACE_JUSTE } else { PLACE_SERREE };
        let seuil = seuil.max(self.travail.unwrap_or(0));
        if libre >= seuil {
            self.basse = 0;
            return false;
        }
        self.basse += 1;
        let deja = self.alerte.is_some_and(|(t, l)| {
            maintenant - t < Duration::from_secs(60) && libre + (200 << 20) > l
        });
        if self.basse < 2 || deja {
            return false;
        }
        self.basse = 0;
        self.alerte = Some((maintenant, libre));
        true
    }

    /// De la place vient d'être rendue : la prochaine alerte compte de nouveau.
    pub(super) fn rendue(&mut self) {
        *self = Self {
            travail: self.travail,
            ..Self::default()
        };
    }

    /// Attend une demande, au plus `duree`, en regardant la place. Rend la main avant si elle
    /// manque (`true`), ou si `revenue` dit qu'il est temps de la reprendre.
    pub(super) fn attendre<T>(
        &mut self,
        rx: &std::sync::mpsc::Receiver<T>,
        duree: Duration,
        assistant: bool,
        libre: impl Fn() -> Option<usize>,
        mut revenue: impl FnMut(usize) -> bool,
    ) -> (Result<T, RecvTimeoutError>, bool) {
        let fin = Instant::now() + duree;
        loop {
            let reste = fin.saturating_duration_since(Instant::now());
            match rx.recv_timeout(reste.min(REGARD)) {
                Err(RecvTimeoutError::Timeout) => {}
                r => return (r, false),
            }
            let libre = libre();
            if libre.is_some_and(|l| self.voir(l, assistant, Instant::now())) {
                return (Err(RecvTimeoutError::Timeout), true);
            }
            if libre.is_some_and(&mut revenue) || Instant::now() >= fin {
                return (Err(RecvTimeoutError::Timeout), false);
            }
        }
    }
}

/// Faut-il rendre le lecteur d'images ? Seulement si la carte ou la mémoire vive manque : sinon, le
/// garder évite de le recharger. En pleine discussion, seule une carte serrée le fait rendre.
pub(super) fn rendre_lecteur(ram: Option<usize>, carte_serree: bool, calme: Duration) -> bool {
    let ram_juste = ram.is_some_and(|r| r < 3 << 30);
    carte_serree || (ram_juste && calme >= Duration::from_secs(120))
}

/// Comme [`couches_pour`], sans prendre la mémoire vive dont Windows et ses programmes ont besoin.
/// `None` : aucune couche de plus n'y tient.
pub(super) fn couches_possibles(
    poids: &Poids,
    deja: u32,
    manque: usize,
    ram: Option<usize>,
) -> Option<u32> {
    let avant = poids.experts_des_couches(deja);
    let permis = ram.map_or(usize::MAX, |r| r.saturating_sub(2 << 30));
    (deja + 1..=couches_pour(poids, deja, manque))
        .rev()
        .find(|n| poids.experts_des_couches(*n) - avant <= permis)
}

/// Couches d'experts à laisser en mémoire vive pour rendre `manque` octets de plus à la carte.
pub(super) fn couches_pour(poids: &Poids, deja: u32, manque: usize) -> u32 {
    let avant = poids.experts_des_couches(deja);
    (deja + 1..COUCHES_MAX)
        .find(|n| poids.experts_des_couches(*n) - avant >= manque)
        .unwrap_or(COUCHES_MAX)
}

/// Au-delà, l'assistant ne vaut plus les couches qu'il pousse en mémoire vive.
const COUCHES_ASSISTANT: u32 = 6;

/// Un autre programme a pris la place de l'assistant, et la garde : couches d'experts à laisser en
/// mémoire vive pour qu'il revienne. `None` : elles n'y suffiraient pas, ou la mémoire vive manque.
pub(super) fn couches_pour_assistant(
    poids: &Poids,
    deja: u32,
    libre: usize,
    ram: Option<usize>,
) -> Option<u32> {
    let manque = (PLACE_ASSISTANT + MARGE_ASSISTANT).saturating_sub(libre);
    let n = couches_pour(poids, deja, manque);
    let rendu = poids.experts_des_couches(n) - poids.experts_des_couches(deja);
    let ram_suffit = ram.is_none_or(|r| r >= rendu + (2 << 30));
    (n <= COUCHES_ASSISTANT && rendu >= manque && ram_suffit).then_some(n)
}
/// De plus, pour qu'il ne reparte pas à la première page ouverte.
const MARGE_ASSISTANT: usize = 150 << 20;

/// Raccourcir le contexte rendrait-il assez de place ? Sinon, le couper ne servirait à rien : des
/// experts vont en mémoire vive, ce qui rend bien plus de place, mais ralentit l'écriture.
pub(super) fn paliers_suffisent(n: u32, libre: usize) -> bool {
    let restants = PALIERS.into_iter().filter(|p| *p < n).count();
    libre + restants * GAIN_PALIER >= PLACE_SERREE
}

/// Le contexte passe avant l'assistant : celui-ci attend que la discussion ait toute sa place.
pub(super) fn contexte_entier(regle: u32, n: u32) -> bool {
    regle > 0 || n >= 32_768
}

/// Branche le petit modèle qui fait écrire plus vite, s'il est là et si la carte a la place.
pub(super) fn brancher_assistant<'m>(
    engine: &'m Engine,
    cfg: &Config,
    spec: &ModelSpec,
    session: &mut ChatSession<'m>,
) {
    let Some(chemin) = spec.assistant.as_ref().map(|a| cfg.model_path(a)) else {
        return;
    };
    let place = engine
        .gpu_free_memory()
        .is_none_or(|l| l >= PLACE_ASSISTANT);
    let place = assistant_force().unwrap_or(place);
    if session.acceleree() || !place || !chemin.is_file() {
        return;
    }
    let options = LoadOptions {
        n_gpu_layers: spec.n_gpu_layers,
        ..LoadOptions::default()
    };
    match engine
        .load(&chemin, &options)
        .and_then(|a| session.accelerer(a))
    {
        Ok(()) => tracing::info!("assistant branché : écriture plus rapide"),
        Err(e) => tracing::warn!("assistant non branché : {e:#}"),
    }
}

/// Reste-t-il assez de mémoire vive pour le second niveau, sans gêner le reste du PC ?
pub(super) fn place_pour_second(chemin: &Path) -> bool {
    let besoin = Poids::lire(chemin).map_or(0, |p| p.ram_sur_processeur()) + (1 << 30);
    let libre = embryon_llm::ram_libre();
    let ok = libre.is_none_or(|l| l as u64 >= besoin);
    if !ok {
        tracing::info!("second niveau : {libre:?} octets libres, il en faut {besoin}");
    }
    ok
}

/// Ouvre la session, avec un contexte plus petit si la carte n'a pas la place.
pub(super) fn ouvrir_session<'m>(
    model: &'m embryon_llm::Model<'_>,
    n_ctx: &mut u32,
) -> Result<ChatSession<'m>> {
    loop {
        let opts = SessionOptions {
            n_ctx: *n_ctx,
            ..SessionOptions::default()
        };
        match model.chat(&opts, "", 1.0) {
            Ok(s) => return Ok(s),
            Err(e) if *n_ctx <= 4096 => return Err(e),
            Err(e) => {
                tracing::warn!("contexte de {n_ctx} tokens impossible : {e:#}");
                *n_ctx /= 2;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Vu sur le PC (31/12) : huit couches, ses programmes fermés, 2 650 Mo libres avec
    /// l'assistant, et elle y restait. Tout reprendre laisserait trop peu ; quatre couches, assez.
    #[test]
    fn elle_revient_par_paliers() {
        const MO: usize = 1 << 20;
        let mut p = Poids::default();
        p.experts_factices(30, 322 << 20);
        let retour = |deja, libre: usize, assistant, travail| {
            couches_de_retour(&p, deja, 3, libre * MO, assistant, travail)
        };
        assert_eq!(retour(8, 2_650, true, false), Some(4));
        assert_eq!(retour(8, 3_000, true, false), Some(3));
        assert_eq!(retour(8, 2_250, false, false), None);
        assert_eq!(retour(8, 2_400, false, false), Some(6));
        // Une seule couche à gagner : pas de rechargement.
        assert_eq!(retour(8, 1_700, true, false), None);
        assert_eq!(retour(4, 1_300, true, false), None);
        assert_eq!(retour(4, 9_000, true, false), None);
        assert_eq!(retour(5, 9_000, true, false), Some(3));
        assert_eq!(retour(3, 9_000, true, false), None);
        // En mode travail, tout ou rien.
        assert_eq!(retour(7, 2_800, false, true), None);
        assert_eq!(retour(7, 3_100, false, true), Some(3));
    }

    /// Ses programmes fermés, elle reprend sa vitesse en une minute, sans aller-retour sans fin.
    #[test]
    fn elle_revient_vite_sans_va_et_vient() {
        let t0 = Instant::now();
        let s = |n| t0 + Duration::from_secs(n);
        let calme = SILENCE_RETOUR;
        let mut r = Retour::default();
        assert!(r.voir(Some(5), t0) && !r.voir(Some(5), s(10)));
        // Il écrit, ou la place n'est pas encore stable.
        assert!(!r.pret(calme, s(50)) && !r.pret(Duration::from_secs(10), s(70)));
        assert!(r.pret(calme, s(60)));
        // Un autre programme se ferme : tout reprendre d'un coup. Une petite baisse ne compte pas.
        r.voir(Some(3), s(60));
        r.voir(Some(4), s(80));
        assert!(!r.pret(calme, s(110)) && r.pret(calme, s(120)));
        // La place repart avant la fin : tout recommence.
        r.voir(None, s(121));
        r.voir(Some(3), s(122));
        assert!(!r.pret(calme, s(150)));
        // Revenue, puis un programme rouvert aussitôt : deux minutes, puis quatre, dix au plus.
        let mut t = 200;
        for attente in [120, 240, 480, 600, 600] {
            r.fait(8, s(t));
            assert!(r.vain(8, s(t + 60)) && !r.vain(3, s(t + 60)));
            r.repartie(s(t + 60));
            assert!(!r.vain(8, s(t + 61)));
            r.voir(Some(3), s(t + 100));
            assert!(!r.pret(calme, s(t + 99 + attente)) && r.pret(calme, s(t + 100 + attente)));
            t += 1_000;
        }
        // Rouvert bien plus tard : de nouveau une minute.
        r.fait(8, s(t));
        r.repartie(s(t + 1_000));
        r.voir(Some(3), s(t + 1_100));
        assert!(r.pret(calme, s(t + 1_160)));
    }

    #[test]
    fn trop_de_couches_pour_l_assistant() {
        const MO: usize = 1 << 20;
        let mut p = Poids::default();
        p.experts_factices(30, 322 << 20); // 9 660 Mo
        let voulu = embryon_llm::PLACE_ASSISTANT;
        let n = |libre: usize, en_plus| {
            couches_au_chargement(&p, Some(libre * MO), Some(8_000 * MO), en_plus, 3)
        };
        // Carte libre : trois couches et l'assistant, comme avant.
        assert_eq!(n(13_000, voulu), 3);
        // Un navigateur : une ou deux couches de plus pour garder l'assistant.
        assert_eq!((n(10_800, voulu), n(10_800, 0)), (5, 4));
        // Ses programmes prennent beaucoup de place : neuf couches avec lui, sept sans lui.
        assert_eq!(p.couches_en_ram(Some(9_650 * MO), None, voulu, 3), 9);
        assert_eq!(n(9_650, voulu), 7);
        // Et il n'est pas rappelé ensuite au prix de couches en plus.
        assert_eq!(couches_pour_assistant(&p, 7, 1_300 * MO, None), None);
    }
}
