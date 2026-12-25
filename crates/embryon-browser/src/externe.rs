//! Lancer un navigateur Chromium à part, pour les essais et la CI (le vrai
//! navigateur d'Embryon est l'onglet WebView2 de la fenêtre), et lire l'adresse
//! DevTools qu'un navigateur Chromium publie dans son dossier de profil.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use serde_json::{json, Value};

/// Lit `DevToolsActivePort` (port + chemin) dans `dir` ou un de ses sous-dossiers
/// directs (WebView2 range son profil dans `EBWebView`).
pub fn devtools_ws(dir: &Path) -> Option<String> {
    let mut candidats = vec![dir.join("DevToolsActivePort")];
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            candidats.push(e.path().join("DevToolsActivePort"));
        }
    }
    for f in candidats {
        if let Ok(text) = std::fs::read_to_string(&f) {
            let mut lines = text.lines();
            if let (Some(port), Some(path)) = (lines.next(), lines.next()) {
                if !port.trim().is_empty() && path.starts_with('/') {
                    return Some(format!("ws://127.0.0.1:{}{}", port.trim(), path.trim()));
                }
            }
        }
    }
    None
}

/// Efface les `DevToolsActivePort` laissés par un lancement précédent.
pub fn clear_devtools_port(dir: &Path) {
    let _ = std::fs::remove_file(dir.join("DevToolsActivePort"));
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let _ = std::fs::remove_file(e.path().join("DevToolsActivePort"));
        }
    }
}

/// Préférences du profil d'Embryon, écrites avant le premier lancement :
/// pas de mots de passe ni de cartes enregistrés, pas d'accès des sites au micro,
/// à la caméra, à la position ni aux notifications (seule la perception
/// d'Embryon, avec ses interrupteurs, s'en sert).
pub fn profile_preferences() -> Value {
    json!({
        "credentials_enable_service": false,
        "credentials_enable_autosignin": false,
        "profile": {
            "password_manager_enabled": false,
            "default_content_setting_values": {
                "media_stream_camera": 2,
                "media_stream_mic": 2,
                "geolocation": 2,
                "notifications": 2
            }
        },
        "autofill": { "profile_enabled": false, "credit_card_enabled": false },
        "payments": { "can_make_payment_enabled": false },
        "browser": { "has_seen_welcome_page": true },
        "download": { "prompt_for_download": false }
    })
}

/// Prépare le profil (dossier + préférences au premier lancement).
pub fn prepare_profile(dir: &Path) -> Result<()> {
    let default = dir.join("Default");
    std::fs::create_dir_all(&default)
        .with_context(|| format!("création du profil {}", default.display()))?;
    let prefs = default.join("Preferences");
    if !prefs.exists() {
        std::fs::write(&prefs, profile_preferences().to_string())
            .with_context(|| format!("écriture de {}", prefs.display()))?;
    }
    Ok(())
}

/// Options de lancement.
#[derive(Debug, Clone)]
pub struct LaunchOptions {
    /// Exécutable.
    pub exe: PathBuf,
    /// Profil.
    pub profile_dir: PathBuf,
    /// Sans fenêtre (tests, CI).
    pub headless: bool,
    /// Fenêtre visible à l'écran (sinon placée hors de l'écran : on la voit dans le panneau).
    pub visible: bool,
    /// Taille de la page (pixels CSS).
    pub width: u32,
    /// Hauteur.
    pub height: u32,
}

/// Arguments de ligne de commande.
pub fn args(o: &LaunchOptions) -> Vec<String> {
    let mut a = vec![
        format!("--user-data-dir={}", o.profile_dir.display()),
        // Port choisi par le système, publié dans <profil>/DevToolsActivePort ;
        // Chromium n'écoute que sur 127.0.0.1.
        "--remote-debugging-port=0".into(),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        // Garder le rendu actif même hors de l'écran (panneau d'Embryon).
        "--disable-backgrounding-occluded-windows".into(),
        "--disable-renderer-backgrounding".into(),
        "--disable-background-timer-throttling".into(),
        format!("--window-size={},{}", o.width, o.height),
    ];
    if o.headless {
        a.push("--headless=new".into());
    } else if !o.visible {
        a.push("--window-position=-32000,-32000".into());
    }
    #[cfg(not(windows))]
    if std::env::var_os("EMBRYON_NAVIGATEUR_NO_SANDBOX").is_some() {
        a.push("--no-sandbox".into());
    }
    a.push("about:blank".into());
    a
}

/// Lance le navigateur et attend son adresse DevTools.
pub fn launch(o: &LaunchOptions) -> Result<(Child, String)> {
    prepare_profile(&o.profile_dir)?;
    clear_devtools_port(&o.profile_dir);
    let mut child = Command::new(&o.exe)
        .args(args(o))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("lancement de {}", o.exe.display()))?;
    let t0 = Instant::now();
    loop {
        if let Some(ws) = devtools_ws(&o.profile_dir) {
            return Ok((child, ws));
        }
        if let Some(status) = child.try_wait()? {
            bail!("le navigateur s'est arrêté au démarrage ({status})");
        }
        if t0.elapsed() > Duration::from_secs(30) {
            let _ = child.kill();
            bail!("le navigateur n'a pas ouvert son port DevTools en 30 s");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn args_hide_window_and_use_profile() {
        let o = LaunchOptions {
            exe: PathBuf::from("brave.exe"),
            profile_dir: PathBuf::from("profil"),
            headless: false,
            visible: false,
            width: 1280,
            height: 900,
        };
        let a = args(&o);
        assert!(a.contains(&format!(
            "--user-data-dir={}",
            Path::new("profil").display()
        )));
        assert!(a.iter().any(|x| x == "--remote-debugging-port=0"));
        assert!(a.iter().any(|x| x.starts_with("--window-position=-32000")));
        assert!(!a.iter().any(|x| x.starts_with("--headless")));
    }

    #[test]
    fn profile_has_no_password_manager() {
        let dir = std::env::temp_dir().join(format!("embryon-profil-{}", std::process::id()));
        prepare_profile(&dir).unwrap();
        let p: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.join("Default/Preferences")).unwrap(),
        )
        .unwrap();
        assert_eq!(p["credentials_enable_service"], json!(false));
        assert_eq!(
            p["profile"]["default_content_setting_values"]["media_stream_mic"],
            json!(2)
        );
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn devtools_port_file() {
        let dir = std::env::temp_dir().join(format!("embryon-port-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("EBWebView")).unwrap();
        assert!(devtools_ws(&dir).is_none());
        std::fs::write(
            dir.join("EBWebView/DevToolsActivePort"),
            "9222\n/devtools/browser/abc\n",
        )
        .unwrap();
        assert_eq!(
            devtools_ws(&dir).as_deref(),
            Some("ws://127.0.0.1:9222/devtools/browser/abc")
        );
        clear_devtools_port(&dir);
        assert!(devtools_ws(&dir).is_none());
        std::fs::remove_dir_all(dir).ok();
    }
}
