//! Texte des documents bureautiques.
//!
//! Word (.docx, .docm), PowerPoint (.pptx), OpenDocument (.odt, .odp), EPUB : archives
//! ZIP de XML, lues avec `zip` + `quick-xml`. Classeurs (.xlsx, .xlsm, .xlsb, .xls,
//! .ods) : `calamine`. Les anciens .doc/.ppt binaires ne sont pas gérés.

use std::io::{Cursor, Read};

use anyhow::{anyhow, bail, Context, Result};
use calamine::{open_workbook_auto_from_rs, Data, Reader};
use quick_xml::events::Event;
use quick_xml::Reader as XmlReader;
use zip::ZipArchive;

/// Extensions gérées (en minuscules).
pub const EXTENSIONS: &[&str] = &[
    "docx", "docm", "pptx", "odt", "odp", "epub", "xlsx", "xlsm", "xlsb", "xls", "ods",
];

/// Taille maximale du texte rendu (caractères).
const MAX_TEXTE: usize = 2_000_000;
/// Lignes maximales lues par feuille de classeur.
const MAX_LIGNES: usize = 5_000;
/// Taille maximale d'un fichier décompressé de l'archive (contre les « bombes » ZIP).
const MAX_PARTIE: u64 = 64 * 1024 * 1024;

pub fn est_document(extension: &str) -> bool {
    EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str())
}

/// Texte d'un document bureautique, d'après son extension.
pub fn texte_document(extension: &str, octets: &[u8]) -> Result<String> {
    let ext = extension.to_ascii_lowercase();
    let t = match ext.as_str() {
        "docx" | "docm" => docx(octets)?,
        "pptx" => pptx(octets)?,
        "odt" | "odp" => opendocument(octets)?,
        "epub" => epub(octets)?,
        "xlsx" | "xlsm" | "xlsb" | "xls" | "ods" => classeur(octets)?,
        _ => bail!("format .{ext} non géré"),
    };
    let mut t = nettoyer(&t);
    if t.chars().count() > MAX_TEXTE {
        t = t.chars().take(MAX_TEXTE).collect();
    }
    if t.trim().is_empty() {
        bail!("aucun texte dans ce document (images seules ?)");
    }
    Ok(t)
}

fn archive(octets: &[u8]) -> Result<ZipArchive<Cursor<&[u8]>>> {
    ZipArchive::new(Cursor::new(octets))
        .context("archive illisible (fichier abîmé ou protégé par mot de passe ?)")
}

fn partie(z: &mut ZipArchive<Cursor<&[u8]>>, nom: &str) -> Result<Vec<u8>> {
    let f = z
        .by_name(nom)
        .with_context(|| format!("« {nom} » absent du document"))?;
    let mut v = Vec::new();
    f.take(MAX_PARTIE).read_to_end(&mut v)?;
    Ok(v)
}

/// Façon de lire un XML.
struct Regles {
    /// Si renseigné, seul le texte à l'intérieur de ces balises compte (`t` pour Word
    /// et PowerPoint) ; sinon tout le texte.
    texte_dans: &'static [&'static str],
    /// Balises dont la fin termine un paragraphe.
    paragraphes: &'static [&'static str],
    /// Balises vides qui valent un retour à la ligne.
    retours: &'static [&'static str],
    /// Balises vides qui valent une tabulation.
    tabulations: &'static [&'static str],
    /// Balises vides qui valent une espace (OpenDocument `text:s`).
    espaces: &'static [&'static str],
    /// Balises dont le contenu est ignoré.
    ignorees: &'static [&'static str],
}

const WORD: Regles = Regles {
    texte_dans: &["t"],
    paragraphes: &["p", "tr"],
    retours: &["br", "cr"],
    tabulations: &["tab"],
    espaces: &[],
    ignorees: &["instrText", "delText"],
};

const PRESENTATION: Regles = Regles {
    texte_dans: &["t"],
    paragraphes: &["p"],
    retours: &["br"],
    tabulations: &[],
    espaces: &[],
    ignorees: &[],
};

