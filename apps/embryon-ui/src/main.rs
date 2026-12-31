//! Embryon — fenêtre de discussion (Tauri).
//!
//! Toute la logique vit dans l'agent (`embryon-runtime`), sur son propre fil.
//! Cette coquille relaie les demandes de la page vers l'agent, et les
//! événements de l'agent vers la page (événement « embryon »). Elle possède
//! aussi les capteurs (interrupteurs et voyants), les validations demandées à
//! Jérémie et le navigateur intégré (onglet WebView2 + Shields de Brave),
//! placé dans le panneau à côté du chat.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod affichage;
mod ambiance;
mod appareils;
mod avatar;
mod boite_noire;
mod bureau;
mod creation;
mod ecran_direct;
mod essai_nav;
mod hello;
mod humeur;
mod langage;
mod medias;
mod outils;
mod pannes;
mod presence;
mod sons;
mod verrou;
mod vision;
mod voix;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use embryon_core::{Approbations, Config};
use embryon_perception::{Accessoire, Capteur, Capteurs, EtatCapteur};
use embryon_runtime::agent::{self, AgentHandle, Event, Request};
use hello::Porte;
use outils::{NavHolder, Outils, Place};
use tauri::{Emitter, Listener, Manager, WindowEvent};
use verrou::Verrou;
use vision::VisionDirecte;
use voix::Voix;

/// Fichier où vivent les réglages de Jérémie.
struct FichierReglages(std::path::PathBuf);

#[tauri::command]
fn reglages_lire(
    f: tauri::State<'_, FichierReglages>,
) -> Result<Vec<embryon_core::reglages::Reglage>, String> {
    embryon_core::reglages::lister(&f.0).map_err(err)
}

#[tauri::command]
fn reglages_changer(
    f: tauri::State<'_, FichierReglages>,
    cle: String,
    valeur: serde_json::Value,
) -> Result<(), String> {
    embryon_core::reglages::changer(&f.0, &cle, &valeur).map_err(err)
}

/// Relaie une demande de la page vers l'agent.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
fn agent_send(
    agent: tauri::State<'_, AgentHandle>,
    vision: tauri::State<'_, Arc<VisionDirecte>>,
    pieces: tauri::State<'_, creation::PiecesPartagees>,
    humeur: tauri::State<'_, Arc<humeur::Humeur>>,
    avatar: tauri::State<'_, Arc<avatar::Avatar>>,
    voix: tauri::State<'_, Arc<Voix>>,
    request: Request,
    frappe: Option<humeur::Frappe>,
) {
    let request = match request {
        Request::Send {
            text, image, id, ..
        } => {
            if let Some(i) = &image {
                pieces.lock().unwrap().image = Some(i.clone());
            }
            voix.message_recu(&text);
            let indices = humeur.indices_ecrit(&text, frappe.as_ref());
            let (note_vision, image) = vision.joindre(&text, image);
            let contexte = humeur::reunir([
                avatar.message_envoye(&text),
                note_vision,
                humeur::note(&indices),
                ambiance::note(),
            ]);
            Request::Send {
                text,
                image,
                id,
                contexte,
            }
        }
        r => {
            if matches!(r, Request::Reset) {
                voix.nouvelle_conversation();
            }
            r
        }
    };
    agent.send(request);
}

/// Stop : la réponse en cours s'arrête, écrite comme parlée. Une validation en attente est
/// refusée, pour que l'outil qui l'attend rende la main.
#[tauri::command]
fn agent_stop(
    app: tauri::AppHandle,
    agent: tauri::State<'_, AgentHandle>,
    voix: tauri::State<'_, Arc<Voix>>,
    approbations: tauri::State<'_, Arc<Approbations>>,
) {
    // En premier : elle a peut-être la souris.
    bureau::arreter(&app);
    agent.send(Request::Stop);
    voix.se_taire();
    creation::annuler(None);
    approbations.tout_refuser();
}

/// Où en est la fermeture. Elle se décide ici, sans compter sur la page ni sur le fil de la
/// fenêtre : l'un ou l'autre peut être bloqué.
#[derive(Default)]
struct Fermeture {
    demandee: Mutex<Option<Instant>>,
    agent_fini: AtomicBool,
    en_sortie: AtomicBool,
}

