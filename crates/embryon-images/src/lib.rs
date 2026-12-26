//! Création et retouche d'images et de vidéos :
//! [stable-diffusion.cpp](https://github.com/leejet/stable-diffusion.cpp) (MIT, même
//! famille que llama.cpp, Vulkan), modèles sous licence Apache 2.0 :
//! - images : Z-Image-Turbo ;
//! - retouche de photo : FLUX.2 klein 4B (photo de référence + consigne) ;
//! - vidéo : Wan 2.2 TI2V 5B (depuis un texte ou une image de départ) ;
//! - modification de vidéo : Wan 2.1 VACE 1.3B (la vidéo d'origine guide la nouvelle).
//!
//! `sd-cli` tourne dans **un processus à part** : il embarque sa propre copie de ggml,
//! qui entrerait en conflit avec celle de llama.cpp dans le même exécutable. Il ne va
//! pas sur Internet ; les fichiers de travail sont effacés après coup.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};

/// Invite négative recommandée par Wan (en chinois, comme dans ses exemples officiels).
const NEGATIF_WAN: &str = "色调艳丽，过曝，静态，细节模糊不清，字幕，风格，作品，画作，画面，静止，整体发灰，最差质量，低质量，JPEG压缩残留，丑陋的，残缺的，多余的手指，画得不好的手部，画得不好的脸部，畸形的，毁容的，形态畸形的肢体，手指融合，静止不动的画面，杂乱的背景，三条腿，背景人很多，倒着走";

/// Images par seconde des vidéos produites.
pub const FPS: u32 = 16;

/// Fichiers attendus (installés par scripts/windows/images.ps1).
#[derive(Debug, Clone)]
pub struct Fichiers {
    pub sd_cli: PathBuf,
    // Images (Z-Image-Turbo).
    pub diffusion: PathBuf,
    pub vae: PathBuf,
    pub llm: PathBuf,
    // Retouche (FLUX.2 klein 4B).
    pub retouche: PathBuf,
    pub retouche_vae: PathBuf,
    pub retouche_llm: PathBuf,
    // Vidéo (Wan 2.2 TI2V 5B) et modification de vidéo (Wan 2.1 VACE 1.3B).
    pub video: PathBuf,
    pub video_vae: PathBuf,
    pub video_vace: PathBuf,
    pub video_vace_vae: PathBuf,
    pub t5: PathBuf,
}

impl Fichiers {
    /// Emplacements par défaut sous le dossier d'Embryon.
    pub fn dans(home: &Path) -> Self {
        let outils = home.join("outils").join("stable-diffusion");
        let m = home.join("modeles").join("images");
        let v = home.join("modeles").join("video");
        Self {
            sd_cli: outils.join(if cfg!(windows) {
                "sd-cli.exe"
            } else {
                "sd-cli"
            }),
            diffusion: m.join("z-image-turbo.gguf"),
            vae: m.join("ae.safetensors"),
            llm: m.join("qwen3-4b-instruct.gguf"),
            retouche: m.join("flux2-klein-4b.gguf"),
            retouche_vae: m.join("flux2-vae.safetensors"),
            retouche_llm: m.join("qwen3-4b.gguf"),
            video: v.join("wan2.2-ti2v-5b.gguf"),
            video_vae: v.join("wan2.2-vae.safetensors"),
            video_vace: v.join("wan2.1-vace-1.3b.gguf"),
            video_vace_vae: v.join("wan2.1-vae.safetensors"),
            t5: v.join("umt5-xxl-encoder.gguf"),
        }
    }

