//! Avatar (phase 6) : la lumière qui flotte sur le bureau.
//!
//! Deux fenêtres transparentes, toujours au premier plan, absentes de la barre des
//! tâches et invisibles dans les captures d'écran :
//! - « avatar » : petite, elle porte la lumière et suit les décisions du cerveau
//!   (`embryon-avatar`). Les clics la traversent, sauf sur la lumière elle-même :
//!   un clic ouvre la fenêtre d'Embryon, un glisser la déplace ;
//! - « scene » : tout l'écran, toujours traversée par les clics, montrée seulement
//!   pour éclairer ce qu'elle montre et afficher ses bulles.
//!
//! Un fil fait tourner le cerveau ~30 fois par seconde. Quand l'interrupteur de
//! l'écran est allumé, elle regarde l'écran **par périodes** (images en mémoire vive,
//! jamais écrites), compare chaque image à la précédente, et seulement quand quelque
//! chose a changé et que son budget de curiosité le permet, demande au modèle un
//! coup d'œil réfléchi (session à part : la conversation n'en garde rien).
//!
//! Elle ne lance rien, ne clique rien, ne tape rien : ce module n'en a pas les moyens.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use embryon_avatar::apprentissage::{parle_de_la_lumiere, Carnet, Essai};
use embryon_avatar::ecrans::{self, Maison, Moniteur};
use embryon_avatar::geste::Repertoire;
use embryon_avatar::hasard::Hasard;
use embryon_avatar::{pointage, regard};
use embryon_avatar::{
    Activite, Cerveau, Cible, Curiosite, CycleEcran, Entrees, Rect, Sortie, Vec2,
};
use embryon_avatar::{Expression, Vignette};
use embryon_core::config::PerceptionConfig;
use embryon_core::AvatarConfig;
use embryon_perception::{Capteur, Capteurs};
use embryon_runtime::agent::{AgentHandle, Event, Request};
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl};

/// Réponse quand la lumière est rangée.
const RANGEE: &str = "mon corps de lumière est rangé en ce moment : \
     dis-le-lui simplement et propose de la réafficher ; s'il est d'accord, réaffiche-la \
     (action afficher) puis fais ce qu'il a demandé";

/// Une remarque de l'avatar reste connue du modèle pendant ce temps.
const REMARQUE_S: f64 = 300.0;
/// Après un message de Jérémie, pas de coup d'œil pendant ce temps.
const CALME_APRES_MESSAGE_S: f64 = 60.0;

struct Etat {
    cerveau: Cerveau,
    cycle: CycleEcran,
    curiosite: Curiosite,
    activite: Activite,
    activite_fin: Option<f64>,
    eveillee: bool,
    /// Décalage curseur → centre pendant que Jérémie la tient.
    saisie: Option<Vec2>,
    visible: bool,
    dernier_message: f64,
    attente_coup: Option<f64>,
    remarque: Option<(String, f64)>,
    /// L'écran où elle est, entier (pixels physiques).
    ecran: Rect,
    /// Tous les écrans, de gauche à droite.
    ecrans: Vec<Moniteur>,
    /// Celui où elle vit.
    maison: Maison,
    /// L'écran du dernier coup d'œil.
    ecran_vu: Rect,
    echelle: f32,
    derniere_sortie: Option<Sortie>,
    /// Repli quand l'inactivité ne peut pas être lue au système.
    dernier_curseur: Option<(Vec2, f64)>,
    /// Ce qu'elle a appris de sa lumière (gardé dans le coffre).
    carnet: Carnet,
    /// Ses gestes gardés (coffre).
    gestes: Repertoire,
    /// Le temps qu'il fait, en clair (contexte de ses réglages).
    meteo: Option<String>,
}

/// Clé du coffre où se garde le carnet de sa lumière (les habitudes s'écrivent seules).
const CLE_CARNET: &str = "habitudes_lumiere";
/// Clé du coffre de ses gestes.
const CLE_GESTES: &str = "habitudes_gestes";
/// Ce que Jérémie écrit dans ce délai après un geste en est la réaction.
const REACTION_GESTE_S: i64 = 120;

/// L'avatar.
pub struct Avatar {
    cfg: AvatarConfig,
    /// Le cœur donne ses cadres x d'abord (Qwen4) plutôt que y (Gemma 4).
    x_d_abord: bool,
    perception: PerceptionConfig,
    app: AppHandle,
    capteurs: Arc<Capteurs>,
    agent: OnceLock<AgentHandle>,
    t0: Instant,
    etat: Mutex<Etat>,
    capture_en_cours: AtomicBool,
}

impl Avatar {
    pub fn new(
        cfg: AvatarConfig,
        coeur: embryon_core::Coeur,
        perception: PerceptionConfig,
        app: AppHandle,
        capteurs: Arc<Capteurs>,
    ) -> Arc<Self> {
        let etat = Etat {
            cerveau: Cerveau::new(&cfg, Hasard::depuis_horloge()),
            cycle: CycleEcran::new(&cfg, Hasard::depuis_horloge()),
            curiosite: Curiosite::new(&cfg),
            activite: Activite::Libre,
            activite_fin: None,
            eveillee: false,
            saisie: None,
            visible: cfg.actif,
            dernier_message: f64::NEG_INFINITY,
            attente_coup: None,
            remarque: None,
            ecran: Rect::new(0.0, 0.0, 1920.0, 1080.0),
            ecrans: Vec::new(),
            maison: Maison::default(),
            ecran_vu: Rect::new(0.0, 0.0, 1920.0, 1080.0),
            echelle: 1.0,
            derniere_sortie: None,
            dernier_curseur: None,
            carnet: Carnet::default(),
            gestes: Repertoire::default(),
            meteo: None,
        };
        Arc::new(Self {
            cfg,
            x_d_abord: coeur == embryon_core::Coeur::Qwen4,
            perception,
            app,
            capteurs,
            agent: OnceLock::new(),
            t0: Instant::now(),
            etat: Mutex::new(etat),
            capture_en_cours: AtomicBool::new(false),
        })
    }