const OPENDOCUMENT: Regles = Regles {
    texte_dans: &[],
    paragraphes: &["p", "h", "list-item", "table-row"],
    retours: &["line-break"],
    tabulations: &["tab"],
    espaces: &["s"],
    ignorees: &["annotation", "tracked-changes", "notes", "frame-name"],
};

const XHTML: Regles = Regles {
    texte_dans: &[],
    paragraphes: &[
        "p",
        "div",
        "li",
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "tr",
        "blockquote",
        "pre",
        "section",
        "dt",
        "dd",
    ],
    retours: &["br", "hr"],
    tabulations: &["td", "th"],
    espaces: &[],
    ignorees: &["script", "style", "head", "title"],
};

fn texte_xml(xml: &[u8], r: &Regles) -> Result<String> {
    let mut lecteur = XmlReader::from_reader(xml);
    let cfg = lecteur.config_mut();
    cfg.check_end_names = false;
    cfg.trim_text(false);
    let mut sortie = String::new();
    let mut dans_texte = 0usize;
    let mut ignore = 0usize;
    let mut tampon = Vec::new();
    loop {
        match lecteur.read_event_into(&mut tampon) {
            Ok(Event::Start(e)) => {
                let n = e.local_name();
                let n = n.as_ref();
                if r.ignorees.contains(&n) {
                    ignore += 1;
                } else if r.texte_dans.contains(&n) {
                    dans_texte += 1;
                }
            }
            Ok(Event::End(e)) => {
                let n = e.local_name();
                let n = n.as_ref();
                if r.ignorees.contains(&n) {
                    ignore = ignore.saturating_sub(1);
                } else if r.texte_dans.contains(&n) {
                    dans_texte = dans_texte.saturating_sub(1);
                } else if ignore == 0 && r.paragraphes.contains(&n) {
                    sortie.push('\n');
                } else if ignore == 0 && r.tabulations.contains(&n) {
                    sortie.push('\t');
                }
            }
            Ok(Event::Empty(e)) => {
                if ignore > 0 {
                    // rien
                } else {
                    let n = e.local_name();
                    let n = n.as_ref();
                    if r.retours.contains(&n) || r.paragraphes.contains(&n) {
                        sortie.push('\n');
                    } else if r.tabulations.contains(&n) {
                        sortie.push('\t');
                    } else if r.espaces.contains(&n) {
                        let c = e
                            .try_get_attribute("text:c")
                            .ok()
                            .flatten()
                            .and_then(|a| a.value.parse::<usize>().ok())
                            .unwrap_or(1);
                        sortie.extend(std::iter::repeat_n(' ', c.min(50)));
                    }
                }
            }
            Ok(Event::Text(t)) => {
                if ignore == 0 && (r.texte_dans.is_empty() || dans_texte > 0) {
                    sortie.push_str(&t.xml10_content());
                }
            }
            Ok(Event::GeneralRef(e)) => {
                if ignore == 0 && (r.texte_dans.is_empty() || dans_texte > 0) {
                    match e.resolve_char_ref() {
                        Ok(Some(c)) => sortie.push(if c == '\u{a0}' { ' ' } else { c }),
                        _ => sortie.push_str(entite(&e.xml10_content())),
                    }
                }
            }
            Ok(Event::CData(c)) => {
                if ignore == 0 && (r.texte_dans.is_empty() || dans_texte > 0) {
                    sortie.push_str(&c.xml10_content());
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(e) => {
                if sortie.is_empty() {
                    return Err(anyhow!("XML illisible : {e}"));
                }
                break; // garder ce qui a été lu
            }
        }
        tampon.clear();
        if sortie.len() > MAX_TEXTE * 4 {
            break;
        }
    }
    Ok(sortie)
}

/// Entités XML et HTML courantes (les XHTML d'EPUB utilisent souvent `&nbsp;`).
fn entite(nom: &str) -> &'static str {
    match nom {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" | "#160" | "#xA0" | "#xa0" => " ",
        "laquo" => "«",
        "raquo" => "»",
        "hellip" => "…",
        "mdash" => "—",
        "ndash" => "–",
        "rsquo" | "lsquo" => "'",
        "rdquo" | "ldquo" => "\"",
        "eacute" => "é",
        "egrave" => "è",
        "agrave" => "à",
        "ccedil" => "ç",
        "ecirc" => "ê",
        "ocirc" => "ô",
        "euro" => "€",
        _ => "",
    }
}

fn docx(octets: &[u8]) -> Result<String> {
    let mut z = archive(octets)?;
    let mut t = texte_xml(&partie(&mut z, "word/document.xml")?, &WORD)?;
    // Notes de bas de page et commentaires, s'il y en a.
    for (nom, titre) in [
        ("word/footnotes.xml", "Notes"),
        ("word/comments.xml", "Commentaires"),
    ] {
        if let Ok(x) = partie(&mut z, nom) {
            let n = texte_xml(&x, &WORD)?;
            if !n.trim().is_empty() {
                t.push_str(&format!("\n\n--- {titre} ---\n{n}"));
            }
        }
    }
    Ok(t)
}

/// Numéro dans un nom comme `ppt/slides/slide12.xml`.
fn numero(nom: &str) -> u32 {
    let base = nom.rsplit('/').next().unwrap_or(nom);
    base.chars()
        .filter(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .unwrap_or(0)
}

fn pptx(octets: &[u8]) -> Result<String> {
    let mut z = archive(octets)?;
    let mut diapos: Vec<String> = z
        .file_names()
        .flatten()
        .filter(|n| n.starts_with("ppt/slides/slide") && n.ends_with(".xml"))
        .map(|n| n.into_owned())
        .collect();
    diapos.sort_by_key(|n| numero(n));
    if diapos.is_empty() {
        bail!("aucune diapositive");
    }
    let mut t = String::new();
    for (i, d) in diapos.iter().enumerate() {
        t.push_str(&format!("--- Diapositive {} ---\n", i + 1));
        t.push_str(&texte_xml(&partie(&mut z, d)?, &PRESENTATION)?);
        // Notes de l'orateur.
        let notes = format!("ppt/notesSlides/notesSlide{}.xml", numero(d));
        if let Ok(x) = partie(&mut z, &notes) {
            let n = texte_xml(&x, &PRESENTATION)?;
            let n = n.trim();
            if !n.is_empty() && !n.chars().all(|c| c.is_ascii_digit()) {
                t.push_str(&format!("\n(Notes : {n})"));
            }
        }
        t.push_str("\n\n");
    }
    Ok(t)
}

fn opendocument(octets: &[u8]) -> Result<String> {
    let mut z = archive(octets)?;
    texte_xml(&partie(&mut z, "content.xml")?, &OPENDOCUMENT)
}

/// Valeur d'un attribut dans un XML, pour un élément donné (lecture simple de l'OPF).
fn attributs(xml: &[u8], element: &str) -> Vec<Vec<(String, String)>> {
    let mut lecteur = XmlReader::from_reader(xml);
    lecteur.config_mut().check_end_names = false;
    let mut v = Vec::new();
    let mut tampon = Vec::new();
    loop {
        match lecteur.read_event_into(&mut tampon) {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) if e.local_name().as_ref() == element => {
                v.push(
                    e.attributes()
                        .flatten()
                        .map(|a| (a.key.local_name().as_ref().to_string(), a.value.to_string()))
                        .collect(),
                );
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        tampon.clear();
    }
    v
}

fn valeur<'a>(a: &'a [(String, String)], nom: &str) -> Option<&'a str> {
    a.iter().find(|(n, _)| n == nom).map(|(_, v)| v.as_str())
}

/// Décode les `%20` des chemins d'un EPUB.
fn sans_pourcent(s: &str) -> String {
    let b = s.as_bytes();
    let mut v = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(x) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                v.push(x);
                i += 3;
                continue;
            }
        }
        v.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&v).into_owned()
}