    /// Fichiers nécessaires à un travail.
    fn requis(&self, t: &Travail) -> Vec<&Path> {
        let mut r = vec![self.sd_cli.as_path()];
        match t {
            Travail::Image { .. } => {
                r.extend([&self.diffusion, &self.vae, &self.llm].map(|p| p.as_path()))
            }
            Travail::Retouche { .. } => r.extend(
                [&self.retouche, &self.retouche_vae, &self.retouche_llm].map(|p| p.as_path()),
            ),
            Travail::Video { .. } => {
                r.extend([&self.video, &self.video_vae, &self.t5].map(|p| p.as_path()))
            }
            Travail::RetoucheVideo { .. } => {
                r.extend([&self.video_vace, &self.video_vace_vae, &self.t5].map(|p| p.as_path()))
            }
        }
        r
    }
}

/// Ce qu'il faut créer.
#[derive(Debug, Clone)]
pub enum Travail {
    /// Image à partir d'une description.
    Image {
        description: String,
        largeur: u32,
        hauteur: u32,
    },
    /// Photo modifiée selon une consigne (« mets un ciel de coucher de soleil »).
    Retouche { photo: Vec<u8>, consigne: String },
    /// Vidéo à partir d'une description, éventuellement d'une image de départ.
    Video {
        description: String,
        depart: Option<Vec<u8>>,
        secondes: f32,
        paysage: bool,
    },
    /// Vidéo transformée selon une consigne (style, scène), guidée par l'originale.
    RetoucheVideo {
        video: Vec<u8>,
        /// Extension du fichier d'origine (mp4, webm, avi…).
        extension: String,
        consigne: String,
        secondes: f32,
    },
}

/// Résultat : octets et type (image/png ou video/webm).
#[derive(Debug, Clone)]
pub struct Rendu {
    pub octets: Vec<u8>,
    pub mime: &'static str,
}

/// Arrondit une taille au multiple de 64 le plus proche, entre 256 et 1536.
pub fn taille_valide(px: u32) -> u32 {
    (((px.clamp(256, 1536) + 32) / 64) * 64).clamp(256, 1536)
}

/// Nombre d'images pour une durée (Wan veut 4n+1), entre 1 et 5 s.
pub fn images_video(secondes: f32) -> u32 {
    let n = (secondes.clamp(1.0, 5.0) * FPS as f32).round() as u32;
    (n / 4) * 4 + 1
}

fn p(x: &Path) -> String {
    x.display().to_string()
}

/// Arguments de `sd-cli` pour un travail. `entree` : fichier d'entrée déjà écrit.
pub fn arguments(f: &Fichiers, t: &Travail, entree: Option<&Path>, sortie: &Path) -> Vec<String> {
    let mut a: Vec<String> = Vec::new();
    let mut push = |xs: &[&str]| a.extend(xs.iter().map(|s| s.to_string()));
    match t {
        Travail::Image {
            description,
            largeur,
            hauteur,
        } => {
            push(&["--diffusion-model", &p(&f.diffusion), "--vae", &p(&f.vae)]);
            push(&["--llm", &p(&f.llm), "-p", description]);
            push(&["--cfg-scale", "1.0", "--steps", "8"]);
            push(&["-W", &taille_valide(*largeur).to_string()]);
            push(&["-H", &taille_valide(*hauteur).to_string()]);
        }
        Travail::Retouche { consigne, .. } => {
            push(&[
                "--diffusion-model",
                &p(&f.retouche),
                "--vae",
                &p(&f.retouche_vae),
            ]);
            push(&["--llm", &p(&f.retouche_llm), "-p", consigne]);
            push(&["--cfg-scale", "1.0", "--steps", "4"]);
            if let Some(e) = entree {
                push(&["-r", &p(e)]);
            }
        }
        Travail::Video {
            description,
            secondes,
            paysage,
            ..
        } => {
            let (w, h) = if *paysage {
                ("832", "480")
            } else {
                ("480", "832")
            };
            push(&["-M", "vid_gen", "--diffusion-model", &p(&f.video)]);
            push(&["--vae", &p(&f.video_vae), "--t5xxl", &p(&f.t5)]);
            push(&["-p", description, "-n", NEGATIF_WAN]);
            push(&[
                "--cfg-scale",
                "6.0",
                "--sampling-method",
                "euler",
                "--flow-shift",
                "3.0",
            ]);
            push(&["-W", w, "-H", h, "--fps", &FPS.to_string()]);
            push(&["--video-frames", &images_video(*secondes).to_string()]);
            if let Some(e) = entree {
                push(&["-i", &p(e)]);
            }
        }
        Travail::RetoucheVideo {
            consigne, secondes, ..
        } => {
            push(&["-M", "vid_gen", "--diffusion-model", &p(&f.video_vace)]);
            push(&["--vae", &p(&f.video_vace_vae), "--t5xxl", &p(&f.t5)]);
            push(&["-p", consigne, "-n", NEGATIF_WAN]);
            push(&["--cfg-scale", "6.0", "--sampling-method", "euler"]);
            push(&["-W", "832", "-H", "480", "--fps", &FPS.to_string()]);
            push(&["--video-frames", &images_video(*secondes).to_string()]);
            if let Some(e) = entree {
                push(&["--control-video", &p(e)]);
            }
        }
    }
    push(&["-o", &p(sortie), "-s", "-1"]);
    a
}

