//! Le navigateur d'Embryon : un onglet Chromium intégré à la fenêtre (WebView2
//! sous Windows), protégé par les Shields de Brave (`adblock-rust`), piloté par
//! le protocole DevTools.
//!
//! - Un seul onglet, affiché dans le panneau à côté du chat ; Jérémie peut y
//!   cliquer et taper lui-même (il a alors la main : détecté par un écouteur
//!   d'événements authentiques, sur une liaison au nom tiré au hasard).
//! - Pubs et traqueurs sont bloqués avant de partir ; les emplacements de pub
//!   restants sont masqués.
//! - Les actions d'Embryon passent par la [`Garde`] : connexion, achat, envoi de
//!   formulaire et téléchargement d'exécutable attendent la validation de Jérémie.
//! - Les documents envoyés par la page elle-même (POST) pendant qu'Embryon a la
//!   main sont aussi interceptés et soumis à validation.
//! - Les envois faits en arrière-plan (fetch, XHR) après un clic ou une saisie d'Embryon
//!   sont soumis à validation, une fois par destination et par page ; les balises de
//!   suivi sont coupées. Ce qu'une page envoie d'elle-même en se chargeant passe : elle
//!   n'a encore rien reçu d'Embryon.
//! - Le PC et le réseau de la maison (box…) sont fermés à Embryon, y compris par une
//!   redirection ou un cadre de la page.
//! - Les fenêtres surgissantes sont refermées et leur adresse ouverte dans l'onglet.

use std::collections::{HashMap, HashSet};
use std::process::Child;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use base64::Engine as _;
use embryon_core::{Approbations, BrowserConfig};
use serde::Serialize;
use serde_json::{json, Value};

use crate::cdp::{Cdp, CdpEvent};
use crate::externe::{self, LaunchOptions};
use crate::extraction::{self, ELEMENTS_MAX, HTML_JS, TEXTE_JS};
use crate::garde::{Element, Garde, Verdict};
use crate::shields::{self, Shields};

/// Délai laissé à Jérémie pour valider une action.
pub const DELAI_VALIDATION: Duration = Duration::from_secs(300);
/// Délai des évaluations rapides (adresse, état de chargement).
const DELAI_COURT: Duration = Duration::from_secs(5);

/// Après un clic d'Embryon, un envoi de la page est considéré comme sa conséquence.
const SUITE_D_UN_CLIC: Duration = Duration::from_secs(10);

/// Ce qu'Embryon a fait dans la page affichée, et les envois déjà jugés.
#[derive(Default)]
struct Envois {
    dernier_clic: Option<Instant>,
    /// Ce qu'Embryon a écrit dans la page : tout envoi peut le contenir.
    saisies: Vec<String>,
    /// Destination → réponse de Jérémie.
    decisions: HashMap<String, bool>,
}

impl Envois {
    /// Un envoi fait maintenant peut-il être dû à Embryon ?
    fn dus_a_embryon(&self) -> bool {
        !self.saisies.is_empty()
            || self
                .dernier_clic
                .is_some_and(|t| t.elapsed() < SUITE_D_UN_CLIC)
    }
}

/// Ce que le navigateur signale à l'interface.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BrowserEvent {
    /// La page a changé.
    Page { url: String, titre: String },
    /// Qui a la main.
    Controle { embryon: bool },
    /// Pubs et traqueurs bloqués depuis le démarrage.
    Shields { bloques: u64 },
    /// La page n'est pas ce qu'Embryon cherchait (vérification humaine, refus…) :
    /// Jérémie peut la voir dans le panneau.
    Obstacle { url: String, raison: String },
    /// Navigateur fermé.
    Ferme,
}

/// Une entrée du journal de navigation (stocké chiffré par l'application).
#[derive(Debug, Clone, Serialize)]
pub struct JournalEntry {
    /// Adresse visitée.
    pub url: String,
    /// Qui a navigué : `embryon` ou `jeremie`.
    pub par: String,
}

/// Lecture d'une page pour le modèle.
#[derive(Debug, Clone, Serialize)]
pub struct PageLue {
    /// Adresse.
    pub url: String,
    /// Titre.
    pub titre: String,
    /// Morceau de texte demandé.
    pub texte: String,
    /// Numéro du morceau (à partir de 1).
    pub partie: usize,
    /// Nombre de morceaux.
    pub parties: usize,
    /// Éléments utilisables.
    pub elements: Vec<Element>,
}

type EventSink = Arc<dyn Fn(BrowserEvent) + Send + Sync>;
type JournalSink = Arc<dyn Fn(JournalEntry) + Send + Sync>;

/// Où vit un élément : session DevTools et monde isolé d'Embryon dans son cadre.
#[derive(Debug, Clone)]
struct Cible {
    session: String,
    contexte: i64,
}

/// Cadres lus au plus dans une page.
const CADRES_MAX: usize = 25;
/// Un cadre qui ne répond pas ne doit pas retenir la lecture.
const DELAI_CADRE: Duration = Duration::from_secs(3);

struct Shared {
    cdp: Cdp,
    session: String,
    target_id: String,
    garde: Garde,
    approbations: Arc<Approbations>,
    /// Embryon a la main (sinon : Jérémie, depuis le panneau).
    agent: AtomicBool,
    /// Un envoi de données vient d'être validé (jusqu'à cet instant).
    envoi_valide_jusqua: Mutex<Option<Instant>>,
    envois: Mutex<Envois>,
    /// Une seule question à la fois pour les envois en arrière-plan.
    question: Mutex<()>,
    /// Envois retenus en attendant la réponse de Jérémie.
    retenus: AtomicUsize,
    elements: Mutex<Vec<(Element, Cible)>>,
    /// Cadres d'un autre site : session → (cadre, session parente).
    cadres: Mutex<HashMap<String, (String, String)>>,
    popups: Mutex<HashSet<String>>,
    on_event: Mutex<Option<EventSink>>,
    on_journal: Mutex<Option<JournalSink>>,
    shields: Option<Arc<Shields>>,
    /// Adresse de la page (source des requêtes, pour le bloqueur).
    page_url: Mutex<String>,
    /// Nom (aléatoire) de la liaison qui signale une action de Jérémie dans la page.
    liaison: String,
    /// Les événements d'entrée jusqu'à cet instant viennent d'Embryon.
    entree_agent_jusqua: Mutex<Instant>,
    /// Moment où le réseau de la page s'est calmé (événement « networkAlmostIdle »),
    /// remis à zéro à chaque navigation.
    reseau_calme: Mutex<Option<Instant>>,
}

impl Shared {
    fn emit(&self, ev: BrowserEvent) {
        let sink = self.on_event.lock().expect("on_event").clone();
        if let Some(f) = sink {
            f(ev);
        }
    }

    fn call(&self, method: &str, params: Value) -> Result<Value> {
        self.cdp.call(method, params, Some(&self.session))
    }
}

/// Le navigateur.
pub struct Navigateur {
    shared: Arc<Shared>,
    child: Mutex<Option<Child>>,
    cfg: BrowserConfig,
}