/// Temps laissé à l'agent pour relire la conversation. Au-delà, elle sera relue au prochain
/// lancement : les messages, eux, sont déjà enregistrés.
const RELECTURE_MAX: Duration = Duration::from_secs(120);

/// Commence la fermeture : la page l'annonce, l'agent relit d'abord la conversation.
/// Redemandée pendant la relecture, elle est immédiate.
fn fermeture(app: &tauri::AppHandle) {
    let f = app.state::<Fermeture>();
    // Une même demande peut arriver par plusieurs fenêtres à la fois (celles de l'avatar).
    let depuis = {
        let mut d = f.demandee.lock().unwrap();
        let depuis = d.map(|t| t.elapsed());
        d.get_or_insert_with(Instant::now);
        depuis
    };
    if depuis.is_some_and(|d| d < Duration::from_secs(2)) {
        return;
    }
    // En premier : rien de ce qui suit ne doit pouvoir empêcher l'enregistrement.
    app.state::<AgentHandle>().send(Request::Quit);
    if depuis.is_some() || f.agent_fini.load(Ordering::SeqCst) {
        sortir(app);
        return;
    }
    tracing::info!("fermeture demandée : l'agent relit la conversation");
    let _ = app.emit_to("main", "embryon-fermeture", ());
    let app = app.clone();
    std::thread::spawn(move || {
        let voix = app.state::<Arc<Voix>>().inner().clone();
        std::thread::spawn(move || voix.arreter());
        let t0 = Instant::now();
        while t0.elapsed() < RELECTURE_MAX {
            // Un outil encore en route peut demander un accord que plus personne ne donnera.
            app.state::<Arc<Approbations>>().tout_refuser();
            creation::annuler(None);
            std::thread::sleep(Duration::from_millis(500));
        }
        tracing::warn!("l'agent n'a pas fini de relire : fermeture quand même");
        sortir(&app);
    });
}

/// L'agent s'est arrêté : plus rien à attendre, si la fermeture est demandée.
fn agent_termine(app: &tauri::AppHandle) {
    let f = app.state::<Fermeture>();
    f.agent_fini.store(true, Ordering::SeqCst);
    tracing::info!("l'agent s'est arrêté");
    if f.demandee.lock().unwrap().is_some() {
        sortir(app);
    }
}

/// Quitte pour de bon, même si le micro, le navigateur ou la fenêtre ne répondent plus.
fn sortir(app: &tauri::AppHandle) {
    if app
        .state::<Fermeture>()
        .en_sortie
        .swap(true, Ordering::SeqCst)
    {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let (fini, attente) = std::sync::mpsc::channel();
        let a = app.clone();
        std::thread::spawn(move || {
            a.state::<Arc<Voix>>().arreter();
            a.state::<Arc<NavHolder>>().fermer();
            let _ = fini.send(());
        });
        let _ = attente.recv_timeout(Duration::from_secs(5));
        app.exit(0);
        std::thread::sleep(Duration::from_secs(8));
        tracing::warn!("la fenêtre ne répond pas : arrêt forcé");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let _ = std::process::Command::new("taskkill")
                .args(["/F", "/PID", &std::process::id().to_string()])
                .creation_flags(0x0800_0000) // sans fenêtre de console
                .status();
        }
        std::process::abort();
    });
}

// ------------------------------------------------------------------ capteurs