fn nom_unique(prefixe: &str, ext: &str) -> String {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|t| t.as_nanos())
        .unwrap_or(0);
    format!("{prefixe}-{}-{n}.{ext}", std::process::id())
}

/// Délai maximal d'un travail.
fn delai(t: &Travail) -> Duration {
    match t {
        Travail::Image { .. } | Travail::Retouche { .. } => Duration::from_secs(15 * 60),
        Travail::Video { .. } | Travail::RetoucheVideo { .. } => Duration::from_secs(90 * 60),
    }
}

/// Étapes de calcul d'un travail : `sd-cli` affiche aussi l'avancement du chargement, qu'on
/// reconnaît à son autre total.
fn etapes(t: &Travail) -> u32 {
    match t {
        Travail::Image { .. } => 8,
        Travail::Retouche { .. } => 4,
        Travail::Video { .. } | Travail::RetoucheVideo { .. } => 20,
    }
}

/// Étape en cours, lue dans une ligne d'avancement de `sd-cli` (`|====>  | 3/8 - 1.2s/it`).
fn etape_lue(ligne: &str, total: u32) -> Option<u32> {
    let (_, apres) = ligne.rsplit_once('|')?;
    let (faites, reste) = apres.trim().split_once('/')?;
    let t: String = reste.chars().take_while(char::is_ascii_digit).collect();
    (t.parse() == Ok(total)).then(|| faites.trim().parse().ok())?
}

/// Suivi d'un travail par l'appelant.
pub trait Suivi: Sync {
    /// Faut-il s'arrêter ?
    fn annule(&self) -> bool;
    /// `faites` étapes sur `total`.
    fn avance(&self, faites: u32, total: u32);
}

/// Travail arrêté par [`Suivi::annule`].
#[derive(Debug)]
pub struct Annule;

impl std::fmt::Display for Annule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("création annulée")
    }
}

impl std::error::Error for Annule {}