    pub fn set_agent(&self, a: AgentHandle) {
        let _ = self.agent.set(a);
    }

    fn t(&self) -> f64 {
        self.t0.elapsed().as_secs_f64()
    }

    fn journal(&self, detail: String) {
        if let Some(a) = self.agent.get() {
            a.send(Request::Journal {
                genre: "avatar".into(),
                detail,
            });
        }
    }

    /// Crée les deux fenêtres (au démarrage). `webview` : dossier des données WebView2
    /// (le même que la fenêtre principale, dans le dossier d'Embryon).
    pub fn creer_fenetres(&self, webview: std::path::PathBuf) -> tauri::Result<()> {
        let taille = self.cfg.taille.max(80) as f64;
        let avatar = tauri::WebviewWindowBuilder::new(
            &self.app,
            "avatar",
            WebviewUrl::App("avatar/avatar.html".into()),
        )
        .title("Embryon")
        .inner_size(taille, taille)
        .transparent(true)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .shadow(false)
        .resizable(false)
        .focusable(false)
        .focused(false)
        .visible(false)
        .data_directory(webview.clone())
        .build()?;
        let _ = avatar.set_ignore_cursor_events(true);
        exclure_des_captures(&avatar);

        let scene = tauri::WebviewWindowBuilder::new(
            &self.app,
            "scene",
            WebviewUrl::App("avatar/scene.html".into()),
        )
        .title("Embryon — scène")
        .inner_size(800.0, 600.0)
        .transparent(true)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .shadow(false)
        .resizable(false)
        .focusable(false)
        .focused(false)
        .visible(false)
        .data_directory(webview)
        .build()?;
        let _ = scene.set_ignore_cursor_events(true);
        exclure_des_captures(&scene);
        Ok(())
    }

    /// Démarre le fil du cerveau.
    pub fn demarrer(self: &Arc<Self>) {
        let moi = self.clone();
        std::thread::Builder::new()
            .name("embryon-avatar".into())
            .spawn(move || moi.boucle())
            .expect("fil de l'avatar");
    }

    // ------------------------------------------------------------ événements

    /// Événement de l'agent. Renvoie `false` s'il ne doit pas aller à la page.
    pub fn evenement_agent(self: &Arc<Self>, ev: &Event) -> bool {
        let t = self.t();
        let mut e = self.etat.lock().unwrap();
        match ev {
            Event::Ready { .. } => {
                if let Some(a) = self.agent.get() {
                    for key in [CLE_CARNET, CLE_GESTES] {
                        a.send(Request::Meta { key: key.into() });
                    }
                }
            }
            Event::Meta { key, value } if key == CLE_CARNET => {
                e.carnet = Carnet::depuis_json(value.as_deref());
                return false;
            }
            Event::Meta { key, value } if key == CLE_GESTES => {
                e.gestes = Repertoire::depuis_json(value.as_deref());
                return false;
            }
            Event::Humeur { fond } => {
                e.cerveau.humeur_de_repos(*fond);
                return false;
            }
            Event::Unlocked { .. } => e.eveillee = true,
            Event::Closed { .. } => e.eveillee = false,
            Event::Reflexion => {
                e.activite = Activite::Reflechit;
                e.activite_fin = Some(t + 60.0);
            }
            Event::Token { .. } => {
                e.activite = Activite::Parle;
                e.activite_fin = Some(t + 1.5);
            }
            Event::ToolCall { .. } | Event::Progress { .. } => {
                if e.eveillee {
                    e.activite = Activite::Reflechit;
                    e.activite_fin = Some(t + 30.0);
                }
            }
            Event::Answer { text, .. } => {
                e.activite_fin = Some(t + 1.0);
                // Ce qu'elle vient d'écrire colore son humeur.
                let (v, en, confiance) = embryon_avatar::humeur::lire_texte(text);
                if confiance > 0.0 {
                    e.cerveau.ressentir(v, en, 0.5 * confiance);
                }
                // Son corps réagit de lui-même à ce qu'elle vient de dire.
                let h = e.cerveau.humeur().clone();
                e.cerveau.evenement(
                    embryon_avatar::elan::Evenement::ReponseFinie {
                        valence: h.valence,
                        energie: h.energie,
                    },
                    t,
                );
            }
            Event::Echec { .. } => {
                e.activite_fin = Some(t + 1.0);
                e.cerveau.ressentir(-0.4, 0.4, 0.4);
                e.cerveau
                    .evenement(embryon_avatar::elan::Evenement::Echec, t);
            }
            Event::Error { .. } => {
                e.activite_fin = Some(t + 1.0);
            }
            Event::CoupDOeil { reponse } => {
                e.attente_coup = None;
                let reponse = reponse.clone();
                drop(e);
                self.reponse_coup_d_oeil(&reponse);
                return false;
            }
            _ => {}
        }
        true
    }

    /// Événement de la voix (écoute, veille).
    pub fn evenement_voix(&self, genre: &str) {
        let t = self.t();
        let mut e = self.etat.lock().unwrap();
        match genre {
            "eveillee" => {
                e.activite = Activite::Ecoute;
                e.activite_fin = Some(t + 60.0);
                e.cycle.reveiller(t);
            }
            "requete" => {
                e.dernier_message = t;
                e.cerveau
                    .evenement(embryon_avatar::elan::Evenement::Message, t);
                e.activite = Activite::Reflechit;
                e.activite_fin = Some(t + 30.0);
            }
            "en_veille" | "arretee" if e.activite == Activite::Ecoute => {
                e.activite_fin = Some(t);
            }
            _ => {}
        }
    }

