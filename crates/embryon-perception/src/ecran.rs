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

/// Image de l'écran gardée en mémoire vive, le temps de décider quoi en faire.
pub struct ImageEcran(image::DynamicImage);

impl ImageEcran {
    /// Taille en pixels.
    pub fn taille(&self) -> (u32, u32) {
        (self.0.width(), self.0.height())
    }

    /// Aperçu RGBA réduit (`l` × `h`), rapide, pour comparer deux instants.
    pub fn apercu(&self, l: u32, h: u32) -> Vec<u8> {
        self.0
            .resize_exact(l, h, image::imageops::FilterType::Nearest)
            .to_rgba8()
            .into_raw()
    }

    /// JPEG réduit pour le modèle.
    pub fn jpeg(self, max: u32, qualite: u8) -> Result<Vec<u8>> {
        crate::image_util::to_jpeg(self.0, max, qualite)
    }

    /// Pour les essais : une image RGBA quelconque.
    pub fn depuis_rgba(l: u32, h: u32, rgba: Vec<u8>) -> Option<Self> {
        image::RgbaImage::from_raw(l, h, rgba).map(|i| Self(image::DynamicImage::ImageRgba8(i)))
    }
}

/// Capture l'écran principal (ou l'écran `index`) et renvoie un JPEG réduit.
#[cfg(windows)]
pub fn capturer(index: Option<usize>, max: u32, qualite: u8) -> Result<Vec<u8>> {
    capturer_image(index)?.jpeg(max, qualite)
}

/// Capture l'écran principal (ou l'écran `index`), en mémoire.
#[cfg(windows)]
pub fn capturer_image(index: Option<usize>) -> Result<ImageEcran> {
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
    Ok(ImageEcran(img))
}

/// Capture de l'écran : disponible sous Windows seulement pour l'instant.
#[cfg(not(windows))]
pub fn capturer_image(_index: Option<usize>) -> Result<ImageEcran> {
    anyhow::bail!("la capture d'écran n'est disponible que sous Windows")
}

/// Fenêtre au premier plan : (programme, titre). Lecture seule.
#[cfg(windows)]
pub fn fenetre_active() -> Option<(String, String)> {
    xcap::Window::all()
        .ok()?
        .into_iter()
        .find(|w| w.is_focused().unwrap_or(false))
        .map(|w| {
            (
                w.app_name().unwrap_or_default(),
                w.title().unwrap_or_default(),
            )
        })
}

/// Fenêtre au premier plan (Windows seulement pour l'instant).
#[cfg(not(windows))]
pub fn fenetre_active() -> Option<(String, String)> {
    None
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apercu_et_jpeg() {
        let img = ImageEcran::depuis_rgba(320, 180, vec![200; 320 * 180 * 4]).unwrap();
        assert_eq!(img.taille(), (320, 180));
        assert_eq!(img.apercu(64, 36).len(), 64 * 36 * 4);
        assert!(!img.jpeg(128, 70).unwrap().is_empty());
    }
}
