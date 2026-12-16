//! Vidéos et fichiers audio : images clés et piste son, extraites par FFmpeg
//! (LGPL/GPL, installé par `scripts/windows/images.ps1` via winget).
//!
//! Gemma regarde les images clés (réparties sur toute la durée) ; la piste son est
//! rendue en mono 16 kHz pour être transcrite (Parakeet) et ses bruits reconnus (CED).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{anyhow, bail, Context, Result};

/// Durée maximale de son analysée (secondes).
pub const MAX_AUDIO_S: f64 = 20.0 * 60.0;
/// Fréquence de la piste son rendue.
pub const FREQUENCE: u32 = 16_000;

/// Résultat de l'analyse d'une vidéo ou d'un son.
pub struct Analyse {
    /// Durée en secondes (0 si inconnue).
    pub duree: f64,
    /// Instant (s) et image JPEG de chaque image clé.
    pub images: Vec<(f64, Vec<u8>)>,
    /// Piste son mono 16 kHz (vide s'il n'y en a pas).
    pub son: Vec<f32>,
}

/// Programme FFmpeg : `EMBRYON_FFMPEG`, sinon celui du PATH, sinon le lien de winget.
pub fn ffmpeg() -> Result<PathBuf> {
    if let Some(p) = std::env::var_os("EMBRYON_FFMPEG") {
        return Ok(PathBuf::from(p));
    }
    let exe = if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };
    if let Some(chemins) = std::env::var_os("PATH") {
        for d in std::env::split_paths(&chemins) {
            let p = d.join(exe);
            if p.is_file() {
                return Ok(p);
            }
        }
    }
    if let Some(l) = std::env::var_os("LOCALAPPDATA") {
        let p = Path::new(&l).join("Microsoft/WinGet/Links").join(exe);
        if p.is_file() {
            return Ok(p);
        }
    }
    bail!("FFmpeg introuvable : lance INSTALLER.cmd (il l'installe avec les outils d'images)")
}