    /// Jérémie envoie un message : elle se tourne vers lui. Renvoie la note à joindre
    /// au message si elle vient de lui dire quelque chose d'elle-même.
    /// Elle sait aussi où en est sa lumière (rangée, placée quelque part).
    pub fn message_envoye(&self, texte: &str) -> Option<String> {
        let t = self.t();
        let visible = self.visible();
        let mut e = self.etat.lock().unwrap();
        e.dernier_message = t;
        e.activite = Activite::Reflechit;
        e.activite_fin = Some(t + 30.0);
        e.cycle.reveiller(t);
        e.cerveau
            .evenement(embryon_avatar::elan::Evenement::Message, t);
        // Elle sent son corps : où elle est, son allure, ce qu'elle fait.
        let mut notes = vec![sens_du_corps(&e, visible)];
        // Il parle de sa lumière : c'est peut-être son avis sur son dernier réglage.
        if parle_de_la_lumiere(texte) {
            if e.carnet.avis(texte, chrono::Utc::now().timestamp()) {
                let json = e.carnet.vers_json();
                self.garder_carnet(json);
            }
            let appris = e.carnet.resume(6);
            if !appris.is_empty() {
                notes.push(format!(
                    "(Ce que je sais de mon corps de lumière, mes réglages et ses avis : {appris}. \
                     J'en apprends : je l'ajuste selon ce qu'il aime.)"
                ));
            }
        }
        // Juste après un de ses gestes : c'est sa réaction.
        if e.gestes
            .avis(texte, chrono::Utc::now().timestamp(), REACTION_GESTE_S)
        {
            let json = e.gestes.vers_json();
            self.garder(CLE_GESTES, json);
            notes.push(
                "(Il vient de voir mon dernier geste : ce message en est peut-être sa réaction, \
                 retenue avec ce geste.)"
                    .to_string(),
            );
        }
        if !visible {
            notes.push(
                "(Mon corps est rangé en ce moment : je ne suis pas sur son écran. \
                 Si sa demande me concerne, je propose de réapparaître.)"
                    .to_string(),
            );
        } else if e.cerveau.placement().is_some() {
            notes.push("(Je reste à l'endroit où je me suis placée.)".to_string());
        }
        if let Some(r) = e.remarque.take() {
            if t - r.1 < REMARQUE_S {
                notes.push(format!(
                    "(Il y a peu, en regardant son écran, tu lui as dit de toi-même : « {} »)",
                    r.0
                ));
            }
        }
        (!notes.is_empty()).then(|| notes.join(" "))
    }

    /// Outil « montrer » : éclaire une zone vue dans la dernière capture de l'écran.
    pub fn montrer(
        &self,
        cadre: &[f64],
        libelle: &str,
        ecran: Option<[i32; 4]>,
    ) -> anyhow::Result<()> {
        let t = self.t();
        let mut e = self.etat.lock().unwrap();
        if !e.visible {
            anyhow::bail!(RANGEE);
        }
        let cadre = pointage::cadre_lu(self.x_d_abord, cadre);
        let ecran = ecran.map_or(e.ecran, rect);
        let zone = pointage::depuis_box_2d(&cadre, ecran).ok_or_else(|| {
            anyhow::anyhow!(pointage::consigne_pour(
                self.x_d_abord,
                "cadre invalide : il faut [y1, x1, y2, x2] de 0 à 1000"
            ))
        })?;
        e.cerveau.montrer(
            Cible {
                zone,
                libelle: libelle.to_string(),
            },
            t,
            10.0,
        );
        Ok(())
    }

    /// Outil « changer_apparence » : Embryon règle sa lumière elle-même, dans le cadre.
    pub fn changer_apparence(
        &self,
        args: &serde_json::Map<String, serde_json::Value>,
    ) -> Result<String, String> {
        let t = self.t();
        let retour = args
            .get("automatique")
            .is_some_and(|v| v.as_bool() == Some(true) || v.as_str() == Some("oui"));
        let mut e = self.etat.lock().unwrap();
        if retour {
            e.cerveau.choisir_apparence(Default::default(), t, 0.0);
            drop(e);
            self.journal("apparence : retour à l'automatique".into());
            return Ok("mon corps suit de nouveau mon humeur tout seul".into());
        }
        let (a, duree, notes) = embryon_avatar::apparence::depuis_outil(args)?;
        if a.est_vide() {
            return Err("aucun réglage donné".into());
        }
        e.cerveau.choisir_apparence(a.clone(), t, duree * 60.0);
        // Elle note ce réglage, son contexte et pourquoi : c'est ainsi qu'elle apprend.
        let deja = e.carnet.resume(6);
        let reglage = decrire_reglage(args);
        let contexte = self.contexte(&e);
        let pourquoi = args
            .get("pourquoi")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .chars()
            .take(160)
            .collect();
        e.carnet.noter(Essai {
            quand: chrono::Utc::now().timestamp(),
            reglage: reglage.clone(),
            pourquoi,
            contexte,
            avis: None,
        });
        let json = e.carnet.vers_json();
        drop(e);
        self.garder_carnet(json);
        self.journal(format!("apparence choisie pour {duree:.0} min : {reglage}"));
        let mut r =
            format!("je change d'allure (pendant {duree:.0} min, puis je redeviens moi-même automatiquement)");
        if !notes.is_empty() {
            r.push_str(" ; dans le cadre : ");
            r.push_str(&notes.join(", "));
        }
        if !deja.is_empty() {
            r.push_str(&format!(
                ". Tes réglages précédents et ce que Jérémie en a dit : {deja}. \
                 Sers-t'en (tu peux réajuster tout de suite)"
            ));
        }
        Ok(r)
    }

