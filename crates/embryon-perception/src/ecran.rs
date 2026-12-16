//! Capture de l'écran (en mémoire, jamais écrite sur le disque).

use anyhow::Result;

/// Description d'un écran.
#[derive(Debug, Clone, serde::Serialize)]
pub struct InfoEcran {
    /// Nom.
    pub nom: String,
    /// Largeur en pixels.
    pub largeur: u32,
    /// Hauteur.
    pub hauteur: u32,
    /// Écran principal ?
    pub principal: bool,
}

/// Capture l'écran principal (ou l'écran `index`) et renvoie un JPEG réduit.
#[cfg(windows)]
pub fn capturer(index: Option<usize>, max: u32, qualite: u8) -> Result<Vec<u8>> {
    use anyhow::Context;
    let monitors = xcap::Monitor::all().context("liste des écrans")?;
    let monitor = match index {
        Some(i) => monitors
            .into_iter()
            .nth(i)
            .ok_or_else(|| anyhow::anyhow!("écran {i} introuvable"))?,
        None => {
            let mut all = monitors;
            let pos = all
                .iter()
                .position(|m| m.is_primary().unwrap_or(false))
                .unwrap_or(0);
            if all.is_empty() {
                anyhow::bail!("aucun écran trouvé");
            }
            all.swap_remove(pos)
        }
    };
    let rgba = monitor.capture_image().context("capture de l'écran")?;
    let img = image::DynamicImage::ImageRgba8(
        image::RgbaImage::from_raw(rgba.width(), rgba.height(), rgba.into_raw())
            .ok_or_else(|| anyhow::anyhow!("capture d'écran invalide"))?,
    );
    crate::image_util::to_jpeg(img, max, qualite)
}

/// Capture l'écran : disponible sous Windows seulement pour l'instant.
#[cfg(not(windows))]
pub fn capturer(_index: Option<usize>, _max: u32, _qualite: u8) -> Result<Vec<u8>> {
    anyhow::bail!("la capture d'écran n'est disponible que sous Windows")
}

/// Liste des écrans.
#[cfg(windows)]
pub fn lister() -> Vec<InfoEcran> {
    xcap::Monitor::all()
        .unwrap_or_default()
        .into_iter()
        .map(|m| InfoEcran {
            nom: m
                .friendly_name()
                .or_else(|_| m.name())
                .unwrap_or_else(|_| "écran".into()),
            largeur: m.width().unwrap_or(0),
            hauteur: m.height().unwrap_or(0),
            principal: m.is_primary().unwrap_or(false),
        })
        .collect()
}

/// Liste des écrans (Windows seulement pour l'instant).
#[cfg(not(windows))]
pub fn lister() -> Vec<InfoEcran> {
    Vec::new()
}