fn epub(octets: &[u8]) -> Result<String> {
    let mut z = archive(octets)?;
    let conteneur = partie(&mut z, "META-INF/container.xml")?;
    let opf = attributs(&conteneur, "rootfile")
        .iter()
        .find_map(|a| valeur(a, "full-path").map(str::to_string))
        .ok_or_else(|| anyhow!("EPUB sans table des matières (container.xml)"))?;
    let dossier = opf
        .rsplit_once('/')
        .map(|(d, _)| format!("{d}/"))
        .unwrap_or_default();
    let opf_xml = partie(&mut z, &opf)?;
    let manifeste = attributs(&opf_xml, "item");
    let ordre = attributs(&opf_xml, "itemref");
    let mut t = String::new();
    for r in &ordre {
        let Some(id) = valeur(r, "idref") else {
            continue;
        };
        let Some(item) = manifeste.iter().find(|m| valeur(m, "id") == Some(id)) else {
            continue;
        };
        let Some(href) = valeur(item, "href") else {
            continue;
        };
        let chemin = sans_pourcent(&format!(
            "{dossier}{}",
            href.split('#').next().unwrap_or(href)
        ));
        if let Ok(x) = partie(&mut z, &chemin) {
            t.push_str(&texte_xml(&x, &XHTML)?);
            t.push_str("\n\n");
        }
        if t.len() > MAX_TEXTE * 4 {
            break;
        }
    }
    if t.trim().is_empty() {
        bail!("EPUB vide ou protégé (DRM) : seuls les livres sans verrou se lisent");
    }
    Ok(t)
}