    /// Contexte d'un réglage : humeur, moment, météo.
    fn contexte(&self, e: &Etat) -> String {
        use chrono::Timelike;
        let h = e.cerveau.humeur();
        let humeur = match (h.valence, h.energie) {
            (v, _) if v > 0.3 => "joyeuse",
            (v, _) if v < -0.3 => "morose",
            (_, en) if en > 0.7 => "vive",
            (_, en) if en < 0.3 => "calme",
            _ => "sereine",
        };
        let heure = chrono::Local::now().hour();
        let moment = match heure {
            5..=10 => "matin",
            11..=13 => "midi",
            14..=17 => "après-midi",
            18..=21 => "soir",
            _ => "nuit",
        };
        let mut c = format!("{humeur}, {moment}");
        if let Some(m) = &e.meteo {
            c.push_str(", ");
            c.push_str(m);
        }
        c
    }

    fn garder_carnet(&self, json: String) {
        self.garder(CLE_CARNET, json);
    }

    fn garder(&self, cle: &str, json: String) {
        if let Some(a) = self.agent.get() {
            a.send(Request::SetMeta {
                key: cle.into(),
                value: json,
            });
        }
    }

    /// Outil « faire_un_geste » : composer un geste (étapes), le garder sous un nom,
    /// ou rejouer un geste gardé. Toujours dans le cadre ; rien n'est lancé.
    pub fn geste(
        &self,
        args: &serde_json::Map<String, serde_json::Value>,
    ) -> Result<String, String> {
        let texte = |k: &str| {
            args.get(k)
                .map(|v| match v {
                    serde_json::Value::String(s) => s.trim().to_string(),
                    autre => autre.to_string(),
                })
                .unwrap_or_default()
        };
        if !self.visible() {
            return Err(RANGEE.into());
        }
        let nom = texte("nom").to_lowercase();
        let etapes = texte("etapes");
        let sens = texte("sens");
        let t = self.t();
        let maintenant = chrono::Utc::now().timestamp();
        let mut e = self.etat.lock().unwrap();
        let (geste, notes) = if !etapes.is_empty() {
            let (g, notes) = embryon_avatar::geste::Geste::lire(&etapes)?;
            if !nom.is_empty() {
                e.gestes.garder(&nom, g.clone(), &sens);
            }
            (g, notes)
        } else if let Some(g) = e.gestes.gestes.get(&nom) {
            (g.geste.clone(), Vec::new())
        } else {
            let connus = e.gestes.resume();
            return Err(if nom.is_empty() {
                format!("donne des étapes (ou le nom d'un geste gardé). Tes gestes : {connus}")
            } else {
                format!("aucun geste « {nom} » gardé. Tes gestes : {connus}")
            });
        };
        let duree = geste.duree();
        e.cerveau.jouer(geste, t);
        e.gestes.fait(
            if nom.is_empty() { "(improvisé)" } else { &nom },
            maintenant,
        );
        let json = e.gestes.vers_json();
        let repertoire = e.gestes.resume();
        drop(e);
        self.garder(CLE_GESTES, json);
        self.journal(format!("geste {nom} ({duree:.1} s)"));
        let mut r = format!("je fais mon geste ({duree:.1} s)");
        if !notes.is_empty() {
            r.push_str(" ; dans le cadre : ");
            r.push_str(&notes.join(", "));
        }
        if !repertoire.is_empty() {
            r.push_str(&format!(
                ". Tes gestes gardés et ce qu'il en a dit : {repertoire}"
            ));
        }
        Ok(r)
    }

