//! Documents scannés : un PDF dont les pages sont des photos n'a pas de texte à copier.
//! Embryon le lit comme une personne, page par page, avec ses yeux (Gemma et son lecteur
//! d'images), puis range le texte dans sa base de savoir.

use std::io::Cursor;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use anyhow::{anyhow, bail, Context, Result};
use embryon_llm::{ChatSession, ImageInput, Vision};
use image::{DynamicImage, GrayImage, ImageFormat, RgbImage};
use pdf_extract::{Dictionary, Document, Object, ObjectId, Stream};

/// Au-delà, le document occuperait la carte pendant des heures.
pub const PAGES_MAX: usize = 200;
/// En dessous de ce nombre de caractères par page, le texte n'est qu'un numéro de page
/// ou un tampon : le vrai contenu est dans l'image.
const TEXTE_MIN: usize = 40;
/// Une page est lue par bandes, pour que les petites lettres restent lisibles.
const BANDES: u32 = 3;
/// Part d'une bande reprise dans la suivante (une ligne coupée est lue entière une fois).
const REPRISE: f32 = 0.08;

const CONSIGNE: &str = "Tu recopies des pages scannées. Écris exactement le texte visible, dans \
l'ordre de lecture, sans rien ajouter, résumer ni corriger. Garde les titres, les listes et les \
tableaux (colonnes séparées par « | »). Écris [illisible] pour un mot que tu ne peux pas lire. \
Si l'image ne contient aucun texte, réponds exactement : VIDE";

/// Un PDF scanné, prêt à être lu.
pub struct Scan {
    doc: Document,
    pages: Vec<Option<ObjectId>>,
}

/// Dictionnaire désigné directement ou par référence.
fn dico<'a>(doc: &'a Document, d: &'a Dictionary, cle: &[u8]) -> Option<&'a Dictionary> {
    match d.get(cle).ok()? {
        Object::Reference(r) => doc.get_dictionary(*r).ok(),
        o => o.as_dict().ok(),
    }
}

/// Plus grande image d'une page (ses ressources peuvent venir d'un nœud parent).
fn image_de_page(doc: &Document, page: ObjectId) -> Option<ObjectId> {
    let mut noeud = doc.get_dictionary(page).ok()?;
    let mut tours = 0;
    let ressources = loop {
        if let Some(r) = dico(doc, noeud, b"Resources") {
            break r;
        }
        tours += 1;
        if tours > 32 {
            return None;
        }
        noeud = dico(doc, noeud, b"Parent")?;
    };
    dico(doc, ressources, b"XObject")?
        .iter()
        .filter_map(|(_, v)| {
            let id = v.as_reference().ok()?;
            let s = doc.get_object(id).ok()?.as_stream().ok()?;
            if s.dict.get(b"Subtype").ok()?.as_name().ok()? != b"Image" {
                return None;
            }
            Some((entier(doc, s, b"Width")? * entier(doc, s, b"Height")?, id))
        })
        .max()
        // Un logo n'est pas une page scannée.
        .filter(|(surface, _)| *surface >= 300_000)
        .map(|x| x.1)
}

fn entier(doc: &Document, s: &Stream, cle: &[u8]) -> Option<i64> {
    match s.dict.get(cle).ok()? {
        Object::Reference(r) => doc.get_object(*r).ok()?.as_i64().ok(),
        o => o.as_i64().ok(),
    }
}

impl Scan {
    /// Le contenu est-il un PDF scanné ? `None` si c'est un autre fichier, ou un PDF dont le
    /// texte se copie normalement.
    pub fn detecter(nom: &Path, octets: &[u8]) -> Option<Self> {
        if !nom
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
        {
            return None;
        }
        let doc = Document::load_mem(octets).ok()?;
        let pages: Vec<Option<ObjectId>> = doc
            .get_pages()
            .values()
            .map(|p| image_de_page(&doc, *p))
            .collect();
        let images = pages.iter().flatten().count();
        if images == 0 || images * 2 < pages.len() {
            return None;
        }
        let lettres = crate::docs::texte_pdf(octets)
            .map(|t| t.chars().filter(|c| c.is_alphanumeric()).count())
            .unwrap_or(0);
        (lettres < TEXTE_MIN * pages.len()).then_some(Self { doc, pages })
    }