/// Script injecté dans chaque page : signale les clics et touches authentiques
/// (de Jérémie) par la liaison, puis efface la liaison pour que la page ne
/// puisse pas s'en servir.
fn script_humain(liaison: &str) -> String {
    format!(
        r#"(() => {{
  const f = window["{liaison}"];
  try {{ delete window["{liaison}"]; }} catch (e) {{}}
  if (typeof f !== "function") return;
  let t = 0;
  const h = (e) => {{
    if (!e.isTrusted) return;
    const n = Date.now();
    if (n - t < 400) return;
    t = n;
    try {{ f("1"); }} catch (e) {{}}
  }};
  addEventListener("pointerdown", h, true);
  addEventListener("keydown", h, true);
}})()"#
    )
}

fn suivre_les_cadres() -> Value {
    json!({"autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true})
}

fn nom_aleatoire() -> String {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut x = (n as u64) ^ (std::process::id() as u64).rotate_left(32) ^ 0x9E37_79B9_7F4A_7C15;
    // xorshift : imprévisible pour une page web, sans dépendance de plus.
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    format!("__e{x:016x}")
}

impl Navigateur {
    /// Lance un navigateur Chromium à part (essais et CI) et s'y connecte.
    pub fn lancer(
        exe: &std::path::Path,
        headless: bool,
        cfg: &BrowserConfig,
        approbations: Arc<Approbations>,
        shields: Option<Arc<Shields>>,
    ) -> Result<Arc<Self>> {
        let (child, ws) = externe::launch(&LaunchOptions {
            exe: exe.to_path_buf(),
            profile_dir: cfg.profile_dir.clone(),
            headless,
            visible: true,
            width: 1280,
            height: 900,
        })?;
        Self::connecter(&ws, cfg, approbations, shields, Some(child))
    }

    /// Se connecte à un navigateur déjà lancé (l'onglet WebView2 de la fenêtre)
    /// par son adresse DevTools locale.
    pub fn connecter(
        ws: &str,
        cfg: &BrowserConfig,
        approbations: Arc<Approbations>,
        shields: Option<Arc<Shields>>,
        child: Option<Child>,
    ) -> Result<Arc<Self>> {
        let cdp = Cdp::connect(ws)?;
        let events = cdp.subscribe();

        // L'onglet d'Embryon. Dans la fenêtre (WebView2, pas de `child`), le port DevTools
        // s'ouvre avant que la page existe : on l'attend au lieu de créer un onglet caché,
        // que Jérémie ne verrait pas et qui ne s'afficherait jamais.
        let t0 = Instant::now();
        let target_id = loop {
            let targets = cdp.call("Target.getTargets", json!({}), None)?;
            let page = targets["targetInfos"].as_array().and_then(|a| {
                a.iter()
                    .find(|t| t["type"] == "page" && t["url"] == "about:blank")
                    .or_else(|| a.iter().find(|t| t["type"] == "page"))
                    .and_then(|t| t["targetId"].as_str())
                    .map(str::to_owned)
            });
            match page {
                Some(t) => break t,
                None if child.is_none() && t0.elapsed() < Duration::from_secs(15) => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                None if child.is_none() => {
                    bail!("l'onglet du navigateur n'est pas apparu en 15 s")
                }
                None => {
                    break cdp.call("Target.createTarget", json!({"url": "about:blank"}), None)?
                        ["targetId"]
                        .as_str()
                        .ok_or_else(|| anyhow!("onglet non créé"))?
                        .to_owned()
                }
            }
        };
        tracing::info!(
            "navigateur : onglet trouvé en {} ms",
            t0.elapsed().as_millis()
        );
        let session = cdp.call(
            "Target.attachToTarget",
            json!({"targetId": target_id, "flatten": true}),
            None,
        )?["sessionId"]
            .as_str()
            .ok_or_else(|| anyhow!("onglet inaccessible"))?
            .to_owned();
        let _ = cdp.call("Target.setDiscoverTargets", json!({"discover": true}), None);

        let shared = Arc::new(Shared {
            cdp,
            session,
            target_id,
            garde: Garde::new(&cfg.sites_bloques).avec_locales(&cfg.adresses_locales),
            approbations,
            agent: AtomicBool::new(true),
            envoi_valide_jusqua: Mutex::new(None),
            envois: Mutex::default(),
            question: Mutex::new(()),
            retenus: AtomicUsize::new(0),
            elements: Mutex::new(Vec::new()),
            cadres: Mutex::default(),
            popups: Mutex::new(HashSet::new()),
            on_event: Mutex::new(None),
            on_journal: Mutex::new(None),
            shields,
            page_url: Mutex::new(String::new()),
            liaison: nom_aleatoire(),
            entree_agent_jusqua: Mutex::new(Instant::now()),
            reseau_calme: Mutex::new(None),
        });
        shared.call("Page.enable", json!({}))?;
        let _ = shared.call("Page.setLifecycleEventsEnabled", json!({"enabled": true}));
        shared.call("Runtime.enable", json!({}))?;
        shared.call("Runtime.addBinding", json!({"name": shared.liaison}))?;
        shared.call(
            "Page.addScriptToEvaluateOnNewDocument",
            json!({"source": script_humain(&shared.liaison)}),
        )?;
        // Toute requête passe par nous : Shields pour les ressources, garde pour
        // les documents (formulaires, téléchargements).
        shared.call(
            "Fetch.enable",
            json!({"patterns": [{"urlPattern": "*", "requestStage": "Request"}]}),
        )?;
        // Les cadres d'un autre site tournent à part : sans cela, leurs requêtes
        // échapperaient aux Shields et à la garde. Chacun attend d'être surveillé.
        let _ = shared.call("Target.setAutoAttach", suivre_les_cadres());
        // Les sites n'ont ni micro, ni caméra, ni position, ni notifications :
        // seule la perception d'Embryon (avec ses interrupteurs) s'en sert.
        for name in [
            "audioCapture",
            "videoCapture",
            "geolocation",
            "notifications",
        ] {
            let _ = shared.cdp.call(
                "Browser.setPermission",
                json!({"permission": {"name": name}, "setting": "denied"}),
                None,
            );
        }
        // Dans la fenêtre, c'est elle qui trie les téléchargements ; un navigateur lancé
        // à part n'a personne pour cela, il n'en fait donc aucun.
        if child.is_some() {
            let _ = shared.cdp.call(
                "Browser.setDownloadBehavior",
                json!({"behavior": "deny"}),
                None,
            );
        }

        {
            let shared = shared.clone();
            std::thread::Builder::new()
                .name("embryon-navigateur".into())
                .spawn(move || {
                    while let Ok(ev) = events.recv() {
                        handle_event(&shared, ev);
                    }
                    shared.emit(BrowserEvent::Ferme);
                })
                .context("fil du navigateur")?;
        }

        Ok(Arc::new(Self {
            shared,
            child: Mutex::new(child),
            cfg: cfg.clone(),
        }))
    }

    /// Pubs et traqueurs bloqués depuis le démarrage.
    pub fn bloques(&self) -> u64 {
        self.shared.shields.as_ref().map_or(0, |s| s.bloques())
    }

    /// Embryon a-t-il la main (sinon Jérémie) ?
    pub fn embryon_a_la_main(&self) -> bool {
        self.shared.agent.load(Ordering::SeqCst)
    }

    /// Le navigateur tourne-t-il encore ?
    pub fn is_alive(&self) -> bool {
        !self.shared.cdp.is_closed()
    }

    /// Fonction appelée pour chaque événement (images du panneau, page…).
    pub fn on_event(&self, f: impl Fn(BrowserEvent) + Send + Sync + 'static) {
        *self.shared.on_event.lock().expect("on_event") = Some(Arc::new(f));
    }

    /// Fonction appelée à chaque page visitée (journal).
    pub fn on_journal(&self, f: impl Fn(JournalEntry) + Send + Sync + 'static) {
        *self.shared.on_journal.lock().expect("on_journal") = Some(Arc::new(f));
    }

    fn take_control(&self) {
        if !self.shared.agent.swap(true, Ordering::SeqCst) {
            self.shared.emit(BrowserEvent::Controle { embryon: true });
        }
    }

    fn eval(&self, expr: &str) -> Result<Value> {
        let r = self.shared.call(
            "Runtime.evaluate",
            json!({"expression": expr, "returnByValue": true, "awaitPromise": true}),
        )?;
        if let Some(ex) = r.get("exceptionDetails") {
            bail!(
                "erreur dans la page : {}",
                ex["exception"]["description"]
                    .as_str()
                    .or(ex["text"].as_str())
                    .unwrap_or("?")
            );
        }
        Ok(r["result"]["value"].clone())
    }

    /// Évaluation qui doit répondre vite : une page figée fait échouer l'outil en
    /// quelques secondes au lieu de le laisser attendre 30 s à chaque appel.
    fn eval_court(&self, expr: &str) -> Result<Value> {
        let r = self
            .shared
            .cdp
            .call_timeout(
                "Runtime.evaluate",
                json!({"expression": expr, "returnByValue": true}),
                Some(&self.shared.session),
                DELAI_COURT,
            )
            .map_err(|_| {
                anyhow!(
                    "la page ne répond plus (rien en {} s)",
                    DELAI_COURT.as_secs()
                )
            })?;
        Ok(r["result"]["value"].clone())
    }

    /// Adresse actuelle.
    pub fn url(&self) -> Result<String> {
        Ok(self
            .eval_court("location.href")?
            .as_str()
            .unwrap_or_default()
            .to_owned())
    }

    fn wait_loaded(&self, timeout: Duration) {
        let t0 = Instant::now();
        // Laisser la navigation démarrer.
        std::thread::sleep(Duration::from_millis(150));
        while t0.elapsed() < timeout {
            if let Ok(v) = self.eval_court("document.readyState") {
                if v == "complete" || v == "interactive" && t0.elapsed() > Duration::from_secs(3) {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        // Vraie fin du chargement : les pages de résultats arrivent souvent en plusieurs fois
        // après « complete ». On lit dès que le texte est présent et ne bouge plus (trois
        // relevés égaux, 0,5 s), ou quand le réseau s'est calmé ; au plus 8 s de plus. Le
        // réseau seul ne suffit pas : certains sites (Brave, 26/12) gardent des connexions
        // ouvertes et ne sont jamais « au repos ».
        let t2 = Instant::now();
        let mut precedent = -1i64;
        let mut stables = 0;
        while self.shared.reseau_calme.lock().expect("reseau").is_none()
            && t2.elapsed() < Duration::from_secs(8)
            && t0.elapsed() < timeout + Duration::from_secs(8)
        {
            let n = self
                .eval_court("document.body ? document.body.innerText.length : 0")
                .ok()
                .and_then(|v| v.as_i64())
                .unwrap_or(-1);
            if n > 0 && n == precedent {
                stables += 1;
                if stables >= 2 {
                    break;
                }
            } else {
                stables = 0;
            }
            precedent = n;
            std::thread::sleep(Duration::from_millis(250));
        }
        // Les pages modernes finissent leur rendu juste après.
        std::thread::sleep(Duration::from_millis(300));
        // Un envoi attend la réponse de Jérémie : la suite de la page en dépend.
        let t1 = Instant::now();
        let mut attendu = false;
        while self.shared.retenus.load(Ordering::SeqCst) > 0 && t1.elapsed() < DELAI_VALIDATION {
            attendu = true;
            std::thread::sleep(Duration::from_millis(100));
        }
        if attendu {
            std::thread::sleep(Duration::from_millis(500));
        }
    }

    fn ask(&self, categorie: &str, raison: &str) -> Result<()> {
        if self.shared.approbations.demander(
            categorie,
            &format!("Embryon veut {raison}"),
            &self.url().unwrap_or_default(),
            DELAI_VALIDATION,
        ) {
            *self.shared.envoi_valide_jusqua.lock().expect("envoi") =
                Some(Instant::now() + Duration::from_secs(5));
            Ok(())
        } else {
            bail!("Jérémie n'a pas validé : {raison}")
        }
    }

    fn check(&self, v: Verdict) -> Result<()> {
        match v {
            Verdict::Libre => Ok(()),
            Verdict::Bloque(r) => bail!("refusé : {r}"),
            Verdict::AValider(cat, r) => self.ask(cat, &r),
        }
    }

    fn refuser_reseau_local(&self, url: &str) -> Result<()> {
        if self.shared.garde.reseau_local(url, true) {
            bail!(
                "refusé : {url} est sur le PC ou le réseau de la maison (box…). Seul Jérémie \
                 peut l'ouvrir et s'en servir, depuis le panneau"
            );
        }
        Ok(())
    }

    /// Va à une adresse (ajoute `https://` si besoin).
    pub fn naviguer(&self, url: &str) -> Result<String> {
        self.take_control();
        let url = normalize_url(url);
        self.refuser_reseau_local(&url)?;
        self.check(self.shared.garde.url(&url))?;
        let t0 = Instant::now();
        *self.shared.reseau_calme.lock().expect("reseau") = None;
        let r = self
            .shared
            .cdp
            .call_timeout(
                "Page.navigate",
                json!({"url": url}),
                Some(&self.shared.session),
                Duration::from_secs(30),
            )
            .map_err(|_| anyhow!("le site n'a pas répondu en 30 s"))?;
        if let Some(err) = r.get("errorText").and_then(Value::as_str) {
            bail!("page inaccessible ({err})");
        }
        let t1 = t0.elapsed();
        self.wait_loaded(Duration::from_secs(30));
        let fin = self.url();
        tracing::info!(
            "navigateur : {url} demandée en {} ms, chargée en {} ms ({})",
            t1.as_millis(),
            t0.elapsed().as_millis(),
            if fin.is_ok() { "ok" } else { "page figée" }
        );
        fin
    }

    /// Jérémie tape une adresse dans la barre du panneau : il a la main
    /// (seuls les sites interdits sont refusés).
    pub fn naviguer_par_jeremie(&self, url: &str) -> Result<()> {
        if self.shared.agent.swap(false, Ordering::SeqCst) {
            self.shared.emit(BrowserEvent::Controle { embryon: false });
        }
        let url = normalize_url(url);
        if let Verdict::Bloque(r) = self.shared.garde.url(&url) {
            bail!("refusé : {r}");
        }
        self.shared.call("Page.navigate", json!({"url": url}))?;
        Ok(())
    }

    /// Lance une recherche web (Brave Search par défaut).
    pub fn chercher(&self, requete: &str) -> Result<String> {
        let q: String = url_encode(requete);
        self.naviguer(&self.cfg.recherche.replace("{q}", &q))
    }

    /// Obstacle sur la page lue (vérification humaine, refus, page vide…), signalé à
    /// Jérémie dans le panneau.
    pub fn obstacle(&self, lue: &PageLue) -> Option<String> {
        let o = crate::obstacles::reconnaitre(&lue.titre, &lue.texte)?;
        let raison = o.raison(&crate::adresses::hote(&lue.url).unwrap_or_default());
        tracing::warn!("navigateur : obstacle sur {} : {raison}", lue.url);
        self.shared.emit(BrowserEvent::Obstacle {
            url: lue.url.clone(),
            raison: raison.clone(),
        });
        Some(raison)
    }

    /// Cherche avec le moteur des réglages puis, s'il oppose un obstacle ou échoue, avec
    /// les moteurs de secours, dans l'ordre. Renvoie la première vraie page de résultats
    /// et les obstacles rencontrés en chemin.
    pub fn chercher_partout(&self, requete: &str) -> Result<(PageLue, Vec<String>)> {
        let q: String = url_encode(requete);
        let mut moteurs = vec![self.cfg.recherche.clone()];
        moteurs.extend(
            crate::obstacles::MOTEURS_DE_SECOURS
                .iter()
                .filter(|m| **m != self.cfg.recherche)
                .map(|m| m.to_string()),
        );
        let mut notes = Vec::new();
        for m in moteurs {
            let url = m.replace("{q}", &q);
            let lue = match self.naviguer(&url).and_then(|_| self.lire(1)) {
                Ok(l) => l,
                Err(e) => {
                    let hote = crate::adresses::hote(&url).unwrap_or_default();
                    notes.push(format!("{hote} : {e:#}"));
                    continue;
                }
            };
            match self.obstacle(&lue) {
                Some(r) => notes.push(r),
                None => return Ok((lue, notes)),
            }
        }
        bail!(
            "aucun moteur de recherche n'a donné de résultats : {}",
            notes.join(" ; ")
        )
    }

    /// Page précédente.
    pub fn retour(&self) -> Result<String> {
        self.take_control();
        self.retour_sans_controle()
    }

    /// Page précédente, demandée par Jérémie depuis le panneau.
    pub fn retour_par_jeremie(&self) -> Result<String> {
        if self.shared.agent.swap(false, Ordering::SeqCst) {
            self.shared.emit(BrowserEvent::Controle { embryon: false });
        }
        self.retour_sans_controle()
    }

    fn retour_sans_controle(&self) -> Result<String> {
        self.eval("history.back()")?;
        self.wait_loaded(Duration::from_secs(10));
        self.url()
    }

    /// Fait défiler la page (`vers_le_bas` sinon vers le haut).
    pub fn defiler(&self, vers_le_bas: bool) -> Result<()> {
        self.take_control();
        let dir = if vers_le_bas { 1 } else { -1 };
        self.eval(&format!("window.scrollBy(0, {dir} * innerHeight * 0.8)"))?;
        Ok(())
    }

    /// Cadres de la page, elle-même en premier : cible et adresse.
    fn cadres(&self) -> Result<Vec<(Cible, String)>> {
        let autres: Vec<String> = {
            let c = self.shared.cadres.lock().expect("cadres");
            c.keys().cloned().collect()
        };
        let mut cadres = Vec::new();
        for (i, session) in std::iter::once(self.shared.session.clone())
            .chain(autres)
            .enumerate()
        {
            let lus = self.cadres_de(&session, CADRES_MAX - cadres.len());
            match lus {
                Ok(l) => cadres.extend(l),
                Err(e) if i == 0 => return Err(e),
                Err(e) => tracing::debug!("cadre illisible : {e:#}"),
            }
        }
        Ok(cadres)
    }

    fn cadres_de(&self, session: &str, max: usize) -> Result<Vec<(Cible, String)>> {
        let cdp = &self.shared.cdp;
        let arbre = cdp.call_timeout("Page.getFrameTree", json!({}), Some(session), DELAI_CADRE)?;
        let mut a_voir = vec![&arbre["frameTree"]];
        let mut cadres = Vec::new();
        while let Some(noeud) = a_voir.pop() {
            if cadres.len() >= max {
                break;
            }
            if let Some(enfants) = noeud["childFrames"].as_array() {
                a_voir.extend(enfants.iter().rev());
            }
            let monde = cdp.call_timeout(
                "Page.createIsolatedWorld",
                json!({"frameId": noeud["frame"]["id"], "worldName": "embryon"}),
                Some(session),
                DELAI_CADRE,
            );
            // Un cadre peut disparaître pendant la lecture.
            let Some(contexte) = monde.ok().and_then(|m| m["executionContextId"].as_i64()) else {
                continue;
            };
            cadres.push((
                Cible {
                    session: session.to_owned(),
                    contexte,
                },
                noeud["frame"]["url"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
            ));
        }
        Ok(cadres)
    }

    fn eval_dans(&self, c: &Cible, expr: &str) -> Result<String> {
        let r = self.shared.cdp.call_timeout(
            "Runtime.evaluate",
            json!({"expression": expr, "contextId": c.contexte, "returnByValue": true}),
            Some(&c.session),
            DELAI_CADRE,
        )?;
        if let Some(ex) = r.get("exceptionDetails") {
            bail!("lecture du cadre : {}", ex["exception"]["description"]);
        }
        Ok(r["result"]["value"].as_str().unwrap_or_default().to_owned())
    }

    /// Lit la page : texte nettoyé (morceau `partie`, à partir de 1) et éléments utilisables,
    /// y compris dans ses cadres (paiement, cookies, connexion) et ses composants isolés.
    pub fn lire(&self, partie: usize) -> Result<PageLue> {
        let url = self.url()?;
        let hote = |u: &str| crate::adresses::hote(u).unwrap_or_default();
        let cadres = self.cadres()?;
        let mut elements: Vec<(Element, Cible)> = Vec::new();
        let mut html = String::new();
        let mut a_part = String::new();
        for (i, (cible, adresse)) in cadres.iter().enumerate() {
            let trouves = match self.eval_dans(cible, &extraction::annotate_js(elements.len())) {
                Ok(t) => extraction::parse_elements(&t),
                Err(e) if i == 0 => return Err(e),
                Err(_) => continue,
            };
            let site = match hote(adresse) {
                h if i == 0 || h == hote(&url) => String::new(),
                h => h,
            };
            elements.extend(trouves.into_iter().take(ELEMENTS_MAX).map(|e| {
                let e = Element {
                    cadre: site.clone(),
                    ..e
                };
                (e, cible.clone())
            }));
            if i == 0 {
                html = self.eval_dans(cible, HTML_JS)?;
            } else if let Ok(t) = self.eval_dans(cible, TEXTE_JS) {
                if !t.trim().is_empty() {
                    a_part.push_str(&format!("\n\n[Cadre de la page {site}]\n{}", t.trim()));
                }
            }
        }
        *self.shared.elements.lock().expect("elements") = elements.clone();
        let (titre, mut texte) = extraction::clean_text(&html, &url);
        texte.push_str(&a_part);
        let morceaux = extraction::chunks(&texte, self.cfg.max_caracteres);
        let parties = morceaux.len();
        let partie = partie.clamp(1, parties);
        Ok(PageLue {
            url,
            titre,
            texte: morceaux[partie - 1].clone(),
            partie,
            parties,
            elements: elements.into_iter().map(|(e, _)| e).collect(),
        })
    }

    fn element(&self, id: u32) -> Result<(Element, Cible)> {
        self.shared
            .elements
            .lock()
            .expect("elements")
            .iter()
            .find(|(e, _)| e.id == id)
            .cloned()
            .ok_or_else(|| anyhow!("élément {id} inconnu : relis la page d'abord"))
    }

    /// Référence DevTools d'un élément numéroté.
    fn objet(&self, id: u32, c: &Cible) -> Result<String> {
        let r = self.shared.cdp.call(
            "Runtime.evaluate",
            json!({"expression": extraction::element_js(id), "contextId": c.contexte}),
            Some(&c.session),
        );
        r.ok()
            .and_then(|r| r["result"]["objectId"].as_str().map(str::to_owned))
            .ok_or_else(|| anyhow!("élément {id} disparu : relis la page"))
    }

    fn appeler(&self, objet: &str, c: &Cible, fonction: &str, args: Value) -> Result<Value> {
        let r = self.shared.cdp.call(
            "Runtime.callFunctionOn",
            json!({
                "objectId": objet, "functionDeclaration": fonction, "arguments": args,
                "returnByValue": true, "userGesture": true
            }),
            Some(&c.session),
        )?;
        if let Some(ex) = r.get("exceptionDetails") {
            bail!("erreur dans la page : {}", ex["exception"]["description"]);
        }
        Ok(r["result"]["value"].clone())
    }

    /// Centre d'un élément dans la fenêtre, après l'avoir fait défiler à l'écran ;
    /// `None` si autre chose le recouvre.
    fn centre(&self, id: u32, objet: &str, c: &Cible) -> Result<Option<(f64, f64)>> {
        let etat = self.appeler(objet, c, extraction::MONTRER_FN, json!([]))?;
        match etat.as_str() {
            Some("dessus") => {}
            Some("cache") => return Ok(None),
            _ => bail!("élément {id} disparu : relis la page"),
        }
        if c.session != self.shared.session {
            // Le défilement passe d'un processus à l'autre.
            std::thread::sleep(Duration::from_millis(100));
        }
        let coins = |q: &Value| -> Option<(f64, f64)> {
            let v: Vec<f64> = q.as_array()?.iter().filter_map(Value::as_f64).collect();
            (v.len() == 8).then(|| {
                (
                    (v[0] + v[2] + v[4] + v[6]) / 4.0,
                    (v[1] + v[3] + v[5] + v[7]) / 4.0,
                )
            })
        };
        let cdp = &self.shared.cdp;
        let quads = cdp.call(
            "DOM.getContentQuads",
            json!({"objectId": objet}),
            Some(&c.session),
        )?;
        let Some((mut x, mut y)) = coins(&quads["quads"][0]) else {
            return Ok(None);
        };
        // Un cadre d'un autre site compte depuis son propre coin : on remonte à la page.
        let mut session = c.session.clone();
        while session != self.shared.session {
            let (cadre, parente) = self
                .shared
                .cadres
                .lock()
                .expect("cadres")
                .get(&session)
                .cloned()
                .ok_or_else(|| anyhow!("élément {id} disparu : relis la page"))?;
            let hote = cdp.call(
                "DOM.getFrameOwner",
                json!({"frameId": cadre}),
                Some(&parente),
            )?;
            let boite = cdp.call(
                "DOM.getBoxModel",
                json!({"backendNodeId": hote["backendNodeId"]}),
                Some(&parente),
            )?;
            let coin = &boite["model"]["content"];
            x += coin[0].as_f64().unwrap_or(0.0);
            y += coin[1].as_f64().unwrap_or(0.0);
            session = parente;
        }
        Ok(Some((x, y)))
    }

    /// Le geste sur cet élément demande-t-il l'accord de Jérémie ?
    fn check_element(&self, v: Verdict, e: &Element) -> Result<()> {
        match v {
            Verdict::AValider(cat, r) if !e.cadre.is_empty() => {
                self.ask(cat, &format!("{r}, dans un cadre de {}", e.cadre))
            }
            v => self.check(v),
        }
    }

    fn agent_input(&self) {
        *self.shared.entree_agent_jusqua.lock().expect("entree") =
            Instant::now() + Duration::from_millis(1500);
    }

    fn mouse_click(&self, x: f64, y: f64) -> Result<()> {
        self.agent_input();
        for kind in ["mouseMoved", "mousePressed", "mouseReleased"] {
            self.shared.call(
                "Input.dispatchMouseEvent",
                json!({"type": kind, "x": x, "y": y, "button": if kind == "mouseMoved" {"none"} else {"left"}, "clickCount": 1}),
            )?;
        }
        Ok(())
    }

    /// Clique sur un élément numéroté par [`lire`](Self::lire).
    pub fn cliquer(&self, id: u32) -> Result<String> {
        self.take_control();
        self.refuser_reseau_local(&self.url()?)?;
        let (e, cible) = self.element(id)?;
        self.check_element(self.shared.garde.clic(&e), &e)?;
        if e.tag == "a" && e.target == "_blank" && e.href.starts_with("http") {
            // Pas de nouvel onglet : on reste dans celui d'Embryon.
            return self.naviguer(&e.href);
        }
        let objet = self.objet(id, &cible)?;
        let centre = self.centre(id, &objet, &cible)?;
        self.shared.envois.lock().expect("envois").dernier_clic = Some(Instant::now());
        match centre {
            Some((x, y)) => self.mouse_click(x, y)?,
            // Recouvert (bandeau, calque) : c'est lui qu'on active, pas ce qui est dessus.
            None => {
                self.agent_input();
                self.appeler(&objet, &cible, "function () { this.click(); }", json!([]))?;
            }
        }
        self.wait_loaded(Duration::from_secs(10));
        self.url()
    }

    /// Écrit dans un champ ; `envoyer` = appuie ensuite sur Entrée.
    pub fn ecrire(&self, id: u32, texte: &str, envoyer: bool) -> Result<String> {
        self.take_control();
        self.refuser_reseau_local(&self.url()?)?;
        let (e, cible) = self.element(id)?;
        self.check_element(self.shared.garde.saisie(&e, texte, envoyer), &e)?;
        {
            // Un accord donné avant ce texte ne vaut pas pour lui.
            let mut envois = self.shared.envois.lock().expect("envois");
            envois.saisies.push(texte.to_owned());
            envois.decisions.retain(|_, ok| !*ok);
        }
        self.agent_input();
        let objet = self.objet(id, &cible)?;
        if self.appeler(&objet, &cible, extraction::VIDER_FN, json!([]))? != Value::Bool(true) {
            bail!("élément {id} disparu : relis la page");
        }
        self.shared.cdp.call(
            "Input.insertText",
            json!({"text": texte}),
            Some(&cible.session),
        )?;
        if envoyer {
            self.key("Enter", "Enter", 13, Some("\r"))?;
            self.wait_loaded(Duration::from_secs(10));
        }
        self.url()
    }

    /// Choisit une ligne d'une liste déroulante ; renvoie la ligne choisie.
    pub fn choisir(&self, id: u32, option: &str) -> Result<String> {
        self.take_control();
        self.refuser_reseau_local(&self.url()?)?;
        let (_, cible) = self.element(id)?;
        let objet = self.objet(id, &cible)?;
        self.agent_input();
        self.shared.envois.lock().expect("envois").dernier_clic = Some(Instant::now());
        let r = self.appeler(
            &objet,
            &cible,
            extraction::CHOISIR_FN,
            json!([{ "value": option }]),
        )?;
        let r = r.as_str().unwrap_or("?").to_owned();
        if let Some(pourquoi) = r.strip_prefix('?') {
            bail!("« {option} » non choisi : {pourquoi}");
        }
        self.wait_loaded(Duration::from_secs(10));
        Ok(r)
    }

    /// Passe la souris sur un élément (menus qui s'ouvrent au survol).
    pub fn survoler(&self, id: u32) -> Result<()> {
        self.take_control();
        self.refuser_reseau_local(&self.url()?)?;
        let (_, cible) = self.element(id)?;
        let objet = self.objet(id, &cible)?;
        let (x, y) = self
            .centre(id, &objet, &cible)?
            .ok_or_else(|| anyhow!("l'élément {id} est recouvert par un autre"))?;
        self.agent_input();
        self.shared.call(
            "Input.dispatchMouseEvent",
            json!({"type": "mouseMoved", "x": x, "y": y}),
        )?;
        std::thread::sleep(Duration::from_millis(400));
        Ok(())
    }

    /// Appuie sur une touche. Entrée et Espace peuvent envoyer ou acheter : validation.
    pub fn touche(&self, nom: &str) -> Result<()> {
        self.take_control();
        self.refuser_reseau_local(&self.url()?)?;
        let (key, vk, texte) = match nom.trim().to_lowercase().as_str() {
            "échap" | "echap" | "escape" => ("Escape", 27, None),
            "tab" | "tabulation" => ("Tab", 9, None),
            "haut" => ("ArrowUp", 38, None),
            "bas" => ("ArrowDown", 40, None),
            "gauche" => ("ArrowLeft", 37, None),
            "droite" => ("ArrowRight", 39, None),
            "début" | "debut" => ("Home", 36, None),
            "fin" => ("End", 35, None),
            "entrée" | "entree" | "enter" => ("Enter", 13, Some("\r")),
            "espace" => (" ", 32, Some(" ")),
            autre => bail!("touche « {autre} » inconnue"),
        };
        if texte.is_some() {
            self.ask("formulaire", &format!("appuyer sur {nom} dans la page"))?;
        }
        self.shared.envois.lock().expect("envois").dernier_clic = Some(Instant::now());
        let code = if key == " " { "Space" } else { key };
        self.key(key, code, vk, texte)?;
        self.wait_loaded(Duration::from_secs(10));
        Ok(())
    }

    /// Joint un fichier du PC à un champ de fichier, toujours avec l'accord de Jérémie.
    pub fn joindre(&self, id: u32, fichier: &std::path::Path) -> Result<()> {
        self.take_control();
        self.refuser_reseau_local(&self.url()?)?;
        let (e, cible) = self.element(id)?;
        if e.kind != "file" {
            bail!("l'élément {id} n'est pas un champ de fichier");
        }
        let fichier = std::path::absolute(fichier)?;
        if !fichier.is_file() {
            bail!("fichier introuvable : {}", fichier.display());
        }
        self.check_element(
            Verdict::AValider(
                "formulaire",
                format!("donner ce fichier au site : {}", fichier.display()),
            ),
            &e,
        )?;
        let objet = self.objet(id, &cible)?;
        self.agent_input();
        {
            let mut envois = self.shared.envois.lock().expect("envois");
            envois
                .saisies
                .push(format!("(fichier {})", fichier.display()));
        }
        self.shared.cdp.call(
            "DOM.setFileInputFiles",
            json!({"objectId": objet, "files": [fichier.to_string_lossy()]}),
            Some(&cible.session),
        )?;
        self.wait_loaded(Duration::from_secs(10));
        Ok(())
    }

    fn key(&self, key: &str, code: &str, vk: u32, text: Option<&str>) -> Result<()> {
        self.agent_input();
        let mut down =
            json!({"type": "keyDown", "key": key, "code": code, "windowsVirtualKeyCode": vk});
        if let Some(t) = text {
            down["text"] = json!(t);
        }
        self.shared.call("Input.dispatchKeyEvent", down)?;
        self.shared.call(
            "Input.dispatchKeyEvent",
            json!({"type": "keyUp", "key": key, "code": code, "windowsVirtualKeyCode": vk}),
        )?;
        Ok(())
    }

    /// Capture de la partie visible de la page (JPEG).
    pub fn capture(&self) -> Result<Vec<u8>> {
        let r = self.shared.call(
            "Page.captureScreenshot",
            json!({"format": "jpeg", "quality": 75}),
        )?;
        base64::engine::general_purpose::STANDARD
            .decode(r["data"].as_str().unwrap_or_default())
            .context("capture illisible")
    }

    #[doc(hidden)]
    /// Essais : évalue une expression dans la page.
    pub fn essai_eval(&self, expr: &str) -> Result<Value> {
        self.eval(expr)
    }

    #[doc(hidden)]
    /// Essais : clic « humain » (hors des actions d'Embryon), comme Jérémie dans le panneau.
    pub fn essai_clic_humain(&self, x: f64, y: f64) -> Result<()> {
        *self.shared.entree_agent_jusqua.lock().expect("entree") = Instant::now();
        for kind in ["mousePressed", "mouseReleased"] {
            self.shared.call(
                "Input.dispatchMouseEvent",
                json!({"type": kind, "x": x, "y": y, "button": "left", "clickCount": 1}),
            )?;
        }
        Ok(())
    }

    /// Ferme le navigateur (et le processus lancé par [`lancer`](Self::lancer)).
    pub fn fermer(&self) {
        let _ =
            self.shared
                .cdp
                .call_timeout("Browser.close", json!({}), None, Duration::from_secs(3));
        if let Some(mut child) = self.child.lock().expect("child").take() {
            let t0 = Instant::now();
            while t0.elapsed() < Duration::from_secs(5) {
                if let Ok(Some(_)) = child.try_wait() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Navigateur {
    fn drop(&mut self) {
        self.fermer();
    }
}

fn handle_event(shared: &Arc<Shared>, ev: CdpEvent) {
    match ev.method.as_str() {
        "Runtime.bindingCalled" if ev.params["name"].as_str() == Some(&shared.liaison) => {
            let agent_en_cours =
                Instant::now() < *shared.entree_agent_jusqua.lock().expect("entree");
            if !agent_en_cours && shared.agent.swap(false, Ordering::SeqCst) {
                shared.emit(BrowserEvent::Controle { embryon: false });
            }
        }
        "Page.domContentEventFired" if ev.session_id.as_deref() == Some(&shared.session) => {
            if let Some(sh) = shared.shields.clone() {
                let s = shared.clone();
                std::thread::spawn(move || {
                    let url = s.page_url.lock().expect("page_url").clone();
                    let noms: Value = s
                        .call(
                            "Runtime.evaluate",
                            json!({"expression": shields::CLASSES_IDS_JS, "returnByValue": true}),
                        )
                        .ok()
                        .and_then(|r| r["result"]["value"].as_str().map(str::to_owned))
                        .and_then(|t| serde_json::from_str(&t).ok())
                        .unwrap_or(Value::Null);
                    let liste = |k: &str| -> Vec<String> {
                        noms[k]
                            .as_array()
                            .map(|a| {
                                a.iter()
                                    .filter_map(|x| x.as_str().map(str::to_owned))
                                    .collect()
                            })
                            .unwrap_or_default()
                    };
                    let css = sh.css_cosmetique(&url, &liste("classes"), &liste("ids"));
                    if !css.is_empty() {
                        let _ = s.call(
                            "Runtime.evaluate",
                            json!({"expression": shields::inject_css_js(&css)}),
                        );
                    }
                    s.emit(BrowserEvent::Shields {
                        bloques: sh.bloques(),
                    });
                });
            }
        }
        "Page.lifecycleEvent"
            if ev.session_id.as_deref() == Some(&shared.session)
                && ev.params["name"] == "networkAlmostIdle"
                && ev.params["frameId"] == shared.target_id.as_str() =>
        {
            *shared.reseau_calme.lock().expect("reseau") = Some(Instant::now());
        }
        "Page.frameNavigated" if ev.session_id.as_deref() == Some(&shared.session) => {
            let frame = &ev.params["frame"];
            if frame.get("parentId").is_none() {
                let url = frame["url"].as_str().unwrap_or_default().to_owned();
                *shared.page_url.lock().expect("page_url") = url.clone();
                // Nouvelle page : elle n'a encore rien reçu d'Embryon.
                *shared.envois.lock().expect("envois") = Envois::default();
                let par = if shared.agent.load(Ordering::SeqCst) {
                    "embryon"
                } else {
                    "jeremie"
                };
                let journal = shared.on_journal.lock().expect("on_journal").clone();
                if let Some(f) = journal {
                    if url != "about:blank" {
                        f(JournalEntry {
                            url: url.clone(),
                            par: par.into(),
                        });
                    }
                }
                let s = shared.clone();
                // Le titre arrive un peu après.
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(400));
                    let titre = s
                        .call(
                            "Runtime.evaluate",
                            json!({"expression": "document.title", "returnByValue": true}),
                        )
                        .ok()
                        .and_then(|r| r["result"]["value"].as_str().map(str::to_owned))
                        .unwrap_or_default();
                    s.emit(BrowserEvent::Page { url, titre });
                });
            }
        }
        "Target.detachedFromTarget" => {
            let session = ev.params["sessionId"].as_str().unwrap_or_default();
            shared.cadres.lock().expect("cadres").remove(session);
        }
        "Target.attachedToTarget" => {
            let session = ev.params["sessionId"].as_str().unwrap_or_default();
            if session.is_empty() || session == shared.session {
                return;
            }
            // Cadre d'un autre site : mêmes règles que la page, puis il démarre.
            if ev.params["targetInfo"]["type"] == "iframe" {
                let parente = ev.session_id.as_deref().unwrap_or(&shared.session);
                let cadre = ev.params["targetInfo"]["targetId"].as_str();
                shared.cadres.lock().expect("cadres").insert(
                    session.to_owned(),
                    (cadre.unwrap_or_default().to_owned(), parente.to_owned()),
                );
                let s = Some(session);
                let cdp = &shared.cdp;
                cdp.send(
                    "Fetch.enable",
                    json!({"patterns": [{"urlPattern": "*", "requestStage": "Request"}]}),
                    s,
                );
                cdp.send("Target.setAutoAttach", suivre_les_cadres(), s);
                cdp.send("Page.enable", json!({}), s);
                cdp.send("Runtime.enable", json!({}), s);
                cdp.send("Runtime.addBinding", json!({"name": shared.liaison}), s);
                cdp.send(
                    "Page.addScriptToEvaluateOnNewDocument",
                    json!({"source": script_humain(&shared.liaison)}),
                    s,
                );
            }
            shared
                .cdp
                .send("Runtime.runIfWaitingForDebugger", json!({}), Some(session));
        }
        "Fetch.requestPaused" => {
            if ev.params["resourceType"] != "Document" {
                // Ressource de la page : Shields, tout de suite (pas de fil).
                handle_resource(shared, &ev);
            } else {
                let s = shared.clone();
                std::thread::spawn(move || handle_paused(&s, &ev));
            }
        }
        "Target.targetCreated" | "Target.targetInfoChanged" => {
            let info = &ev.params["targetInfo"];
            if info["type"] != "page" {
                return;
            }
            let id = info["targetId"].as_str().unwrap_or_default().to_owned();
            if id == shared.target_id {
                return;
            }
            let from_us = info["openerId"].as_str() == Some(&shared.target_id);
            let known = shared.popups.lock().expect("popups").contains(&id);
            if !(from_us || known) {
                return;
            }
            shared.popups.lock().expect("popups").insert(id.clone());
            let url = info["url"].as_str().unwrap_or_default().to_owned();
            if url.is_empty() || url == "about:blank" {
                return; // l'adresse arrivera avec targetInfoChanged
            }
            shared.popups.lock().expect("popups").remove(&id);
            let s = shared.clone();
            std::thread::spawn(move || {
                let _ = s
                    .cdp
                    .call("Target.closeTarget", json!({"targetId": id}), None);
                if s.garde.url(&url) == Verdict::Libre {
                    let _ = s.call("Page.navigate", json!({"url": url}));
                }
            });
        }
        _ => {}
    }
}

/// Laisse partir une requête retenue, ou l'annule.
fn trancher(shared: &Shared, ev: &CdpEvent, ok: bool, raison: &str) {
    let id = ev.params["requestId"].as_str().unwrap_or_default();
    let session = ev.session_id.as_deref();
    if ok {
        shared
            .cdp
            .send("Fetch.continueRequest", json!({"requestId": id}), session);
    } else {
        shared.cdp.send(
            "Fetch.failRequest",
            json!({"requestId": id, "errorReason": raison}),
            session,
        );
    }
}

/// Destination d'un envoi, pour ne poser la question qu'une fois par page : méthode,
/// adresse sans ses paramètres, et nom de l'opération pour GraphQL (où tout passe par la
/// même adresse, une lecture comme une commande).
fn destination(methode: &str, url: &str, corps: &str) -> String {
    let adresse = url.split(['?', '#']).next().unwrap_or(url);
    let operation = serde_json::from_str::<Value>(corps)
        .ok()
        .and_then(|v| v["operationName"].as_str().map(str::to_owned))
        .unwrap_or_default();
    format!("{methode} {adresse} {operation}")
}

/// Ressource demandée par la page : Shields, réseau local, envoi en arrière-plan.
fn handle_resource(shared: &Arc<Shared>, ev: &CdpEvent) {
    let p = &ev.params;
    let url = p["request"]["url"].as_str().unwrap_or_default();
    let genre = p["resourceType"].as_str().unwrap_or("Other");
    let source = shared.page_url.lock().expect("page_url").clone();
    if shared
        .shields
        .as_ref()
        .is_some_and(|sh| sh.bloquer(url, &source, genre))
    {
        return trancher(shared, ev, false, "BlockedByClient");
    }
    if !shared.agent.load(Ordering::SeqCst) {
        return trancher(shared, ev, true, "");
    }
    // Une page du web n'a pas à joindre le réseau de la maison par Embryon (une page
    // locale, ouverte par Jérémie, garde ses propres ressources).
    if shared.garde.reseau_local(url, false) && !shared.garde.reseau_local(&source, false) {
        return trancher(shared, ev, false, "AccessDenied");
    }
    let methode = p["request"]["method"].as_str().unwrap_or("GET");
    let lecture = ["GET", "HEAD", "OPTIONS"]
        .iter()
        .any(|m| methode.eq_ignore_ascii_case(m));
    if lecture || !shared.envois.lock().expect("envois").dus_a_embryon() {
        return trancher(shared, ev, true, "");
    }
    // Balise de suivi (sendBeacon, ping) : la page n'en attend pas de réponse.
    if matches!(genre, "Ping" | "CSPViolationReport") {
        return trancher(shared, ev, false, "BlockedByClient");
    }
    // L'action vient d'être validée par Jérémie : cet envoi en est la suite.
    if shared
        .envoi_valide_jusqua
        .lock()
        .expect("envoi")
        .is_some_and(|t| Instant::now() < t)
    {
        return trancher(shared, ev, true, "");
    }
    let corps = p["request"]["postData"].as_str().unwrap_or_default();
    let cle = destination(methode, url, corps);
    if let Some(ok) = shared.envois.lock().expect("envois").decisions.get(&cle) {
        return trancher(shared, ev, *ok, "Aborted");
    }
    shared.retenus.fetch_add(1, Ordering::SeqCst);
    let s = shared.clone();
    let ev = ev.clone();
    let titre = format!(
        "La page veut envoyer des données à {}",
        crate::adresses::hote(url).unwrap_or_default()
    );
    let mut detail = format!("{methode} {url}");
    let ecrit = shared.envois.lock().expect("envois").saisies.join(" / ");
    if !ecrit.is_empty() {
        let debut: String = ecrit.chars().take(300).collect();
        detail.push_str(&format!("\nEmbryon a écrit dans cette page : {debut}"));
    }
    if !corps.is_empty() {
        let debut: String = corps.chars().take(400).collect();
        detail.push_str(&format!("\nContenu : {debut}"));
        if debut.len() < corps.len() {
            detail.push('…');
        }
    }
    std::thread::spawn(move || {
        let ok = {
            let _tour = s.question.lock().unwrap_or_else(|e| e.into_inner());
            let deja = s
                .envois
                .lock()
                .expect("envois")
                .decisions
                .get(&cle)
                .copied();
            deja.unwrap_or_else(|| {
                let ok = s
                    .approbations
                    .demander("formulaire", &titre, &detail, DELAI_VALIDATION);
                s.envois.lock().expect("envois").decisions.insert(cle, ok);
                ok
            })
        };
        trancher(&s, &ev, ok, "Aborted");
        s.retenus.fetch_sub(1, Ordering::SeqCst);
    });
}

fn handle_paused(shared: &Arc<Shared>, ev: &CdpEvent) {
    let p = &ev.params;
    let id = p["requestId"].as_str().unwrap_or_default().to_owned();
    let req = &p["request"];
    let method = req["method"].as_str().unwrap_or("GET");
    let url = req["url"].as_str().unwrap_or_default();
    let session = ev.session_id.as_deref();
    let source = shared.page_url.lock().expect("page_url").clone();
    let ferme = shared.agent.load(Ordering::SeqCst)
        && !shared.garde.reseau_local(&source, false)
        && shared.garde.reseau_local(url, true);
    let verdict = if ferme {
        Verdict::Bloque(format!("{url} est sur le réseau local"))
    } else {
        shared.garde.requete(method, url)
    };
    let ok = match verdict {
        Verdict::Libre => true,
        Verdict::Bloque(_) => false,
        Verdict::AValider(cat, raison) => {
            // Une validation ne sert qu'une fois.
            let recent = shared
                .envoi_valide_jusqua
                .lock()
                .expect("envoi")
                .take()
                .is_some_and(|t| Instant::now() < t);
            if recent || (!shared.agent.load(Ordering::SeqCst) && cat == "formulaire") {
                // Déjà validé, ou c'est Jérémie lui-même qui envoie depuis le panneau.
                true
            } else if !shared.agent.load(Ordering::SeqCst) {
                // Jérémie télécharge lui-même un programme : on lui redemande.
                shared.approbations.demander(
                    cat,
                    &format!("Confirmer : {raison}"),
                    url,
                    DELAI_VALIDATION,
                )
            } else {
                shared.approbations.demander(
                    cat,
                    &format!("La page veut {raison}"),
                    url,
                    DELAI_VALIDATION,
                )
            }
        }
    };
    let _ = if ok {
        shared
            .cdp
            .call("Fetch.continueRequest", json!({"requestId": id}), session)
    } else {
        shared.cdp.call(
            "Fetch.failRequest",
            json!({"requestId": id, "errorReason": "Aborted"}),
            session,
        )
    };
}

/// Complète une adresse tapée sans `https://`.
pub fn normalize_url(url: &str) -> String {
    let u = url.trim();
    if u.contains("://") || u.starts_with("about:") {
        u.to_owned()
    } else {
        format!("https://{u}")
    }
}

/// Encode une requête pour une adresse.
pub fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.trim().bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn une_question_par_destination() {
        let d = |m, u, c| destination(m, u, c);
        assert_eq!(
            d("POST", "https://a.fr/suggestions?q=1", ""),
            d("POST", "https://a.fr/suggestions?q=2", "")
        );
        assert_ne!(
            d(
                "POST",
                "https://a.fr/graphql",
                r#"{"operationName":"Lire"}"#
            ),
            d(
                "POST",
                "https://a.fr/graphql",
                r#"{"operationName":"Commander"}"#
            )
        );
        let mut e = Envois::default();
        assert!(!e.dus_a_embryon());
        e.dernier_clic = Some(Instant::now());
        assert!(e.dus_a_embryon());
    }

    #[test]
    fn urls() {
        assert_eq!(
            normalize_url("fr.wikipedia.org"),
            "https://fr.wikipedia.org"
        );
        assert_eq!(normalize_url("http://a.fr"), "http://a.fr");
        assert_eq!(url_encode("café crème & co"), "caf%C3%A9+cr%C3%A8me+%26+co");
    }
}