    /// Outil « deplacer_avatar » : aller quelque part, y rester, revenir, se cacher,
    /// réapparaître. Toujours dans les limites de l'écran ; rien n'est lancé.
    pub fn deplacer(
        &self,
        args: &serde_json::Map<String, serde_json::Value>,
    ) -> Result<String, String> {
        let texte = |k: &str| {
            args.get(k)
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .trim()
                .to_lowercase()
        };
        let endroit = texte("endroit");
        let ecran = args
            .get("ecran")
            .and_then(|v| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()))
            .map(|n| n as usize);
        let mut action = texte("action");
        if action.is_empty() {
            action = if endroit.is_empty() && ecran.is_none() {
                "revenir".into()
            } else {
                "aller".into()
            };
        }
        let visible = self.visible();
        match action.as_str() {
            "cacher" | "ranger" => {
                self.afficher(false);
                Ok("je me suis rangée : je ne suis plus sur son écran".into())
            }
            "afficher" | "montrer" => {
                self.afficher(true);
                Ok("je suis de nouveau sur son écran".into())
            }
            "revenir" | "liberer" | "libre" => {
                if !visible {
                    return Err(RANGEE.into());
                }
                self.etat.lock().unwrap().cerveau.liberer();
                Ok("je reprends ma place habituelle et mes flâneries".into())
            }
            "aller" => {
                if !visible {
                    return Err(RANGEE.into());
                }
                if let Some(n) = ecran {
                    let mut e = self.etat.lock().unwrap();
                    let centre = n
                        .checked_sub(1)
                        .and_then(|i| e.ecrans.get(i))
                        .map(|m| m.zone.centre())
                        .ok_or_else(|| format!("pas d'écran {n} : il y en a {}", e.ecrans.len()))?;
                    e.maison.emmenager(centre);
                    if endroit.is_empty() {
                        return Ok(format!("je vis maintenant sur l'écran {n}"));
                    }
                }
                let place = embryon_avatar::Place::lire(&endroit).ok_or_else(|| {
                    format!(
                        "endroit « {endroit} » non compris : dis par exemple « en haut à gauche », \
                         « au milieu », « en bas à droite », « près de la souris », ou « x, y » \
                         sur une grille de 0 à 1000"
                    )
                })?;
                let minutes = args
                    .get("rester_min")
                    .and_then(|v| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()))
                    .map(|m| if m <= 0.0 { 480.0 } else { m })
                    .unwrap_or(30.0)
                    .clamp(1.0, 480.0);
                let t = self.t();
                let curseur = self.app.cursor_position().ok();
                let mut e = self.etat.lock().unwrap();
                if let (embryon_avatar::Place::Curseur, Some(c)) = (place, curseur) {
                    e.maison.emmenager(Vec2::new(c.x as f32, c.y as f32));
                }
                e.cerveau.placer(place, t, minutes * 60.0);
                drop(e);
                self.journal(format!("déplacée : {endroit} pour {minutes:.0} min"));
                Ok(format!(
                    "j'y vais et j'y reste {minutes:.0} min (puis je reprends ma place habituelle)"
                ))
            }
            autre => Err(format!(
                "action « {autre} » inconnue : aller, revenir, cacher ou afficher"
            )),
        }
    }

    // ------------------------------------------------------------ gestes

    pub fn saisir(&self) {
        let t = self.t();
        let curseur = self.app.cursor_position().ok();
        let mut e = self.etat.lock().unwrap();
        if let (Some(c), Some(p)) = (curseur, e.cerveau.position()) {
            let c = Vec2::new(c.x as f32, c.y as f32);
            e.saisie = Some(p - c);
            e.cerveau.saisir(true, Some(p), t);
        }
    }

    pub fn lacher(&self) {
        let t = self.t();
        let mut e = self.etat.lock().unwrap();
        e.saisie = None;
        let p = e.cerveau.position();
        e.cerveau.saisir(false, p, t);
    }

    pub fn clic(&self) {
        if let Some(w) = self.app.get_webview_window("main") {
            let _ = w.unminimize();
            let _ = w.show();
            let _ = w.set_focus();
        }
    }

    pub fn afficher(&self, visible: bool) -> bool {
        self.etat.lock().unwrap().visible = visible;
        for l in ["avatar", "scene"] {
            if let Some(w) = self.app.get_webview_window(l) {
                if !visible || l == "avatar" {
                    let _ = if visible { w.show() } else { w.hide() };
                }
            }
        }
        self.journal(format!(
            "avatar {}",
            if visible { "montré" } else { "rangé" }
        ));
        visible
    }

    pub fn visible(&self) -> bool {
        self.etat.lock().unwrap().visible
    }

    // ------------------------------------------------------------ boucle

    fn boucle(self: Arc<Self>) {
        let mut montree = false;
        let mut ignore: Option<bool> = None;
        let mut position: Option<(i32, i32)> = None;
        let mut scene_visible: Option<Rect> = None;
        let mut releve: Option<Instant> = None;
        let rayon_css = self.cfg.taille.max(80) as f32 * 0.2;
        loop {
            let tenue = self.etat.lock().unwrap().saisie.is_some();
            std::thread::sleep(Duration::from_millis(if tenue { 15 } else { 33 }));
            let (Some(w), Some(scene)) = (
                self.app.get_webview_window("avatar"),
                self.app.get_webview_window("scene"),
            ) else {
                continue;
            };
            let visible = self.etat.lock().unwrap().visible;
            if !visible {
                montree = false;
                scene_visible = None;
                std::thread::sleep(Duration::from_millis(300));
                continue;
            }
            // Écrans branchés, relus toutes les 2 s.
            if releve.is_none_or(|r| r.elapsed() > Duration::from_secs(2)) {
                let v = moniteurs(&self.app);
                if !v.is_empty() {
                    self.etat.lock().unwrap().ecrans = v;
                }
                releve = Some(Instant::now());
            }
            let curseur = self
                .app
                .cursor_position()
                .ok()
                .map(|p| Vec2::new(p.x as f32, p.y as f32));
            let moniteur = {
                let mut e = self.etat.lock().unwrap();
                let e = &mut *e;
                let prise = e.saisie.and(curseur);
                let cible = e
                    .derniere_sortie
                    .as_ref()
                    .and_then(|s| s.cible.as_ref())
                    .map(|c| c.zone.centre());
                e.maison.choisir(&e.ecrans, prise, cible)
            };
            let Some(Moniteur {
                zone: ecran,
                travail,
                echelle,
                ..
            }) = moniteur
            else {
                continue;
            };
            let ecran_allume = self.capteurs.est_allume(Capteur::Ecran);
            let t = self.t();
            let heure_locale = {
                use chrono::{Datelike, Timelike};
                let n = chrono::Local::now();
                (n.hour() as f32 + n.minute() as f32 / 60.0, n.month())
            };

            // Décisions, sous le verrou ; les fenêtres sont touchées après.
            let (sortie, demi, rayon, tenue, capturer) = {
                let mut e = self.etat.lock().unwrap();
                e.ecran = ecran;
                e.echelle = echelle;
                if e.activite_fin.is_some_and(|f| t >= f) {
                    e.activite = Activite::Libre;
                    e.activite_fin = None;
                }
                if e.attente_coup.is_some_and(|a| t - a > 180.0) {
                    e.attente_coup = None;
                }
                let inactif = inactivite_s().unwrap_or_else(|| {
                    // Repli : seul le curseur dit s'il est là.
                    match (curseur, e.dernier_curseur) {
                        (Some(c), Some((p, _))) if c.distance(p) > 1.0 => {
                            e.dernier_curseur = Some((c, t));
                            0.0
                        }
                        (Some(c), None) => {
                            e.dernier_curseur = Some((c, t));
                            0.0
                        }
                        (_, Some((_, d))) => (t - d) as f32,
                        _ => 0.0,
                    }
                });
                if let (Some(d), Some(c)) = (e.saisie, curseur) {
                    e.cerveau.suivre(travail.borner(c + d, 0.0));
                }
                let regarde = ecran_allume && e.eveillee && e.cycle.eveillee();
                let entrees = Entrees {
                    t,
                    ecran: travail,
                    echelle,
                    curseur,
                    inactif_s: inactif,
                    activite: e.activite,
                    eveillee: e.eveillee,
                    regarde_ecran: regarde,
                    presence: false,
                    heure: heure_locale.0,
                    mois: heure_locale.1,
                    voix: embryon_voice::audio::niveau_sortie(),
                };
                let sortie = e.cerveau.pas(&entrees);
                let permis = ecran_allume && e.eveillee && sortie.expression != Expression::Dort;
                let capturer = e.cycle.avancer(t, permis);
                if !regarde {
                    e.curiosite.oublier();
                }
                e.derniere_sortie = Some(sortie.clone());
                (
                    sortie,
                    e.cerveau.demi_fenetre(echelle),
                    e.cerveau.rayon(echelle),
                    e.saisie.is_some(),
                    capturer,
                )
            };

            if capturer && !self.capture_en_cours.swap(true, Ordering::SeqCst) {
                let moi = self.clone();
                std::thread::spawn(move || {
                    moi.regarder_l_ecran();
                    moi.capture_en_cours.store(false, Ordering::SeqCst);
                });
            }

            // Fenêtre de l'avatar : position, clics qui traversent, état pour la peau.
            let p = (
                (sortie.centre.x - demi).round() as i32,
                (sortie.centre.y - demi).round() as i32,
            );
            if position != Some(p) {
                let _ = w.set_position(PhysicalPosition::new(p.0, p.1));
                position = Some(p);
            }
            if !montree {
                let _ = w.show();
                montree = true;
            }
            let dedans =
                tenue || curseur.is_some_and(|c| c.distance(sortie.centre) <= rayon * 1.15);
            if ignore != Some(!dedans) {
                let _ = w.set_ignore_cursor_events(!dedans);
                ignore = Some(!dedans);
            }
            let _ = self.app.emit_to(
                "avatar",
                "avatar",
                json!({
                    "peau": self.cfg.peau,
                    "expression": sortie.expression,
                    "regard": sortie.regard,
                    "eclat": sortie.eclat,
                    "echelle": sortie.echelle,
                    "chaleur": sortie.chaleur,
                    "envie": sortie.envie,
                    "rayons": sortie.rayons,
                    "vivacite": sortie.vivacite,
                    "couronne": sortie.couronne,
                    "nombre_rayons": sortie.nombre_rayons,
                    "finesse": sortie.finesse,
                    "etincelles": sortie.etincelles,
                    "pulsation": sortie.pulsation,
                    "voix": sortie.voix,
                    "ondes": sortie.ondes,
                    "libre": sortie.libre,
                    "force": sortie.force,
                    "couleur": sortie.couleur,
                    "vitesse": sortie.vitesse * (1.0 / echelle),
                    "rayon": rayon_css,
                }),
            );

            // Scène : seulement pour montrer ou parler.
            let besoin = sortie.cible.is_some() || sortie.bulle.is_some();
            let voulue = besoin.then_some(ecran);
            if voulue != scene_visible {
                if besoin {
                    let _ =
                        scene.set_position(PhysicalPosition::new(ecran.x as i32, ecran.y as i32));
                    let _ = scene.set_size(PhysicalSize::new(ecran.l as u32, ecran.h as u32));
                    let _ = scene.set_ignore_cursor_events(true);
                    let _ = scene.show();
                } else {
                    let _ = scene.hide();
                }
                scene_visible = voulue;
            }
            if besoin {
                let css = |x: f32, y: f32| json!({"x": (x - ecran.x) / echelle, "y": (y - ecran.y) / echelle});
                let cible = sortie.cible.as_ref().map(|c| {
                    json!({
                        "x": (c.zone.x - ecran.x) / echelle,
                        "y": (c.zone.y - ecran.y) / echelle,
                        "l": c.zone.l / echelle,
                        "h": c.zone.h / echelle,
                        "libelle": c.libelle,
                    })
                });
                let _ = self.app.emit_to(
                    "scene",
                    "scene",
                    json!({
                        "centre": css(sortie.centre.x, sortie.centre.y),
                        "rayon": rayon_css,
                        "cible": cible,
                        "bulle": sortie.bulle,
                    }),
                );
            }
        }
    }

    /// Une image de l'écran : comparée à la précédente, et coup d'œil réfléchi si la
    /// curiosité le justifie. L'image reste en mémoire vive.
    fn regarder_l_ecran(self: &Arc<Self>) {
        if let Some((programme, titre)) = embryon_perception::ecran::fenetre_active() {
            if regard::fenetre_privee(&self.cfg, &programme, &titre) {
                self.etat.lock().unwrap().curiosite.oublier();
                return;
            }
        }
        let vue = {
            use embryon_perception::ecran::{regarder, Choix};
            let _u = self.capteurs.utiliser_ponctuel(Capteur::Ecran);
            let prive = |p: &str, t: &str| regard::fenetre_privee(&self.cfg, p, t);
            match regarder(Choix::Travail, &prive) {
                Ok(v) => v,
                Err(e) => {
                    tracing::debug!("avatar : capture impossible : {e:#}");
                    return;
                }
            }
        };
        let (image, zone_vue) = (vue.image, rect(vue.zone));
        let (l, h) = (128, 72);
        let Some(v) = Vignette::depuis_rgba(l, h, &image.apercu(l as u32, h as u32)) else {
            return;
        };
        let t = self.t();
        let (diff, coup) = {
            let mut e = self.etat.lock().unwrap();
            // Passer d'un écran à l'autre n'est pas un changement à l'écran.
            if e.ecran_vu != zone_vue {
                e.ecran_vu = zone_vue;
                e.curiosite.oublier();
            }
            let disponible = self.agent.get().is_some()
                && e.activite == Activite::Libre
                && e.attente_coup.is_none()
                && t - e.dernier_message > CALME_APRES_MESSAGE_S;
            let (diff, zone, coup) = e.curiosite.observer(t, v, disponible);
            if diff >= self.cfg.seuil_changement * 0.5 {
                e.cerveau.intriguer(diff * 3.0);
                if let Some((zx, zy)) = zone {
                    let p = Vec2::new(zone_vue.x + zx * zone_vue.l, zone_vue.y + zy * zone_vue.h);
                    e.cerveau.regarder_vers(p, t, 2.5);
                }
            }
            if coup {
                e.attente_coup = Some(t);
            }
            (diff, coup)
        };
        if !coup {
            return;
        }
        let jpeg = match image.jpeg(
            self.perception.taille_max_image,
            self.perception.qualite_jpeg,
        ) {
            Ok(j) => j,
            Err(e) => {
                tracing::debug!("avatar : JPEG : {e:#}");
                self.etat.lock().unwrap().attente_coup = None;
                return;
            }
        };
        if let Some(a) = self.agent.get() {
            a.send(Request::CoupDOeil {
                image: jpeg,
                consigne: pointage::consigne_pour(
                    self.x_d_abord,
                    &pointage::consigne_coup_d_oeil(self.cfg.curiosite, ""),
                ),
            });
            self.journal(format!(
                "coup d'œil sur l'écran (changement {:.0} %)",
                diff * 100.0
            ));
        }
    }

    fn reponse_coup_d_oeil(&self, reponse: &str) {
        let Some(i) = pointage::lire_impression(reponse) else {
            return;
        };
        let t = self.t();
        let mut e = self.etat.lock().unwrap();
        e.cerveau.intriguer(i.interet as f32 / 10.0);
        e.cerveau.evenement(
            embryon_avatar::elan::Evenement::Intrigue(i.interet as f32 / 10.0),
            t,
        );
        if let Some(h) = i.humeur {
            e.cerveau.ressentir(h.valence, h.energie, 0.6);
        }
        if !pointage::merite_d_etre_dit(&i, self.cfg.curiosite) {
            return;
        }
        e.cerveau.dire(i.dire.clone(), t);
        e.remarque = Some((i.dire.clone(), t));
        if !i.montrer.is_empty() {
            if let Some(zone) = i.box_2d.as_deref().and_then(|b| {
                pointage::depuis_box_2d(&pointage::cadre_lu(self.x_d_abord, b), e.ecran_vu)
            }) {
                e.cerveau.montrer(
                    Cible {
                        zone,
                        libelle: i.montrer.clone(),
                    },
                    t,
                    8.0,
                );
            }
        }
        drop(e);
        self.journal(format!("remarque (intérêt {}) : {}", i.interet, i.dire));
    }
}