fn cellule(d: &Data) -> String {
    match d {
        Data::Empty => String::new(),
        Data::String(s) => s.replace(['\t', '\n'], " "),
        Data::Float(f) => {
            if f.fract() == 0.0 && f.abs() < 1e15 {
                format!("{}", *f as i64)
            } else {
                format!("{f}")
            }
        }
        Data::Int(i) => i.to_string(),
        Data::Bool(b) => if *b { "VRAI" } else { "FAUX" }.into(),
        Data::DateTime(d) => {
            let (a, m, j, h, mi, _, _) = d.to_ymd_hms_milli();
            if (h, mi) == (0, 0) {
                format!("{a:04}-{m:02}-{j:02}")
            } else {
                format!("{a:04}-{m:02}-{j:02} {h:02}:{mi:02}")
            }
        }
        Data::DateTimeIso(s) | Data::DurationIso(s) => s.clone(),
        Data::Error(e) => format!("#{e:?}"),
    }
}

fn classeur(octets: &[u8]) -> Result<String> {
    let mut c = open_workbook_auto_from_rs(Cursor::new(octets.to_vec()))
        .map_err(|e| anyhow!("classeur illisible : {e}"))?;
    let mut t = String::new();
    for nom in c.sheet_names() {
        let Ok(plage) = c.worksheet_range(&nom) else {
            continue;
        };
        if plage.is_empty() {
            continue;
        }
        t.push_str(&format!(
            "## Feuille « {nom} » ({} lignes)\n",
            plage.height()
        ));
        for (i, ligne) in plage.rows().enumerate() {
            if i >= MAX_LIGNES {
                t.push_str(&format!(
                    "… ({} lignes de plus)\n",
                    plage.height() - MAX_LIGNES
                ));
                break;
            }
            let cellules: Vec<String> = ligne.iter().map(cellule).collect();
            let fin = cellules
                .iter()
                .rposition(|c| !c.is_empty())
                .map_or(0, |p| p + 1);
            if fin > 0 {
                t.push_str(&cellules[..fin].join("\t"));
                t.push('\n');
            }
        }
        t.push('\n');
    }
    Ok(t)
}

