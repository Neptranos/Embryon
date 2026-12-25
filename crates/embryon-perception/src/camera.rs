//! Webcam : une image à la demande (en mémoire, jamais écrite sur le disque).
//! La caméra n'est ouverte que le temps de la prise de vue, sauf en vision en direct.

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

/// Vision en direct : la caméra reste ouverte et la dernière image (JPEG réduit)
/// est gardée en mémoire vive, rafraîchie toutes les `periode`. S'arrête à sa destruction.
pub struct FluxCamera {
    derniere: std::sync::Arc<std::sync::Mutex<Option<Vec<u8>>>>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    erreur: std::sync::Arc<std::sync::Mutex<Option<String>>>,
}

impl FluxCamera {
    /// Ouvre la caméra `index` dans un fil à part.
    pub fn demarrer(index: u32, max: u32, qualite: u8, periode: std::time::Duration) -> Self {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{Arc, Mutex};
        let derniere = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let erreur = Arc::new(Mutex::new(None));
        let (d, s, e) = (derniere.clone(), stop.clone(), erreur.clone());
        let lancement = std::thread::Builder::new()
            .name("embryon-vision-directe".into())
            .spawn(move || {
                if let Err(err) = boucle_flux(index, max, qualite, periode, &d, &s) {
                    *e.lock().unwrap() = Some(format!("{err:#}"));
                }
                s.store(true, Ordering::SeqCst);
            });
        if let Err(err) = lancement {
            *erreur.lock().unwrap() = Some(err.to_string());
            stop.store(true, Ordering::SeqCst);
        }
        Self {
            derniere,
            stop,
            erreur,
        }
    }

    /// Dernière image vue (None si la caméra n'a encore rien donné).
    pub fn derniere(&self) -> Option<Vec<u8>> {
        self.derniere.lock().unwrap().clone()
    }

    /// Erreur de la caméra, si le flux s'est arrêté.
    pub fn erreur(&self) -> Option<String> {
        self.erreur.lock().unwrap().clone()
    }
}

impl Drop for FluxCamera {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

#[cfg(windows)]
fn boucle_flux(
    index: u32,
    max: u32,
    qualite: u8,
    periode: std::time::Duration,
    derniere: &std::sync::Mutex<Option<Vec<u8>>>,
    stop: &std::sync::atomic::AtomicBool,
) -> Result<()> {
    use nokhwa::pixel_format::RgbFormat;
    use nokhwa::utils::{CameraIndex, RequestedFormat, RequestedFormatType};
    use std::sync::atomic::Ordering;

    let format = RequestedFormat::new::<RgbFormat>(RequestedFormatType::AbsoluteHighestResolution);
    let mut cam = nokhwa::Camera::new(CameraIndex::Index(index), format)
        .map_err(|e| anyhow::anyhow!("ouverture de la caméra {index} : {e}"))?;
    cam.open_stream()
        .map_err(|e| anyhow::anyhow!("démarrage de la caméra : {e}"))?;
    let mut prochaine = std::time::Instant::now();
    while !stop.load(Ordering::SeqCst) {
        // Lire en continu vide le tampon du pilote : l'image gardée est la plus récente.
        let frame = match cam.frame() {
            Ok(f) => f,
            Err(e) => {
                tracing::debug!("image de caméra perdue : {e}");
                std::thread::sleep(std::time::Duration::from_millis(50));
                continue;
            }
        };
        if std::time::Instant::now() < prochaine {
            continue;
        }
        prochaine = std::time::Instant::now() + periode;
        let img = if frame.source_frame_format() == nokhwa::utils::FrameFormat::MJPEG {
            crate::image_util::decode(frame.buffer())
        } else {
            frame
                .decode_image::<RgbFormat>()
                .map_err(|e| anyhow::anyhow!("image de caméra illisible : {e}"))
                .and_then(|rgb| {
                    image::RgbImage::from_raw(rgb.width(), rgb.height(), rgb.into_raw())
                        .map(image::DynamicImage::ImageRgb8)
                        .ok_or_else(|| anyhow::anyhow!("image de caméra invalide"))
                })
        };
        match img.and_then(|i| crate::image_util::to_jpeg(i, max, qualite)) {
            Ok(j) => *derniere.lock().unwrap() = Some(j),
            Err(e) => tracing::debug!("{e:#}"),
        }
    }
    let _ = cam.stop_stream();
    Ok(())
}

#[cfg(not(windows))]
fn boucle_flux(
    _index: u32,
    _max: u32,
    _qualite: u8,
    _periode: std::time::Duration,
    _derniere: &std::sync::Mutex<Option<Vec<u8>>>,
    _stop: &std::sync::atomic::AtomicBool,
) -> Result<()> {
    anyhow::bail!("la caméra n'est disponible que sous Windows")
}