fn rect(z: [i32; 4]) -> Rect {
    Rect::new(z[0] as f32, z[1] as f32, z[2] as f32, z[3] as f32)
}

/// Les écrans branchés, de gauche à droite.
fn moniteurs(app: &AppHandle) -> Vec<Moniteur> {
    let principal = app.primary_monitor().ok().flatten().map(|m| *m.position());
    let mut v: Vec<_> = app
        .available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|m| {
            let (p, t, w) = (m.position(), m.size(), m.work_area());
            Moniteur {
                zone: Rect::new(p.x as f32, p.y as f32, t.width as f32, t.height as f32),
                travail: Rect::new(
                    w.position.x as f32,
                    w.position.y as f32,
                    w.size.width as f32,
                    w.size.height as f32,
                ),
                echelle: m.scale_factor() as f32,
                principal: principal == Some(*p),
            }
        })
        .collect();
    ecrans::ranger(&mut v);
    v
}

/// Secondes depuis la dernière action au clavier ou à la souris (tout le système).
#[cfg(windows)]
fn inactivite_s() -> Option<f32> {
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut info = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY : structure initialisée avec sa taille, comme l'exige l'API.
    let ok = unsafe { GetLastInputInfo(&mut info) }.as_bool();
    if !ok {
        return None;
    }
    // SAFETY : fonction sans argument.
    let maintenant = unsafe { GetTickCount() };
    Some(maintenant.wrapping_sub(info.dwTime) as f32 / 1000.0)
}

