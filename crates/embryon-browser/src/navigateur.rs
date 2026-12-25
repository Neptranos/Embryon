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
//! - Les fenêtres surgissantes sont refermées et leur adresse ouverte dans l'onglet.

use std::collections::HashSet;
use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use base64::Engine as _;
use embryon_core::{Approbations, BrowserConfig};
use serde::Serialize;
use serde_json::{json, Value};

use crate::cdp::{Cdp, CdpEvent};
use crate::externe::{self, LaunchOptions};
use crate::extraction::{self, ANNOTATE_JS, HTML_JS};
use crate::garde::{Element, Garde, Verdict};
use crate::shields::{self, Shields};

/// Délai laissé à Jérémie pour valider une action.
pub const DELAI_VALIDATION: Duration = Duration::from_secs(300);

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
    elements: Mutex<Vec<Element>>,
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

        // L'onglet d'Embryon.
        let targets = cdp.call("Target.getTargets", json!({}), None)?;
        let page = targets["targetInfos"]
            .as_array()
            .and_then(|a| {
                a.iter()
                    .find(|t| t["type"] == "page")
                    .and_then(|t| t["targetId"].as_str())
            })
            .map(str::to_owned);
        let target_id = match page {
            Some(t) => t,
            None => cdp.call("Target.createTarget", json!({"url": "about:blank"}), None)?
                ["targetId"]
                .as_str()
                .ok_or_else(|| anyhow!("onglet non créé"))?
                .to_owned(),
        };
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
            garde: Garde::new(&cfg.sites_bloques),
            approbations,
            agent: AtomicBool::new(true),
            envoi_valide_jusqua: Mutex::new(None),
            elements: Mutex::new(Vec::new()),
            popups: Mutex::new(HashSet::new()),
            on_event: Mutex::new(None),
            on_journal: Mutex::new(None),
            shields,
            page_url: Mutex::new(String::new()),
            liaison: nom_aleatoire(),
            entree_agent_jusqua: Mutex::new(Instant::now()),
        });
        shared.call("Page.enable", json!({}))?;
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
        let downloads = cfg.profile_dir.join("telechargements");
        std::fs::create_dir_all(&downloads).ok();
        let _ = shared.cdp.call(
            "Browser.setDownloadBehavior",
            json!({"behavior": "allow", "downloadPath": downloads.to_string_lossy()}),
            None,
        );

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

    /// Adresse actuelle.
    pub fn url(&self) -> Result<String> {
        Ok(self
            .eval("location.href")?
            .as_str()
            .unwrap_or_default()
            .to_owned())
    }

    fn wait_loaded(&self, timeout: Duration) {
        let t0 = Instant::now();
        // Laisser la navigation démarrer.
        std::thread::sleep(Duration::from_millis(150));
        while t0.elapsed() < timeout {
            if let Ok(v) = self.eval("document.readyState") {
                if v == "complete" || v == "interactive" && t0.elapsed() > Duration::from_secs(3) {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        // Les pages modernes finissent leur rendu juste après.
        std::thread::sleep(Duration::from_millis(300));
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

    /// Va à une adresse (ajoute `https://` si besoin).
    pub fn naviguer(&self, url: &str) -> Result<String> {
        self.take_control();
        let url = normalize_url(url);
        self.check(self.shared.garde.url(&url))?;
        let r = self.shared.call("Page.navigate", json!({"url": url}))?;
        if let Some(err) = r.get("errorText").and_then(Value::as_str) {
            bail!("page inaccessible ({err})");
        }
        self.wait_loaded(Duration::from_secs(20));
        self.url()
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

    /// Lit la page : texte nettoyé (morceau `partie`, à partir de 1) et éléments utilisables.
    pub fn lire(&self, partie: usize) -> Result<PageLue> {
        let elements = extraction::parse_elements(self.eval(ANNOTATE_JS)?.as_str().unwrap_or("[]"));
        *self.shared.elements.lock().expect("elements") = elements.clone();
        let html = self.eval(HTML_JS)?.as_str().unwrap_or_default().to_owned();
        let url = self.url()?;
        let (titre, texte) = extraction::clean_text(&html, &url);
        let morceaux = extraction::chunks(&texte, self.cfg.max_caracteres);
        let parties = morceaux.len();
        let partie = partie.clamp(1, parties);
        Ok(PageLue {
            url,
            titre,
            texte: morceaux[partie - 1].clone(),
            partie,
            parties,
            elements,
        })
    }

    fn element(&self, id: u32) -> Result<Element> {
        self.shared
            .elements
            .lock()
            .expect("elements")
            .iter()
            .find(|e| e.id == id)
            .cloned()
            .ok_or_else(|| anyhow!("élément {id} inconnu : relis la page d'abord"))
    }

    fn center(&self, id: u32) -> Result<(f64, f64)> {
        let v = self.eval(&extraction::locate_js(id))?;
        let s = v
            .as_str()
            .ok_or_else(|| anyhow!("élément {id} disparu : relis la page"))?;
        let p: Value = serde_json::from_str(s)?;
        Ok((
            p["x"].as_f64().unwrap_or(0.0),
            p["y"].as_f64().unwrap_or(0.0),
        ))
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
        let e = self.element(id)?;
        self.check(self.shared.garde.clic(&e))?;
        if e.tag == "a" && e.target == "_blank" && e.href.starts_with("http") {
            // Pas de nouvel onglet : on reste dans celui d'Embryon.
            return self.naviguer(&e.href);
        }
        let (x, y) = self.center(id)?;
        self.mouse_click(x, y)?;
        self.wait_loaded(Duration::from_secs(10));
        self.url()
    }

    /// Écrit dans un champ ; `envoyer` = appuie ensuite sur Entrée.
    pub fn ecrire(&self, id: u32, texte: &str, envoyer: bool) -> Result<String> {
        self.take_control();
        let e = self.element(id)?;
        self.check(self.shared.garde.saisie(&e, texte, envoyer))?;
        self.agent_input();
        if self.eval(&extraction::focus_js(id))? != Value::Bool(true) {
            bail!("élément {id} disparu : relis la page");
        }
        self.shared
            .call("Input.insertText", json!({"text": texte}))?;
        if envoyer {
            self.key("Enter", "Enter", Some("\r"))?;
            self.wait_loaded(Duration::from_secs(10));
        }
        self.url()
    }

    fn key(&self, key: &str, code: &str, text: Option<&str>) -> Result<()> {
        self.agent_input();
        let vk = if key == "Enter" { 13 } else { 0 };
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
        "Page.frameNavigated" if ev.session_id.as_deref() == Some(&shared.session) => {
            let frame = &ev.params["frame"];
            if frame.get("parentId").is_none() {
                let url = frame["url"].as_str().unwrap_or_default().to_owned();
                *shared.page_url.lock().expect("page_url") = url.clone();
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

fn handle_resource(shared: &Arc<Shared>, ev: &CdpEvent) {
    let p = &ev.params;
    let id = p["requestId"].as_str().unwrap_or_default();
    let url = p["request"]["url"].as_str().unwrap_or_default();
    let source = shared.page_url.lock().expect("page_url").clone();
    let bloquer = shared
        .shields
        .as_ref()
        .is_some_and(|sh| sh.bloquer(url, &source, p["resourceType"].as_str().unwrap_or("Other")));
    let session = ev.session_id.as_deref();
    if bloquer {
        shared.cdp.send(
            "Fetch.failRequest",
            json!({"requestId": id, "errorReason": "BlockedByClient"}),
            session,
        );
    } else {
        shared
            .cdp
            .send("Fetch.continueRequest", json!({"requestId": id}), session);
    }
}

fn handle_paused(shared: &Arc<Shared>, ev: &CdpEvent) {
    let p = &ev.params;
    let id = p["requestId"].as_str().unwrap_or_default().to_owned();
    let req = &p["request"];
    let method = req["method"].as_str().unwrap_or("GET");
    let url = req["url"].as_str().unwrap_or_default();
    let session = ev.session_id.as_deref();
    let verdict = shared.garde.requete(method, url);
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
    fn urls() {
        assert_eq!(
            normalize_url("fr.wikipedia.org"),
            "https://fr.wikipedia.org"
        );
        assert_eq!(normalize_url("http://a.fr"), "http://a.fr");
        assert_eq!(url_encode("café crème & co"), "caf%C3%A9+cr%C3%A8me+%26+co");
    }
}
