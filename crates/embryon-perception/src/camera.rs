//! Webcam : une image à la demande (en mémoire, jamais écrite sur le disque).
//! La caméra n'est ouverte que le temps de la prise de vue.

use anyhow::Result;

/// Une caméra disponible.
#[derive(Debug, Clone, serde::Serialize)]
pub struct InfoCamera {
    /// Numéro.
    pub index: u32,
    /// Nom.
    pub nom: String,
}

/// Prend une photo avec la caméra `index` et renvoie un JPEG réduit.
#[cfg(windows)]
pub fn photographier(index: u32, max: u32, qualite: u8) -> Result<Vec<u8>> {
    use anyhow::Context;
    use nokhwa::pixel_format::RgbFormat;
    use nokhwa::utils::{CameraIndex, RequestedFormat, RequestedFormatType};

    let format = RequestedFormat::new::<RgbFormat>(RequestedFormatType::AbsoluteHighestResolution);
    let mut cam = nokhwa::Camera::new(CameraIndex::Index(index), format)
        .map_err(|e| anyhow::anyhow!("ouverture de la caméra {index} : {e}"))?;
    cam.open_stream()
        .map_err(|e| anyhow::anyhow!("démarrage de la caméra : {e}"))?;
    // Les premières images sont souvent sombres (exposition automatique).
    let mut last = None;
    for _ in 0..8 {
        match cam.frame() {
            Ok(f) => last = Some(f),
            Err(e) => tracing::debug!("image de caméra perdue : {e}"),
        }
    }
    let _ = cam.stop_stream();
    let frame = last.context("la caméra n'a renvoyé aucune image")?;
    let img = if frame.source_frame_format() == nokhwa::utils::FrameFormat::MJPEG {
        crate::image_util::decode(frame.buffer())?
    } else {
        let rgb = frame
            .decode_image::<RgbFormat>()
            .map_err(|e| anyhow::anyhow!("image de caméra illisible : {e}"))?;
        image::DynamicImage::ImageRgb8(
            image::RgbImage::from_raw(rgb.width(), rgb.height(), rgb.into_raw())
                .ok_or_else(|| anyhow::anyhow!("image de caméra invalide"))?,
        )
    };
    crate::image_util::to_jpeg(img, max, qualite)
}

/// Prend une photo : disponible sous Windows seulement pour l'instant.
#[cfg(not(windows))]
pub fn photographier(_index: u32, _max: u32, _qualite: u8) -> Result<Vec<u8>> {
    anyhow::bail!("la caméra n'est disponible que sous Windows")
}

/// Caméras branchées.
#[cfg(windows)]
pub fn lister() -> Vec<InfoCamera> {
    nokhwa::query(nokhwa::utils::ApiBackend::MediaFoundation)
        .unwrap_or_default()
        .into_iter()
        .enumerate()
        .map(|(i, c)| InfoCamera {
            index: c.index().as_index().unwrap_or(i as u32),
            nom: c.human_name(),
        })
        .collect()
}

/// Caméras branchées (Windows seulement pour l'instant).
#[cfg(not(windows))]
pub fn lister() -> Vec<InfoCamera> {
    Vec::new()
}