fn commande(ffmpeg: &Path) -> Command {
    let mut c = Command::new(ffmpeg);
    c.args(["-hide_banner", "-nostdin"]).stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

/// Durée et présence d'une image, lues dans ce que FFmpeg dit du fichier.
fn sonder(ffmpeg: &Path, fichier: &Path) -> Result<(f64, bool)> {
    let o = commande(ffmpeg)
        .arg("-i")
        .arg(fichier)
        .output()
        .context("lancement de FFmpeg")?;
    let info = String::from_utf8_lossy(&o.stderr);
    if info.contains("Invalid data found") {
        bail!("fichier vidéo ou audio illisible");
    }
    let duree = info
        .split("Duration: ")
        .nth(1)
        .and_then(|s| s.split(',').next())
        .and_then(|d| {
            let mut t = 0.0;
            for x in d.trim().split(':') {
                t = t * 60.0 + x.parse::<f64>().ok()?;
            }
            Some(t)
        })
        .unwrap_or(0.0);
    // Une pochette d'album (« attached pic ») n'est pas une vidéo.
    let video = info.lines().any(|l| {
        l.contains("Video:") && !l.contains("attached pic") && !l.contains("(attached pic)")
    });
    Ok((duree, video))
}

/// Une image JPEG à l'instant `t` (au plus `largeur` pixels de large).
fn image_a(ffmpeg: &Path, fichier: &Path, t: f64, largeur: u32) -> Result<Vec<u8>> {
    let o = commande(ffmpeg)
        .args(["-v", "error", "-ss", &format!("{t:.3}")])
        .arg("-i")
        .arg(fichier)
        .args([
            "-frames:v",
            "1",
            "-vf",
            &format!("scale='min({largeur},iw)':-2"),
            "-f",
            "image2pipe",
            "-c:v",
            "mjpeg",
            "-q:v",
            "4",
            "-",
        ])
        .output()?;
    if o.stdout.len() < 100 {
        bail!(
            "image à {t:.1} s illisible : {}",
            String::from_utf8_lossy(&o.stderr).trim()
        );
    }
    Ok(o.stdout)
}

/// Piste son en mono 16 kHz (au plus [`MAX_AUDIO_S`]).
fn son(ffmpeg: &Path, fichier: &Path) -> Result<Vec<f32>> {
    let o = commande(ffmpeg)
        .args(["-v", "error"])
        .arg("-i")
        .arg(fichier)
        .args([
            "-vn",
            "-ac",
            "1",
            "-ar",
            &FREQUENCE.to_string(),
            "-t",
            &MAX_AUDIO_S.to_string(),
            "-f",
            "f32le",
            "-",
        ])
        .output()?;
    Ok(o.stdout
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect())
}

/// Instants des images clés : `n` images réparties au milieu de tranches égales.
pub fn instants(duree: f64, n: usize) -> Vec<f64> {
    if duree <= 0.0 || n == 0 {
        return vec![0.0];
    }
    (0..n)
        .map(|i| duree * (i as f64 + 0.5) / n as f64)
        .collect()
}

/// Analyse une vidéo ou un son donné en octets (`extension` : mp4, webm, mp3…).
pub fn analyser(octets: &[u8], extension: &str, nb_images: usize, largeur: u32) -> Result<Analyse> {
    let ff = ffmpeg()?;
    let ext: String = extension
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(8)
        .collect();
    let dossier =
        std::env::temp_dir().join(format!("embryon-media-{}-{}", std::process::id(), nonce()));
    std::fs::create_dir_all(&dossier)?;
    let fichier = dossier.join(format!(
        "media.{}",
        if ext.is_empty() { "bin" } else { &ext }
    ));
    let r = (|| {
        std::fs::write(&fichier, octets)?;
        let (duree, video) = sonder(&ff, &fichier)?;
        let mut images = Vec::new();
        if video {
            // Durée trop courte ou inconnue : une seule image, au début.
            let n = if duree < 1.0 {
                1
            } else {
                nb_images.clamp(1, 12)
            };
            for t in instants(duree, n) {
                if let Ok(i) = image_a(&ff, &fichier, t, largeur) {
                    images.push((t, i));
                }
            }
            if images.is_empty() {
                images.push((0.0, image_a(&ff, &fichier, 0.0, largeur)?));
            }
        }
        let son = son(&ff, &fichier).unwrap_or_default();
        if images.is_empty() && son.is_empty() {
            return Err(anyhow!("ni image ni son dans ce fichier"));
        }
        Ok(Analyse { duree, images, son })
    })();
    let _ = std::fs::remove_dir_all(&dossier);
    r
}

fn nonce() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

/// Format mm:ss.
pub fn horodatage(t: f64) -> String {
    let s = t.max(0.0).round() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repartition() {
        assert_eq!(instants(60.0, 3), vec![10.0, 30.0, 50.0]);
        assert_eq!(instants(0.0, 4), vec![0.0]);
        assert_eq!(horodatage(125.4), "2:05");
    }

    /// Vidéo de synthèse (mire + bip) faite par FFmpeg, s'il est installé.
    #[test]
    fn video_et_son_de_synthese() {
        let Ok(ff) = ffmpeg() else {
            eprintln!("FFmpeg absent : essai sauté");
            return;
        };
        let d = std::env::temp_dir().join(format!("embryon-media-essai-{}", nonce()));
        std::fs::create_dir_all(&d).unwrap();
        let v = d.join("essai.mp4");
        let ok = commande(&ff)
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc=duration=4:size=320x240:rate=10",
            ])
            .args([
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=4",
                "-shortest",
                "-y",
            ])
            .arg(&v)
            .status()
            .unwrap();
        assert!(ok.success());
        let a = analyser(&std::fs::read(&v).unwrap(), "mp4", 4, 256).unwrap();
        assert!((a.duree - 4.0).abs() < 0.3, "durée {}", a.duree);
        assert_eq!(a.images.len(), 4);
        assert!(
            a.images.iter().all(|(_, j)| j.starts_with(&[0xFF, 0xD8])),
            "JPEG attendus"
        );
        assert!((a.son.len() as f64 / FREQUENCE as f64 - 4.0).abs() < 0.3);

        let s = d.join("essai.mp3");
        commande(&ff)
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=2",
                "-y",
            ])
            .arg(&s)
            .status()
            .unwrap();
        let a = analyser(&std::fs::read(&s).unwrap(), "mp3", 4, 256).unwrap();
        assert!(a.images.is_empty() && a.son.len() > FREQUENCE as usize);
        assert!(analyser(b"pas une video", "mp4", 4, 256).is_err());
        std::fs::remove_dir_all(d).unwrap();
    }
}