/// Exécute un travail (bloquant : de quelques secondes à plusieurs minutes).
pub fn executer(f: &Fichiers, t: &Travail, dossier_tmp: &Path, suivi: &dyn Suivi) -> Result<Rendu> {
    if let Some(m) = f.requis(t).into_iter().find(|p| !p.is_file()) {
        bail!(
            "création pas encore installée ({} absent) : relance INSTALLER.cmd",
            m.display()
        );
    }
    std::fs::create_dir_all(dossier_tmp)?;
    let (entree, mime, ext) = match t {
        Travail::Image { description, .. } => {
            if description.trim().is_empty() {
                bail!("description vide");
            }
            (None, "image/png", "png")
        }
        Travail::Retouche { photo, .. } => (Some((photo, "png")), "image/png", "png"),
        Travail::Video { depart, .. } => {
            (depart.as_ref().map(|d| (d, "png")), "video/webm", "webm")
        }
        Travail::RetoucheVideo {
            video, extension, ..
        } => {
            let ext = match extension.to_ascii_lowercase().as_str() {
                e @ ("mp4" | "mov" | "webm" | "avi" | "webp" | "mkv") => e.to_string(),
                _ => "mp4".into(),
            };
            let chemin = dossier_tmp.join(nom_unique("entree", &ext));
            std::fs::write(&chemin, video)?;
            let r = lancer(
                f,
                t,
                Some(&chemin),
                dossier_tmp,
                ("video/webm", "webm"),
                suivi,
            );
            let _ = std::fs::remove_file(&chemin);
            return r;
        }
    };
    let chemin = match entree {
        Some((octets, _)) => {
            // Image d'entrée normalisée en PNG (le format le plus sûr pour sd-cli).
            let c = dossier_tmp.join(nom_unique("entree", "png"));
            std::fs::write(&c, octets)?;
            Some(c)
        }
        None => None,
    };
    let r = lancer(f, t, chemin.as_deref(), dossier_tmp, (mime, ext), suivi);
    if let Some(c) = chemin {
        let _ = std::fs::remove_file(c);
    }
    r
}

/// Lit la sortie au fil de l'eau : l'avancement réécrit sa ligne avec des retours chariot.
fn suivre(mut sortie: impl std::io::Read, total: u32, faites: &AtomicU32) {
    let mut tampon = [0u8; 4096];
    let mut ligne = Vec::new();
    while let Ok(n @ 1..) = sortie.read(&mut tampon) {
        for &o in &tampon[..n] {
            if o != b'\r' && o != b'\n' {
                ligne.push(o);
                continue;
            }
            if let Some(e) = etape_lue(&String::from_utf8_lossy(&ligne), total) {
                faites.store(e, Ordering::Relaxed);
            }
            ligne.clear();
        }
    }
}

