//! Embryon — fenêtre de discussion (Tauri).
//!
//! Toute la logique vit dans l'agent (`embryon-runtime`), sur son propre fil.
//! Cette coquille relaie les demandes de la page vers l'agent, et les
//! événements de l'agent vers la page (événement « embryon »).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use embryon_core::Config;
use embryon_runtime::agent::{self, AgentHandle, Event, Request};
use tauri::{Emitter, Manager, WindowEvent};

/// Relaie une demande de la page vers l'agent.
#[tauri::command]
fn agent_send(agent: tauri::State<'_, AgentHandle>, request: Request) {
    agent.send(request);
}

/// Ferme l'application (appelé par la page une fois la conversation relue).
#[tauri::command]
fn quitter(app: tauri::AppHandle) {
    app.exit(0);
}

fn main() {
    let use_reflex = std::env::args().any(|a| a == "--reflex");
    tauri::Builder::default()
        .setup(move |app| {
            let (cfg, _) = Config::load(None).map_err(|e| e.to_string())?;
            let handle = app.handle().clone();
            let agent = agent::spawn(cfg, use_reflex, move |event: Event| {
                let _ = handle.emit("embryon", &event);
            });
            app.manage(agent);
            Ok(())
        })
        .on_window_event(|window, event| {
            // Fermer la fenêtre = laisser Embryon relire la conversation d'abord.
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.emit("embryon-fermeture", ());
                window.state::<AgentHandle>().send(Request::Quit);
            }
        })
        .invoke_handler(tauri::generate_handler![agent_send, quitter])
        .run(tauri::generate_context!())
        .expect("erreur au lancement de la fenêtre Embryon");
}