/// Espaces en trop, lignes vides multiples.
fn nettoyer(t: &str) -> String {
    let mut s = String::with_capacity(t.len());
    let mut vides = 0;
    for l in t.lines() {
        let l = l.trim();
        if l.trim().is_empty() {
            vides += 1;
            if vides <= 1 && !s.is_empty() {
                s.push('\n');
            }
        } else {
            vides = 0;
            s.push_str(l);
            s.push('\n');
        }
    }
    s.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn zip(fichiers: &[(&str, &str)]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (n, c) in fichiers {
            w.start_file(*n, SimpleFileOptions::default()).unwrap();
            w.write_all(c.as_bytes()).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn word() {
        let d = zip(&[(
            "word/document.xml",
            r#"<?xml version="1.0"?><w:document xmlns:w="x"><w:body>
            <w:p><w:r><w:t>Bonjour</w:t></w:r><w:r><w:t xml:space="preserve"> Jérémie &amp; Embryon</w:t></w:r></w:p>
            <w:p><w:r><w:instrText>PAGE</w:instrText><w:t>Ligne</w:t><w:tab/><w:t>deux</w:t></w:r></w:p>
            <w:tbl><w:tr><w:tc><w:p><w:r><w:t>A1</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
            </w:body></w:document>"#,
        )]);
        let t = texte_document("docx", &d).unwrap();
        assert_eq!(t, "Bonjour Jérémie & Embryon\nLigne\tdeux\nA1");
    }

    #[test]
    fn presentation_dans_l_ordre() {
        let s = |x: &str| {
            format!(
                r#"<p:sld xmlns:a="a" xmlns:p="p"><a:p><a:r><a:t>{x}</a:t></a:r></a:p></p:sld>"#
            )
        };
        let d = zip(&[
            ("ppt/slides/slide10.xml", &s("dix")),
            ("ppt/slides/slide2.xml", &s("deux")),
            ("ppt/slides/slide1.xml", &s("un")),
        ]);
        let t = texte_document("pptx", &d).unwrap();
        let (a, b, c) = (
            t.find("un").unwrap(),
            t.find("deux").unwrap(),
            t.find("dix").unwrap(),
        );
        assert!(a < b && b < c, "{t}");
        assert!(t.contains("Diapositive 3"));
    }

    #[test]
    fn opendocument_texte() {
        let d = zip(&[(
            "content.xml",
            r#"<office:document-content xmlns:office="o" xmlns:text="t"><office:body><office:text>
            <text:h>Titre</text:h><text:p>Un<text:s text:c="3"/>deux<text:line-break/>trois</text:p><text:p><office:annotation><text:p>caché</text:p></office:annotation>vu</text:p>
            </office:text></office:body></office:document-content>"#,
        )]);
        assert_eq!(
            texte_document("odt", &d).unwrap(),
            "Titre\nUn   deux\ntrois\nvu"
        );
    }

    #[test]
    fn livre_epub() {
        let d = zip(&[
            ("mimetype", "application/epub+zip"),
            (
                "META-INF/container.xml",
                r#"<container><rootfiles><rootfile full-path="OEBPS/livre.opf"/></rootfiles></container>"#,
            ),
            (
                "OEBPS/livre.opf",
                r#"<package><manifest><item id="c2" href="Texte/chap%202.xhtml"/><item id="c1" href="Texte/c1.xhtml"/></manifest>
                <spine><itemref idref="c1"/><itemref idref="c2"/></spine></package>"#,
            ),
            (
                "OEBPS/Texte/c1.xhtml",
                r#"<html><head><title>T</title><style>p{}</style></head><body><h1>Chapitre&nbsp;1</h1><p>Il était une fois.</p></body></html>"#,
            ),
            (
                "OEBPS/Texte/chap 2.xhtml",
                r#"<html><body><p>La fin.</p></body></html>"#,
            ),
        ]);
        assert_eq!(
            texte_document("epub", &d).unwrap(),
            "Chapitre 1\nIl était une fois.\n\nLa fin."
        );
    }

    #[test]
    fn mauvais_fichiers() {
        assert!(texte_document("docx", b"pas un zip").is_err());
        assert!(texte_document("xlsx", b"pas un zip").is_err());
        assert!(texte_document("rtf", b"x").is_err());
        assert!(est_document("DOCX") && !est_document("pdf"));
    }
}
