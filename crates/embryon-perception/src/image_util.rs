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

/// Même image, plus petite.
pub fn reduire(octets: &[u8], max: u32, qualite: u8) -> Result<Vec<u8>> {
    to_jpeg(
        image::load_from_memory(octets).context("image illisible")?,
        max,
        qualite,
    )
}

/// Une partie d'une image, à sa pleine finesse : `cadre` = [y1, x1, y2, x2] sur une grille de
/// 0 à 1000, élargi un peu car le modèle vise à peu près. Une petite partie est agrandie,
/// pour que le modèle la voie avec autant de détail que possible.
pub fn detailler(octets: &[u8], cadre: [f64; 4], max: u32, qualite: u8) -> Result<Vec<u8>> {
    let img = image::load_from_memory(octets).context("image illisible")?;
    let (l, h) = (f64::from(img.width()), f64::from(img.height()));
    let [y1, x1, y2, x2] = cadre.map(|v| v.clamp(0.0, 1000.0) / 1000.0);
    if x2 - x1 < 0.005 || y2 - y1 < 0.005 {
        anyhow::bail!("cadre vide : donne y1, x1, y2, x2 entre 0 et 1000, y2 > y1 et x2 > x1");
    }
    let (mx, my) = ((x2 - x1) * 0.05, (y2 - y1) * 0.05);
    let x = ((x1 - mx).max(0.0) * l) as u32;
    let y = ((y1 - my).max(0.0) * h) as u32;
    let large = (((x2 + mx).min(1.0) * l) as u32).saturating_sub(x).max(1);
    let haut = (((y2 + my).min(1.0) * h) as u32).saturating_sub(y).max(1);
    let partie = img.crop_imm(x, y, large, haut);
    let grand = large.max(haut);
    let partie = if grand < max {
        // Au plus quatre fois : au-delà, on n'agrandit que du flou.
        let f = (f64::from(max) / f64::from(grand)).min(4.0);
        partie.resize(
            (f64::from(large) * f) as u32,
            (f64::from(haut) * f) as u32,
            image::imageops::FilterType::Lanczos3,
        )
    } else {
        partie
    };
    to_jpeg(partie, max, qualite)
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

    #[test]
    fn detail_d_une_partie() {
        // Rouge à gauche, bleu à droite.
        let img = image::RgbImage::from_fn(400, 200, |x, _| {
            image::Rgb(if x < 200 { [255, 0, 0] } else { [0, 0, 255] })
        });
        let j = to_jpeg(DynamicImage::ImageRgb8(img), 400, 95).unwrap();
        let d = detailler(&j, [0.0, 600.0, 500.0, 900.0], 800, 95).unwrap();
        let d = image::load_from_memory(&d).unwrap().to_rgb8();
        assert!(d.width() > 400, "la partie est agrandie : {}", d.width());
        assert!(d.pixels().all(|p| p[2] > 200 && p[0] < 60));
        assert!(detailler(&j, [500.0, 0.0, 500.0, 900.0], 800, 95).is_err());
    }
}
