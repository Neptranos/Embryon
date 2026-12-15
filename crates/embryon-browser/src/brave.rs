//! Trouver et lancer le Brave officiel sur le profil d'Embryon.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use serde_json::{json, Value};

/// Variable d'environnement qui impose un exécutable (tests, CI).
pub const ENV_EXE: &str = "EMBRYON_NAVIGATEUR";

/// Emplacements habituels de Brave.
pub fn candidates() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(p) = std::env::var_os(ENV_EXE) {
        v.push(PathBuf::from(p));
    }
    #[cfg(windows)]
    {
        let rel = Path::new("BraveSoftware")
            .join("Brave-Browser")
            .join("Application")
            .join("brave.exe");
        for var in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
            if let Some(base) = std::env::var_os(var) {
                v.push(PathBuf::from(base).join(&rel));
            }
        }
    }
    #[cfg(not(windows))]
    {
        for p in [
            "/usr/bin/brave-browser",
            "/usr/bin/brave",
            "/opt/brave.com/brave/brave",
            "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
        ] {
            v.push(PathBuf::from(p));
        }
    }
    v
}

/// Cherche l'exécutable : celui de la configuration, sinon les emplacements habituels.
pub fn find(configured: Option<&Path>) -> Result<PathBuf> {
    if let Some(p) = configured {
        if p.is_file() {
            return Ok(p.to_path_buf());
        }
        bail!("navigateur introuvable : {}", p.display());
    }
    candidates()
        .into_iter()
        .find(|p| p.is_file())
        .ok_or_else(|| {
            anyhow::anyhow!(
                "Brave n'est pas installé. Lance INSTALLER.cmd (il l'installe avec winget), \
             ou installe-le depuis brave.com."
            )
        })
}

/// `true` si l'exécutable est bien Brave (sinon les Shields manquent).
pub fn is_brave(exe: &Path) -> bool {
    exe.to_string_lossy().to_lowercase().contains("brave")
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
    let port_file = o.profile_dir.join("DevToolsActivePort");
    let _ = std::fs::remove_file(&port_file);
    let mut child = Command::new(&o.exe)
        .args(args(o))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("lancement de {}", o.exe.display()))?;
    let t0 = Instant::now();
    loop {
        if let Ok(text) = std::fs::read_to_string(&port_file) {
            let mut lines = text.lines();
            if let (Some(port), Some(path)) = (lines.next(), lines.next()) {
                if !port.trim().is_empty() && path.starts_with('/') {
                    return Ok((
                        child,
                        format!("ws://127.0.0.1:{}{}", port.trim(), path.trim()),
                    ));
                }
            }
        }
        if let Some(status) = child.try_wait()? {
            bail!(
                "le navigateur s'est arrêté au démarrage ({status}). Si une fenêtre Brave \
                 utilise déjà ce profil, ferme-la."
            );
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
    fn brave_detection() {
        assert!(is_brave(Path::new(
            r"C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe"
        )));
        assert!(!is_brave(Path::new("/usr/bin/chromium")));
    }
}