fn lancer(
    f: &Fichiers,
    t: &Travail,
    entree: Option<&Path>,
    dossier_tmp: &Path,
    (mime, ext): (&'static str, &str),
    suivi: &dyn Suivi,
) -> Result<Rendu> {
    let sortie = dossier_tmp.join(nom_unique("sortie", ext));
    let mut cmd = Command::new(&f.sd_cli);
    cmd.args(arguments(f, t, entree, &sortie))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(dir) = f.sd_cli.parent() {
        cmd.current_dir(dir);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut enfant = cmd
        .spawn()
        .with_context(|| format!("lancement de {}", f.sd_cli.display()))?;
    let mut err = enfant.stderr.take();
    let lecteur = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(e) = err.as_mut() {
            use std::io::Read;
            let _ = e.read_to_string(&mut s);
        }
        s
    });
    let total = etapes(t);
    let faites = Arc::new(AtomicU32::new(0));
    if let Some(sortie) = enfant.stdout.take() {
        let faites = faites.clone();
        std::thread::spawn(move || suivre(sortie, total, &faites));
    }
    let debut = Instant::now();
    let max = delai(t);
    let mut dites = 0;
    let statut = loop {
        if let Some(s) = enfant.try_wait()? {
            break s;
        }
        let n = faites.load(Ordering::Relaxed);
        if n != dites {
            dites = n;
            suivi.avance(n, total);
        }
        let annule = suivi.annule();
        if annule || debut.elapsed() > max {
            let _ = enfant.kill();
            let _ = enfant.wait();
            let _ = std::fs::remove_file(&sortie);
            if annule {
                return Err(Annule.into());
            }
            bail!("création trop longue (plus de {} min)", max.as_secs() / 60);
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    let journal = lecteur.join().unwrap_or_default();
    let octets = std::fs::read(&sortie);
    let _ = std::fs::remove_file(&sortie);
    if !statut.success() {
        let lignes: Vec<&str> = journal.lines().collect();
        let fin = lignes[lignes.len().saturating_sub(6)..].join("\n");
        bail!("stable-diffusion.cpp a échoué ({statut}) :\n{fin}");
    }
    let octets = octets.context("fichier non produit")?;
    if octets.len() < 64 {
        bail!("fichier produit vide");
    }
    Ok(Rendu { octets, mime })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Non;
    impl Suivi for Non {
        fn annule(&self) -> bool {
            true
        }
        fn avance(&self, _: u32, _: u32) {}
    }

    #[test]
    fn avancement() {
        assert_eq!(etape_lue("  |=====>      | 3/8 - 1.21s/it", 8), Some(3));
        assert_eq!(etape_lue("  |=====| 1131/1131 - 5.2it/s", 8), None);
        assert_eq!(etape_lue("[INFO ] stable-diffusion.cpp:12 - a/b", 8), None);
        let faites = AtomicU32::new(0);
        suivre(
            &b"debut\n\r  |=> | 1/4 - 1s/it\r  |==> | 2/4 - 1s/it\r"[..],
            4,
            &faites,
        );
        assert_eq!(faites.load(Ordering::Relaxed), 2);
    }

    #[cfg(unix)]
    #[test]
    fn annulation_immediate() {
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(nom_unique("annule", "d"));
        let mut f = Fichiers::dans(&d);
        std::fs::create_dir_all(&d).unwrap();
        f.sd_cli = d.join("lent");
        (f.diffusion, f.vae, f.llm) = (f.sd_cli.clone(), f.sd_cli.clone(), f.sd_cli.clone());
        std::fs::write(&f.sd_cli, "#!/bin/sh\nexec sleep 30\n").unwrap();
        std::fs::set_permissions(&f.sd_cli, std::fs::Permissions::from_mode(0o755)).unwrap();
        let t = Travail::Image {
            description: "un chat".into(),
            largeur: 512,
            hauteur: 512,
        };
        let t0 = Instant::now();
        let e = executer(&f, &t, &d, &Non).unwrap_err();
        assert!(e.is::<Annule>(), "{e:#}");
        assert!(t0.elapsed() < Duration::from_secs(10));
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn tailles() {
        assert_eq!(taille_valide(1000), 1024);
        assert_eq!(taille_valide(10), 256);
        assert_eq!(taille_valide(5000), 1536);
        assert_eq!(taille_valide(800), 832);
        assert_eq!(images_video(2.0), 33);
        assert_eq!(images_video(10.0), 81);
        assert_eq!(images_video(0.1) % 4, 1);
    }

    #[test]
    fn args() {
        let f = Fichiers::dans(Path::new("/e"));
        let t = Travail::Image {
            description: "un chat".into(),
            largeur: 1024,
            hauteur: 1024,
        };
        let a = arguments(&f, &t, None, Path::new("/t/o.png"));
        assert!(a.windows(2).any(|w| w[0] == "-p" && w[1] == "un chat"));
        assert!(a.windows(2).any(|w| w[0] == "--steps" && w[1] == "8"));
        let t = Travail::Retouche {
            photo: vec![],
            consigne: "ciel rose".into(),
        };
        let a = arguments(&f, &t, Some(Path::new("/t/in.png")), Path::new("/t/o.png"));
        assert!(a.windows(2).any(|w| w[0] == "-r" && w[1] == "/t/in.png"));
        let t = Travail::Video {
            description: "un phare".into(),
            depart: None,
            secondes: 2.0,
            paysage: true,
        };
        let a = arguments(&f, &t, None, Path::new("/t/o.webm"));
        assert!(a.windows(2).any(|w| w[0] == "-M" && w[1] == "vid_gen"));
        assert!(a
            .windows(2)
            .any(|w| w[0] == "--video-frames" && w[1] == "33"));
    }

    #[test]
    fn absent() {
        let f = Fichiers::dans(Path::new("/nulle-part"));
        let t = Travail::Image {
            description: "x".into(),
            largeur: 512,
            hauteur: 512,
        };
        let e = executer(&f, &t, Path::new("/tmp"), &Non).unwrap_err();
        assert!(e.to_string().contains("INSTALLER"));
    }
}