#[cfg(not(windows))]
fn inactivite_s() -> Option<f32> {
    None
}

/// Les fenêtres de l'avatar n'apparaissent pas dans les captures d'écran (ni les
/// siennes, ni celles des autres programmes).
#[cfg(windows)]
fn exclure_des_captures(w: &tauri::WebviewWindow) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE,
    };
    if let Ok(h) = w.hwnd() {
        // SAFETY : poignée valide de la fenêtre qui vient d'être créée.
        let _ = unsafe { SetWindowDisplayAffinity(HWND(h.0 as _), WDA_EXCLUDEFROMCAPTURE) };
    }
}

#[cfg(not(windows))]
fn exclure_des_captures(_w: &tauri::WebviewWindow) {}

// ------------------------------------------------------------------ commandes

#[tauri::command]
pub fn avatar_saisir(avatar: tauri::State<'_, Arc<Avatar>>) {
    avatar.saisir();
}

#[tauri::command]
pub fn avatar_lacher(avatar: tauri::State<'_, Arc<Avatar>>) {
    avatar.lacher();
}

#[tauri::command]
pub fn avatar_clic(avatar: tauri::State<'_, Arc<Avatar>>) {
    avatar.clic();
}

#[tauri::command]
pub fn avatar_afficher(avatar: tauri::State<'_, Arc<Avatar>>, visible: bool) -> bool {
    avatar.afficher(visible)
}