#[tauri::command]
fn capteurs_etat(capteurs: tauri::State<'_, Arc<Capteurs>>) -> Vec<EtatCapteur> {
    capteurs.etats()
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
fn capteur_basculer(
    capteurs: tauri::State<'_, Arc<Capteurs>>,
    agent: tauri::State<'_, AgentHandle>,
    voix: tauri::State<'_, Arc<Voix>>,
    vision: tauri::State<'_, Arc<VisionDirecte>>,
    ecran: tauri::State<'_, Arc<ecran_direct::EcranDirect>>,
    reglages: tauri::State<'_, FichierReglages>,
    capteur: Capteur,
    allume: bool,
) {
    capteurs.basculer(capteur, allume);
    match capteur {
        Capteur::Micro => {
            voix.actualiser();
            if let Some(a) = ambiance::ecoute() {
                a.suivre_interrupteur();
            }
        }
        Capteur::Camera => vision.suivre_interrupteur(),
        Capteur::Ecran => {
            // L'accord de Jérémie vaut jusqu'à ce qu'il le coupe, redémarrages compris.
            // Seul ce bouton de la fenêtre l'écrit : Embryon n'a aucun outil pour cela.
            if let Err(e) = embryon_core::reglages::changer(
                &reglages.0,
                "avatar.regarder_ecran",
                &serde_json::Value::Bool(allume),
            ) {
                tracing::warn!("écran : accord non enregistré : {e:#}");
            }
            ecran.suivre_interrupteur();
        }
        _ => {}
    }
    agent.send(Request::Journal {
        genre: "capteur".into(),
        detail: format!(
            "{} {}",
            capteur.nom(),
            if allume { "allumé" } else { "coupé" }
        ),
    });
}

/// Vidéo jointe par Jérémie (pour « retoucher_video ») : gardée en mémoire vive.
#[tauri::command]
fn joindre_video(
    pieces: tauri::State<'_, creation::PiecesPartagees>,
    octets: String,
    nom: String,
) -> Result<(), String> {
    use base64::Engine;
    let octets = base64::engine::general_purpose::STANDARD
        .decode(octets)
        .map_err(|e| e.to_string())?;
    let ext = nom.rsplit('.').next().unwrap_or("mp4").to_string();
    pieces.lock().unwrap().video = Some((octets, ext));
    Ok(())
}

/// Vision en direct allumée ou coupée par Jérémie (bouton 👁). Renvoie l'état final.
#[tauri::command]
async fn vision_directe(
    vision: tauri::State<'_, Arc<VisionDirecte>>,
    agent: tauri::State<'_, AgentHandle>,
    actif: bool,
) -> Result<bool, String> {
    let v = vision.inner().clone();
    agent.send(Request::Journal {
        genre: "capteur".into(),
        detail: format!(
            "vision en direct {}",
            if actif { "allumée" } else { "coupée" }
        ),
    });
    tauri::async_runtime::spawn_blocking(move || {
        v.basculer(actif).map_err(err)?;
        if actif {
            // Laisser à la caméra le temps de s'ouvrir pour signaler tout de suite une erreur.
            for _ in 0..30 {
                std::thread::sleep(Duration::from_millis(100));
                if let Some(e) = v.erreur() {
                    return Err(e);
                }
            }
        }
        Ok(v.active())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Capture demandée par Jérémie (bouton) : jointe à son prochain message.
#[tauri::command]
async fn capturer(
    capteurs: tauri::State<'_, Arc<Capteurs>>,
    cfg: tauri::State<'_, Config>,
    capteur: Capteur,
) -> Result<String, String> {
    use base64::Engine;
    let capteurs = capteurs.inner().clone();
    let p = cfg.perception.clone();
    let avatar = cfg.avatar.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _u = capteurs.utiliser_ponctuel(capteur);
        match capteur {
            Capteur::Ecran => {
                use embryon_perception::ecran::{regarder, Choix};
                regarder(Choix::Travail, &|programme, titre| {
                    embryon_avatar::regard::fenetre_privee(&avatar, programme, titre)
                })
                .and_then(|v| v.image.jpeg(p.taille_max_image, p.qualite_jpeg))
            }
            Capteur::Camera => embryon_perception::camera::photographier(
                p.camera,
                p.taille_max_image,
                p.qualite_jpeg,
            ),
            _ => Err(anyhow::anyhow!("ce capteur ne prend pas d'image")),
        }
        .map(|o| base64::engine::general_purpose::STANDARD.encode(o))
        .map_err(|e| format!("{e:#}"))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn accessoires() -> Vec<Accessoire> {
    tauri::async_runtime::spawn_blocking(embryon_perception::lister_accessoires)
        .await
        .unwrap_or_default()
}

// ------------------------------------------------------------------ validations

#[tauri::command]
async fn validation_repondre(
    approbations: tauri::State<'_, Arc<Approbations>>,
    agent: tauri::State<'_, AgentHandle>,
    porte: tauri::State<'_, Arc<Porte>>,
    id: u64,
    ok: bool,
    titre: Option<String>,
) -> Result<bool, String> {
    // Avec un lecteur d'empreinte, accepter se confirme au doigt.
    let ok = if ok && porte.lecteur() {
        let p = porte.inner().clone();
        let t = titre.clone().unwrap_or_default();
        tauri::async_runtime::spawn_blocking(move || {
            p.verifier(&format!("Embryon : valider « {t} »"))
        })
        .await
        .map_err(|e| e.to_string())?
    } else {
        ok
    };
    if approbations.repondre(id, ok) {
        agent.send(Request::Journal {
            genre: "validation".into(),
            detail: format!(
                "{} : {}",
                titre.unwrap_or_else(|| format!("demande {id}")),
                if ok { "acceptée" } else { "refusée" }
            ),
        });
    }
    Ok(ok)
}

// ------------------------------------------------------------------ navigateur

fn err(e: anyhow::Error) -> String {
    format!("{e:#}")
}

#[tauri::command]
async fn navigateur_ouvrir(nav: tauri::State<'_, Arc<NavHolder>>) -> Result<(), String> {
    let nav = nav.inner().clone();
    tauri::async_runtime::spawn_blocking(move || nav.get().map(|_| ()).map_err(err))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn navigateur_aller(
    nav: tauri::State<'_, Arc<NavHolder>>,
    url: String,
) -> Result<(), String> {
    let nav = nav.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        nav.get()
            .and_then(|n| n.naviguer_par_jeremie(&url))
            .map_err(err)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn navigateur_retour(nav: tauri::State<'_, Arc<NavHolder>>) -> Result<(), String> {
    let nav = nav.inner().clone();
    tauri::async_runtime::spawn_blocking(move || match nav.current() {
        Some(n) => n.retour_par_jeremie().map(|_| ()).map_err(err),
        None => Ok(()),
    })
    .await
    .map_err(|e| e.to_string())?
}

/// La page indique où placer l'onglet du navigateur (ou de le cacher).
#[tauri::command]
fn navigateur_placer(nav: tauri::State<'_, Arc<NavHolder>>, place: Place) {
    nav.placer(place);
}

#[tauri::command]
fn navigateur_fermer(nav: tauri::State<'_, Arc<NavHolder>>) {
    nav.fermer();
}

/// Surveille les accessoires branchés quand l'interrupteur est allumé.
fn surveiller_accessoires(app: tauri::AppHandle, capteurs: Arc<Capteurs>) {
    std::thread::Builder::new()
        .name("embryon-accessoires".into())
        .spawn(move || {
            let mut avant: Option<Vec<Accessoire>> = None;
            loop {
                std::thread::sleep(Duration::from_secs(5));
                if !capteurs.est_allume(Capteur::Accessoires) {
                    avant = None;
                    continue;
                }
                let maintenant = embryon_perception::lister_accessoires();
                if let Some(a) = &avant {
                    if let Some(c) = embryon_perception::accessoires::difference(a, &maintenant) {
                        let _ = app.emit("accessoires", &c);
                        let agent = app.state::<AgentHandle>();
                        for x in &c.branches {
                            agent.send(Request::Journal {
                                genre: "accessoire".into(),
                                detail: format!("branché : {} ({})", x.nom, x.famille),
                            });
                        }
                        for x in &c.debranches {
                            agent.send(Request::Journal {
                                genre: "accessoire".into(),
                                detail: format!("débranché : {} ({})", x.nom, x.famille),
                            });
                        }
                    }
                }
                avant = Some(maintenant);
            }
        })
        .expect("fil des accessoires");
}

/// Dossier des données WebView2 des fenêtres d'Embryon (principale, avatar, scène).
fn dossier_webview(cfg: &Config) -> std::path::PathBuf {
    cfg.home.join("fenetre")
}

fn main() {
    embryon_core::preparer_portable();
    std::thread::spawn(|| embryon_core::effacer_restes(&std::env::temp_dir()));
    let use_reflex = std::env::args().any(|a| a == "--reflex");
    let commandes: Box<dyn Fn(tauri::ipc::Invoke) -> bool + Send + Sync> =
        Box::new(tauri::generate_handler![
            agent_send,
            agent_stop,
            creation::creation_annuler,
            reglages_lire,
            reglages_changer,
            capteurs_etat,
            capteur_basculer,
            capturer,
            accessoires,
            validation_repondre,
            vision_directe,
            joindre_video,
            navigateur_ouvrir,
            navigateur_aller,
            navigateur_retour,
            navigateur_placer,
            navigateur_fermer,
            avatar::avatar_saisir,
            avatar::avatar_lacher,
            avatar::avatar_clic,
            avatar::avatar_lieu,
            avatar::avatar_meteo,
            avatar::avatar_afficher,
            avatar::avatar_visible,
            affichage::element_ouvrir,
            affichage::element_relire,
            affichage::element_pdf,
            affichage::element_essayer,
            voix::voix_reveiller,
            voix::voix_empreinte,
            verrou::verrou_activite,
            verrou::verrou_fermer,
            verrou::verrou_etat,
            verrou::verrou_ouvrir,
        ]);
    tauri::Builder::default()
        // À garder en premier : une seconde Embryon s'arrête avant de toucher au coffre.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            presence::montrer(app)
        }))
        .register_uri_scheme_protocol(affichage::PROTOCOLE, |ctx, requete| {
            match ctx.app_handle().try_state::<Config>() {
                Some(c) => affichage::servir(&c.home, requete.uri()),
                None => tauri::http::Response::new(Vec::new()),
            }
        })
        .setup(move |app| {
            let (cfg, chemin_cfg) = Config::load(None).map_err(|e| e.to_string())?;
            pannes::demarrer(&cfg.home);
            boite_noire::demarrer(&cfg.home);
            let cfg_voix = embryon_voice::VoiceConfig::from_file(chemin_cfg.as_deref())
                .map_err(|e| e.to_string())?;
            let handle = app.handle().clone();

            // ----------------------------------------------------------------
            //  Fenêtre principale : créée ici (et non par tauri.conf.json) pour
            //  ranger les données WebView2 dans le dossier d'Embryon
            //  (EMBRYON_HOME), pas dans %LOCALAPPDATA%\fr.embryon.app.
            // ----------------------------------------------------------------
            if let Some(conf) = app.config().app.windows.iter().find(|w| w.label == "main") {
                tauri::WebviewWindowBuilder::from_config(&handle, conf)?
                    .data_directory(dossier_webview(&cfg))
                    .build()?;
            }

            let capteurs = Capteurs::new();
            {
                let h = handle.clone();
                capteurs.set_notifier(move |etats| {
                    let _ = h.emit("capteurs", etats);
                });
            }
            // Avatar : la lumière flottante (phase 6).
            let avatar = avatar::Avatar::new(
                cfg.avatar.clone(),
                cfg.coeur,
                cfg.perception.clone(),
                handle.clone(),
                capteurs.clone(),
            );
            if cfg.avatar.regarder_ecran {
                capteurs.basculer(Capteur::Ecran, true);
            }
            if let Err(e) = avatar.creer_fenetres(dossier_webview(&cfg)) {
                tracing::warn!("avatar : fenêtres impossibles : {e:#}");
            }
            {
                let a = avatar.clone();
                app.listen("voix", move |ev| {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(ev.payload()) {
                        if let Some(genre) = v.get("type").and_then(|t| t.as_str()) {
                            a.evenement_voix(genre);
                        }
                    }
                });
            }
            let approbations = Approbations::new();
            {
                let h = handle.clone();
                approbations.set_notifier(move |d| {
                    let _ = h.emit("validation", d);
                    presence::attirer(&h, true);
                });
                let h = handle.clone();
                approbations.set_on_close(move |d| {
                    let _ = h.emit("validation_close", d);
                });
            }
            let pieces: creation::PiecesPartagees = Default::default();
            let nav = NavHolder::new(cfg.navigateur.clone(), approbations.clone(), handle.clone());
            if essai_nav::demande() {
                essai_nav::lancer(nav.clone(), handle.clone(), cfg.home.clone());
            }
            let main = bureau::Main::default();
            app.manage(main.arret());
            let tools = Outils {
                main,
                capteurs: capteurs.clone(),
                approbations: approbations.clone(),
                nav: nav.clone(),
                perception: cfg.perception.clone(),
                home: cfg.home.clone(),
                config: cfg.clone(),
                python: None,
                app: handle.clone(),
                pieces: pieces.clone(),
                travaux: Vec::new(),
                affichage: Default::default(),
                vue: None,
                vue_zone: None,
                voix_cfg: cfg_voix.clone(),
                provenance: Default::default(),
            };

            let vision = VisionDirecte::new(cfg.perception.clone(), capteurs.clone());
            let ecran = ecran_direct::EcranDirect::new(capteurs.clone(), cfg.avatar.clone());
            vision.brancher_ecran(ecran.clone());
            ecran.suivre_interrupteur();
            app.manage(ecran);
            let humeur = Arc::new(humeur::Humeur::new());
            let mut cfg_voix = cfg_voix;
            cfg_voix.en_cours = cfg.fenetre.interventions;
            let ecoute = ambiance::Ambiance::new(
                cfg.home.clone(),
                cfg_voix.clone(),
                capteurs.clone(),
                handle.clone(),
            );
            let voix = Voix::new(
                cfg_voix,
                handle.clone(),
                capteurs.clone(),
                vision.clone(),
                humeur.clone(),
            );
            let porte = Porte::new();
            #[cfg(windows)]
            if let Some(w) = app.get_webview_window("main") {
                if let Ok(h) = w.hwnd() {
                    porte.set_hwnd(h.0 as isize);
                }
            }
            let verrou = Verrou::new(cfg.vault_dir(), cfg.fenetre.verrou_min, handle.clone());
            app.manage(verrou.clone());
            let emit_handle = handle.clone();
            let voix_agent = voix.clone();
            let humeur_agent = humeur.clone();
            let avatar_agent = avatar.clone();
            let ecoute_agent = ecoute.clone();
            let livrer: hello::Livrer = Arc::new(move |event: Event| {
                match &event {
                    Event::Ready { .. } => verrou.coffre_ouvert(),
                    Event::Answer { .. } => presence::attirer(&emit_handle, false),
                    _ => {}
                }
                if avatar_agent.evenement_agent(&event)
                    && ecoute_agent.evenement_agent(&event)
                    && humeur_agent.evenement_agent(&event)
                    && voix_agent.evenement_agent(&event)
                {
                    let _ = emit_handle.emit("embryon", &event);
                }
            });
            let h_refus = handle.clone();
            let refus: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
                let _ = h_refus.emit("empreinte_refusee", ());
                let h = h_refus.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(4));
                    h.exit(1);
                });
            });
            let porte_agent = porte.clone();
            let fin = handle.clone();
            app.manage(Fermeture::default());
            let agent = agent::spawn_with_tools(
                cfg.clone(),
                use_reflex,
                Some(Box::new(tools)),
                move |event: Event| {
                    boite_noire::evenement(&event);
                    // Sans passer par la porte : elle peut être fermée ou attendre un doigt.
                    if matches!(event, Event::Closed { .. }) {
                        agent_termine(&fin);
                    }
                    porte_agent.passer(event, &livrer, refus.clone());
                },
            );
            nav.set_agent(agent.clone());
            voix.set_agent(agent.clone());
            humeur.set_agent(agent.clone());
            avatar.set_agent(agent.clone());
            ecoute.set_agent(agent.clone());
            ecoute.suivre_interrupteur();
            avatar.demarrer();
            app.manage(avatar);
            app.manage(humeur);
            app.manage(voix);
            app.manage(vision);
            app.manage(porte);
            app.manage(pieces);
            app.manage(agent);
            app.manage(capteurs.clone());
            app.manage(approbations);
            app.manage(nav);
            app.manage(FichierReglages(embryon_core::reglages::fichier(
                chemin_cfg.as_deref(),
                &cfg,
            )));
            app.manage(cfg);
            if let Err(e) = presence::icone(&handle) {
                tracing::warn!("icône près de l'horloge impossible : {e}");
            }
            surveiller_accessoires(handle, capteurs);
            Ok(())
        })
        .on_window_event(|window, event| {
            // Fermer la fenêtre = laisser Embryon relire la conversation d'abord.
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                // Les fenêtres de l'avatar n'ont ni croix ni clavier : une demande de fermeture
                // qui leur arrive vient d'un autre programme et vise Embryon entière.
                let app = window.app_handle();
                if window.label() == "main"
                    && app.state::<Config>().fenetre.rester_active
                    && app.tray_by_id("embryon").is_some()
                {
                    let _ = window.hide();
                    return;
                }
                fermeture(app);
            }
        })
        .invoke_handler(move |invoke| {
            let message = &invoke.message;
            let commande = message.command().to_owned();
            let permis = message
                .webview()
                .try_state::<Arc<Verrou>>()
                .is_none_or(|v| v.permet(&commande));
            if permis {
                commandes(invoke)
            } else {
                invoke.resolver.reject("Embryon est verrouillée");
                true
            }
        })
        .run(tauri::generate_context!())
        .expect("erreur au lancement de la fenêtre Embryon");
}
