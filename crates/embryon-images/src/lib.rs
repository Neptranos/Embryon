//! Création d'images : [stable-diffusion.cpp](https://github.com/leejet/stable-diffusion.cpp)
//! (MIT, même famille que llama.cpp, Vulkan) avec Z-Image-Turbo (Apache 2.0).
//!
//! `sd-cli` tourne dans **un processus à part** : il embarque sa propre copie de ggml,
//! qui entrerait en conflit avec celle de llama.cpp dans le même exécutable. Il ne va
//! pas sur Internet ; l'image produite est relue puis son fichier effacé.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};

/// Fichiers attendus (installés par scripts/windows/images.ps1).
#[derive(Debug, Clone)]
pub struct Fichiers {
    pub sd_cli: PathBuf,
    pub diffusion: PathBuf,
    pub vae: PathBuf,
    pub llm: PathBuf,
}

impl Fichiers {
    /// Emplacements par défaut sous le dossier d'Embryon.
    pub fn dans(home: &Path) -> Self {
        let outils = home.join("outils").join("stable-diffusion");
        let m = home.join("modeles").join("images");
        Self {
            sd_cli: outils.join(if cfg!(windows) {
                "sd-cli.exe"
            } else {
                "sd-cli"
            }),
            diffusion: m.join("z-image-turbo.gguf"),
            vae: m.join("ae.safetensors"),
            llm: m.join("qwen3-4b-instruct.gguf"),
        }
    }

    /// Fichiers absents.
    pub fn manquants(&self) -> Vec<&Path> {
        [&self.sd_cli, &self.diffusion, &self.vae, &self.llm]
            .into_iter()
            .filter(|p| !p.is_file())
            .map(PathBuf::as_path)
            .collect()
    }
}

/// Réglages d'une image.
#[derive(Debug, Clone)]
pub struct Demande {
    pub description: String,
    pub largeur: u32,
    pub hauteur: u32,
    /// Étapes de diffusion (8 pour Z-Image-Turbo).
    pub etapes: u32,
    pub graine: Option<u64>,
    /// Garder les poids en mémoire vive et ne les monter sur la carte graphique
    /// qu'au besoin (moins de VRAM, un peu plus lent).
    pub economie_vram: bool,
    pub delai_max: Duration,
}

impl Demande {
    pub fn new(description: impl Into<String>) -> Self {
        Self {
            description: description.into(),
            largeur: 1024,
            hauteur: 1024,
            etapes: 8,
            graine: None,
            economie_vram: true,
            delai_max: Duration::from_secs(600),
        }
    }
}

/// Arrondit une taille au multiple de 64 le plus proche, entre 256 et 1536.
pub fn taille_valide(px: u32) -> u32 {
    (((px.clamp(256, 1536) + 32) / 64) * 64).clamp(256, 1536)
}

/// Arguments de `sd-cli` pour une demande.
pub fn arguments(f: &Fichiers, d: &Demande, sortie: &Path) -> Vec<String> {
    let mut a: Vec<String> = vec![
        "--diffusion-model".into(),
        f.diffusion.display().to_string(),
        "--vae".into(),
        f.vae.display().to_string(),
        "--llm".into(),
        f.llm.display().to_string(),
        "-p".into(),
        d.description.clone(),
        "--cfg-scale".into(),
        "1.0".into(),
        "--steps".into(),
        d.etapes.to_string(),
        "-W".into(),
        taille_valide(d.largeur).to_string(),
        "-H".into(),
        taille_valide(d.hauteur).to_string(),
        "-o".into(),
        sortie.display().to_string(),
    ];
    if let Some(s) = d.graine {
        a.push("-s".into());
        a.push(s.to_string());
    } else {
        a.push("-s".into());
        a.push("-1".into());
    }
    if d.economie_vram {
        a.push("--offload-to-cpu".into());
    }
    a
}

/// Crée une image et renvoie le PNG.
pub fn dessiner(f: &Fichiers, d: &Demande, dossier_tmp: &Path) -> Result<Vec<u8>> {
    let manquants = f.manquants();
    if !manquants.is_empty() {
        bail!(
            "création d'images pas encore installée ({} absent) : relance INSTALLER.cmd",
            manquants[0].display()
        );
    }
    if d.description.trim().is_empty() {
        bail!("description vide");
    }
    std::fs::create_dir_all(dossier_tmp)?;
    let sortie = dossier_tmp.join(format!(
        "image-{}-{}.png",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|t| t.as_nanos())
            .unwrap_or(0)
    ));
    let mut cmd = Command::new(&f.sd_cli);
    cmd.args(arguments(f, d, &sortie))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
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
    // Lire stderr à part pour ne pas bloquer le processus.
    let mut err = enfant.stderr.take();
    let lecteur = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(e) = err.as_mut() {
            use std::io::Read;
            let _ = e.read_to_string(&mut s);
        }
        s
    });
    let debut = Instant::now();
    let statut = loop {
        if let Some(s) = enfant.try_wait()? {
            break s;
        }
        if debut.elapsed() > d.delai_max {
            let _ = enfant.kill();
            let _ = enfant.wait();
            let _ = std::fs::remove_file(&sortie);
            bail!(
                "création d'image trop longue (plus de {} s)",
                d.delai_max.as_secs()
            );
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let journal = lecteur.join().unwrap_or_default();
    let png = std::fs::read(&sortie);
    let _ = std::fs::remove_file(&sortie);
    if !statut.success() {
        let fin: String = journal
            .lines()
            .rev()
            .take(6)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n");
        bail!("stable-diffusion.cpp a échoué ({statut}) :\n{fin}");
    }
    let png = png.context("image non produite")?;
    if !png.starts_with(b"\x89PNG") {
        bail!("fichier produit illisible");
    }
    Ok(png)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tailles() {
        assert_eq!(taille_valide(1000), 1024);
        assert_eq!(taille_valide(10), 256);
        assert_eq!(taille_valide(5000), 1536);
        assert_eq!(taille_valide(800), 832);
    }

    #[test]
    fn args() {
        let f = Fichiers::dans(Path::new("/e"));
        let d = Demande::new("un chat");
        let a = arguments(&f, &d, Path::new("/t/o.png"));
        assert!(a.windows(2).any(|w| w[0] == "-p" && w[1] == "un chat"));
        assert!(a.contains(&"--offload-to-cpu".to_string()));
        assert!(a.windows(2).any(|w| w[0] == "--steps" && w[1] == "8"));
    }

    #[test]
    fn absent() {
        let f = Fichiers::dans(Path::new("/nulle-part"));
        let e = dessiner(&f, &Demande::new("x"), Path::new("/tmp")).unwrap_err();
        assert!(e.to_string().contains("INSTALLER"));
    }
}