#[tauri::command]
pub fn avatar_visible(avatar: tauri::State<'_, Arc<Avatar>>) -> bool {
    avatar.visible()
}

/// Ville dont la météo joue sur son humeur (None : pas de météo, aucune requête).
#[tauri::command]
pub fn avatar_lieu(avatar: tauri::State<'_, Arc<Avatar>>) -> Option<String> {
    let v = avatar.cfg.ville.trim();
    (!v.is_empty()).then(|| v.to_string())
}

/// Le temps qu'il fait, lu par la fenêtre de l'avatar (None : lecture impossible).
#[tauri::command]
pub fn avatar_meteo(
    avatar: tauri::State<'_, Arc<Avatar>>,
    meteo: Option<embryon_avatar::humeur::Meteo>,
) {
    if let Some(m) = &meteo {
        tracing::info!(
            "météo : code {} · {:.0} °C · vent {:.0} km/h",
            m.code,
            m.temperature,
            m.vent
        );
    }
    let mut e = avatar.etat.lock().unwrap();
    e.meteo = meteo.as_ref().map(decrire_meteo);
    e.cerveau.meteo(meteo);
}

/// Le réglage demandé, en clair (sans la durée ni la raison).
fn decrire_reglage(args: &serde_json::Map<String, serde_json::Value>) -> String {
    let mut parts: Vec<String> = args
        .iter()
        .filter(|(k, _)| !matches!(k.as_str(), "pourquoi" | "duree_min" | "automatique"))
        .map(|(k, v)| match v {
            serde_json::Value::String(s) => format!("{k} {s}"),
            autre => format!("{k} {autre}"),
        })
        .collect();
    parts.sort();
    parts.join(", ")
}

/// Le temps qu'il fait, en quelques mots.
fn decrire_meteo(m: &embryon_avatar::humeur::Meteo) -> String {
    let ciel = match m.code {
        0 => "ciel clair",
        1 | 2 => "quelques nuages",
        3 => "couvert",
        45 | 48 => "brouillard",
        51..=57 => "bruine",
        61..=67 | 80..=82 => "pluie",
        71..=77 | 85 | 86 => "neige",
        95..=99 => "orage",
        _ => "temps incertain",
    };
    format!("{ciel}, {:.0} °C", m.temperature)
}

/// Ce qu'elle sent de son corps, à la première personne : où elle est sur l'écran,
/// son allure, ce qu'elle fait.
fn sens_du_corps(e: &Etat, visible: bool) -> String {
    if !visible {
        return "(Mon corps : rangé, je ne suis pas sur son écran en ce moment.)".into();
    }
    let Some(s) = &e.derniere_sortie else {
        return "(Mon corps : la lumière qui flotte sur son écran, c'est moi.)".into();
    };
    let r = e.ecran;
    let fx = ((s.centre.x - r.x) / r.l.max(1.0)).clamp(0.0, 1.0);
    let fy = ((s.centre.y - r.y) / r.h.max(1.0)).clamp(0.0, 1.0);
    let v = if fy < 0.33 {
        "en haut"
    } else if fy > 0.66 {
        "en bas"
    } else {
        "au milieu"
    };
    let h = if fx < 0.33 {
        " à gauche"
    } else if fx > 0.66 {
        " à droite"
    } else {
        ""
    };
    let lieu = if v == "au milieu" && h.is_empty() {
        "au centre".to_string()
    } else {
        format!("{v}{h}")
    };
    let faire = match s.expression {
        Expression::Dort => "je somnole",
        Expression::Repos => "je suis au repos",
        Expression::Curieuse => "je m'approche, curieuse",
        Expression::Regarde => "je regarde son écran",
        Expression::Ecoute => "je l'écoute",
        Expression::Reflechit => "je réfléchis",
        Expression::Parle => "je parle",
        Expression::Montre => "je lui montre quelque chose",
    };
    format!(
        "(Mon corps : je suis {lieu} de son écran, lumière {}, {faire}. Ce corps, c'est moi : \
         j'en parle à la première personne.)",
        nom_de_couleur(s.couleur)
    )
}

/// Nom approximatif d'une couleur claire.
fn nom_de_couleur([r, g, b]: [u8; 3]) -> &'static str {
    let (r, g, b) = (r as f32, g as f32, b as f32);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    if max - min < 25.0 {
        return "blanche";
    }
    let d = max - min;
    let teinte = if max == r {
        60.0 * (((g - b) / d).rem_euclid(6.0))
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    match teinte as u32 {
        0..=15 | 346..=360 => "rouge rosé",
        16..=40 => "orangée",
        41..=65 => "dorée",
        66..=150 => "verte",
        151..=200 => "bleu-vert",
        201..=245 => "bleue",
        246..=290 => "violette",
        _ => "rose",
    }
}