    /// Nombre de pages.
    pub fn pages(&self) -> usize {
        self.pages.len()
    }

    /// Image d'une page ; `None` si la page n'en a pas.
    fn image(&self, page: usize) -> Result<Option<DynamicImage>> {
        let Some(id) = self.pages[page] else {
            return Ok(None);
        };
        let s = self.doc.get_object(id)?.as_stream()?;
        let filtres: Vec<String> = match s.dict.get(b"Filter") {
            Ok(Object::Array(a)) => a
                .iter()
                .filter_map(|o| o.as_name().ok())
                .map(|n| String::from_utf8_lossy(n).into_owned())
                .collect(),
            Ok(Object::Name(n)) => vec![String::from_utf8_lossy(n).into_owned()],
            _ => Vec::new(),
        };
        match filtres.last().map(String::as_str) {
            Some("DCTDecode") if filtres.len() == 1 => {
                Ok(Some(image::load_from_memory(&s.content)?))
            }
            Some("FlateDecode" | "LZWDecode") | None => self.pixels(s).map(Some),
            Some(f) => bail!("image compressée en {f}, un format que je ne sais pas lire"),
        }
    }

    /// Image enregistrée pixel par pixel : gris ou couleurs sur 8 bits, noir et blanc.
    fn pixels(&self, s: &Stream) -> Result<DynamicImage> {
        let brut = if s.dict.get(b"Filter").is_ok() {
            s.decompressed_content()?
        } else {
            s.content.clone()
        };
        let taille = |c| {
            entier(&self.doc, s, c)
                .and_then(|v| u32::try_from(v).ok())
                .filter(|v| (1..=20_000).contains(v))
                .ok_or_else(|| anyhow!("dimensions d'image illisibles"))
        };
        let (l, h) = (taille(b"Width")?, taille(b"Height")?);
        let points = l as usize * h as usize;
        if let Ok(Object::Array(a)) = s.dict.get(b"ColorSpace") {
            if a.first()
                .and_then(|o| o.as_name().ok())
                .is_some_and(|n| n == b"Indexed")
            {
                bail!("image à palette de couleurs, un format que je ne sais pas lire");
            }
        }
        if entier(&self.doc, s, b"BitsPerComponent") == Some(1)
            || s.dict
                .get(b"ImageMask")
                .is_ok_and(|o| matches!(o, Object::Boolean(true)))
        {
            let ligne = (l as usize).div_ceil(8);
            if brut.len() < ligne * h as usize {
                bail!("image incomplète");
            }
            return Ok(DynamicImage::ImageLuma8(GrayImage::from_fn(
                l,
                h,
                |x, y| {
                    let o = brut[y as usize * ligne + x as usize / 8];
                    image::Luma([if o >> (7 - x % 8) & 1 == 1 { 255 } else { 0 }])
                },
            )));
        }
        match brut.len() / points {
            1 => GrayImage::from_raw(l, h, brut[..points].to_vec()).map(DynamicImage::ImageLuma8),
            3 => RgbImage::from_raw(l, h, brut[..points * 3].to_vec()).map(DynamicImage::ImageRgb8),
            _ => None,
        }
        .context("couleurs d'image que je ne sais pas lire")
    }

    /// Bandes d'une page, de haut en bas, en PNG.
    fn bandes(&self, page: usize) -> Result<Vec<Vec<u8>>> {
        let Some(img) = self.image(page)? else {
            return Ok(Vec::new());
        };
        let (l, h) = (img.width(), img.height());
        // Une page en paysage ou une photo se lit en moins de bandes.
        let n = if h > l { BANDES } else { 2 };
        let pas = h.div_ceil(n);
        let reprise = (pas as f32 * REPRISE) as u32;
        (0..n)
            .map(|i| {
                let haut = (i * pas).saturating_sub(reprise);
                let bas = ((i + 1) * pas).min(h);
                let mut png = Cursor::new(Vec::new());
                img.crop_imm(0, haut, l, bas - haut)
                    .into_rgb8()
                    .write_to(&mut png, ImageFormat::Png)?;
                Ok(png.into_inner())
            })
            .collect()
    }

