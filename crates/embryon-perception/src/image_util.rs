//! Mise à la taille et compression des images envoyées au modèle.

use std::io::Cursor;

use anyhow::{Context, Result};
use image::{DynamicImage, ImageFormat};

/// Réduit l'image (plus grand côté ≤ `max`) et l'encode en JPEG, en mémoire.
pub fn to_jpeg(img: DynamicImage, max: u32, qualite: u8) -> Result<Vec<u8>> {
    let img = if img.width().max(img.height()) > max {
        img.resize(max, max, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let rgb = DynamicImage::ImageRgb8(img.to_rgb8());
    let mut out = Vec::new();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, qualite.clamp(1, 100));
    rgb.write_with_encoder(enc).context("encodage JPEG")?;
    Ok(out)
}

/// Lit une image (PNG/JPEG) depuis des octets.
pub fn decode(bytes: &[u8]) -> Result<DynamicImage> {
    image::load(
        Cursor::new(bytes),
        image::guess_format(bytes).unwrap_or(ImageFormat::Png),
    )
    .context("image illisible")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reduit_et_encode() {
        let img = DynamicImage::new_rgba8(3000, 1000);
        let jpeg = to_jpeg(img, 1280, 80).unwrap();
        let back = decode(&jpeg).unwrap();
        assert_eq!((back.width(), back.height()), (1280, 427));
        let small = to_jpeg(DynamicImage::new_rgb8(100, 50), 1280, 80).unwrap();
        assert_eq!(decode(&small).unwrap().width(), 100);
    }
}
