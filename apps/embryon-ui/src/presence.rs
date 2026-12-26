//! Présence de la fenêtre dans Windows : icône près de l'horloge, retour au premier
//! plan quand on relance Embryon, clignotement quand elle attend Jérémie.

use std::sync::Arc;

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, UserAttentionType};

use crate::verrou::Verrou;

/// Montre la fenêtre principale et lui donne le clavier.
pub fn montrer(app: &AppHandle) {
    if let Some(w) = app.get_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// Quelque chose attend Jérémie : le bouton de la barre des tâches clignote. Une fenêtre
/// rangée près de l'horloge est d'abord remontrée si `important` (accord à donner).
pub fn attirer(app: &AppHandle, important: bool) {
    let Some(w) = app.get_window("main") else {
        return;
    };
    if w.is_focused().unwrap_or(false) {
        return;
    }
    if important && !w.is_visible().unwrap_or(true) {
        let _ = w.show();
    }
    let _ = w.request_user_attention(Some(UserAttentionType::Informational));
}

/// Icône près de l'horloge : un clic montre la fenêtre, le menu permet de quitter.
pub fn icone(app: &AppHandle) -> tauri::Result<()> {
    let ouvrir = MenuItem::with_id(app, "ouvrir", "Ouvrir Embryon", true, None::<&str>)?;
    let verrouiller = MenuItem::with_id(app, "verrouiller", "Verrouiller", true, None::<&str>)?;
    let quitter = MenuItem::with_id(app, "quitter", "Quitter", true, None::<&str>)?;
    let trait_ = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&ouvrir, &verrouiller, &trait_, &quitter])?;
    let mut t = TrayIconBuilder::with_id("embryon")
        .tooltip("Embryon")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id().as_ref() {
            "ouvrir" => montrer(app),
            "verrouiller" => app.state::<Arc<Verrou>>().fermer(),
            "quitter" => {
                montrer(app);
                crate::fermeture(app);
            }
            _ => {}
        })
        .on_tray_icon_event(|t, e| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = e
            {
                montrer(t.app_handle());
            }
        });
    if let Some(i) = app.default_window_icon() {
        t = t.icon(i.clone());
    }
    t.build(app)?;
    Ok(())
}