    /// Lit une page. `None` : lecture interrompue, à refaire.
    pub fn lire(
        &self,
        page: usize,
        session: &mut ChatSession<'_>,
        vision: &mut Vision,
        stop: Arc<AtomicBool>,
    ) -> Result<Option<String>> {
        let bandes = self.bandes(page)?;
        session.a_part(CONSIGNE, &[], 0.0, Some(stop), |s| {
            let mut texte = String::new();
            for b in &bandes {
                s.reset();
                let (r, stats) = s.ask_with_images(
                    vision,
                    &[ImageInput::Bytes(b)],
                    "Recopie le texte de cette partie de page.",
                    1500,
                    |_| {},
                )?;
                if stats.interrompue {
                    return Ok(None);
                }
                if r.trim() != "VIDE" {
                    raccorder(&mut texte, r.trim());
                }
            }
            Ok(Some(texte))
        })
    }
}

/// Ajoute la bande suivante, sans répéter les lignes lues dans les deux.
fn raccorder(texte: &mut String, suite: &str) {
    let fin: Vec<&str> = texte.lines().rev().take(6).collect();
    let lignes: Vec<&str> = suite.lines().collect();
    let doublon = (1..=lignes.len().min(fin.len()))
        .rev()
        .find(|n| {
            lignes[..*n]
                .iter()
                .rev()
                .zip(&fin)
                .all(|(a, b)| a.trim() == b.trim())
        })
        .unwrap_or(0);
    if !texte.is_empty() {
        texte.push('\n');
    }
    texte.push_str(&lignes[doublon..].join("\n"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use pdf_extract::dictionary;

    /// PDF dont chaque page est une image grise, avec ses ressources sur le nœud parent.
    fn pdf(pages: usize, l: i64, h: i64) -> Vec<u8> {
        let mut d = Document::with_version("1.5");
        let racine = d.new_object_id();
        let pixels = (0..l * h).map(|i| (i % 251) as u8).collect();
        let mut s = Stream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Image", "Width" => l, "Height" => h,
                "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8,
            },
            pixels,
        );
        s.compress().unwrap();
        let img = d.add_object(s);
        let enfants: Vec<Object> = (0..pages)
            .map(|_| {
                d.add_object(dictionary! { "Type" => "Page", "Parent" => racine })
                    .into()
            })
            .collect();
        d.objects.insert(
            racine,
            Object::Dictionary(dictionary! {
                "Type" => "Pages", "Kids" => enfants, "Count" => pages as i64,
                "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
                "Resources" => dictionary! { "XObject" => dictionary! { "Im0" => img } },
            }),
        );
        let cat = d.add_object(dictionary! { "Type" => "Catalog", "Pages" => racine });
        d.trailer.set("Root", cat);
        let mut v = Vec::new();
        d.save_to(&mut v).unwrap();
        v
    }

    #[test]
    fn pdf_scanne_reconnu_et_decoupe() {
        let v = pdf(2, 600, 900);
        let s = Scan::detecter(Path::new("facture.PDF"), &v).expect("scanné");
        assert_eq!(s.pages(), 2);
        let b = s.bandes(0).unwrap();
        assert_eq!(b.len(), 3);
        let derniere = image::load_from_memory(&b[2]).unwrap();
        assert_eq!((derniere.width(), derniere.height()), (600, 324));
        // Le bas de la page est bien là.
        assert_eq!(
            derniere.to_luma8().get_pixel(599, 323).0[0],
            ((600 * 900 - 1) % 251) as u8
        );
        assert!(Scan::detecter(Path::new("facture.txt"), &v).is_none());
        // Un simple logo ne fait pas un document scanné.
        assert!(Scan::detecter(Path::new("a.pdf"), &pdf(1, 100, 100)).is_none());
    }

    #[test]
    fn lignes_lues_deux_fois() {
        let mut t = "un\ndeux\ntrois".to_owned();
        raccorder(&mut t, "deux\ntrois\nquatre");
        assert_eq!(t, "un\ndeux\ntrois\nquatre");
        raccorder(&mut t, "cinq");
        assert!(t.ends_with("quatre\ncinq"));
    }
}
