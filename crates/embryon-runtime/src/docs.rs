//! Base documentaire : lecture des fichiers (texte, code, PDF, bureautique, EPUB), découpage en
//! morceaux, ajout au coffre et recherche d'extraits.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use embryon_llm::Embedder;
use embryon_memory::{ChunkHit, Memory};

/// Extensions lues comme du texte.
const TEXT_EXT: &[&str] = &[
    "txt", "md", "markdown", "rst", "csv", "json", "toml", "yaml", "yml", "xml", "html", "htm",
    "rs", "py", "kt", "java", "c", "h", "cpp", "hpp", "cs", "js", "ts", "go", "sh", "ps1", "sql",
    "tex", "log", "ini", "cfg",
];

/// Taille visée d'un morceau (caractères) et recouvrement entre morceaux.
const CHUNK_CHARS: usize = 1200;
const OVERLAP_CHARS: usize = 200;
/// Version du découpage, dans l'empreinte : la changer fait relire les documents quand ils
/// sont ajoutés de nouveau.
const DECOUPAGE: &str = "d2";

/// Liste récursivement les fichiers lisibles d'un chemin (fichier ou dossier).
pub fn collect(path: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    if path.is_dir() {
        for entry in
            std::fs::read_dir(path).with_context(|| format!("lecture de {}", path.display()))?
        {
            let p = entry?.path();
            let hidden = p
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with('.') || n == "target" || n == "node_modules");
            if !hidden {
                collect(&p, out)?;
            }
        }
    } else if is_supported(path) {
        out.push(path.to_path_buf());
    }
    Ok(())
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .map(str::to_lowercase)
        .unwrap_or_default()
}

/// Le fichier est-il lisible par la base documentaire (texte, code, PDF) ?
pub fn is_supported(path: &Path) -> bool {
    let ext = extension(path);
    ext == "pdf" || TEXT_EXT.contains(&ext.as_str()) || embryon_medias::est_document(&ext)
}

/// Lit le texte d'un fichier (PDF compris).
pub fn read_text(path: &Path) -> Result<String> {
    text_from_bytes(path, &std::fs::read(path)?)
}

/// Texte d'un contenu dont le nom donne le type (PDF ou texte).
pub fn text_from_bytes(name: &Path, bytes: &[u8]) -> Result<String> {
    if extension(name) == "pdf" {
        return texte_pdf(bytes);
    }
    // Word, Excel, PowerPoint, OpenDocument, EPUB.
    if embryon_medias::est_document(&extension(name)) {
        return embryon_medias::texte_document(&extension(name), bytes);
    }
    Ok(String::from_utf8_lossy(bytes).into_owned())
}

/// Texte d'un PDF, sans les espaces en trop laissés par la mise en page.
pub(crate) fn texte_pdf(bytes: &[u8]) -> Result<String> {
    // La bibliothèque panique sur certains PDF mal formés : ce n'est qu'un fichier illisible.
    let t = std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem(bytes))
        .map_err(|_| anyhow::anyhow!("PDF illisible"))?
        .map_err(|e| anyhow::anyhow!("PDF illisible : {e}"))?;
    Ok(t.lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect::<Vec<_>>()
        .join("\n"))
}

/// Clé et empreinte d'un document reçu en mémoire ; `None` s'il est déjà là à l'identique.
pub fn cle_nouvelle(memory: &Memory, name: &str, bytes: &[u8]) -> Result<Option<(String, String)>> {
    let key = format!("fenetre:{name}");
    let fingerprint = empreinte(bytes);
    let connue = memory.document_fingerprint(&key)?;
    Ok((connue.as_deref() != Some(fingerprint.as_str())).then_some((key, fingerprint)))
}

fn empreinte(bytes: &[u8]) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut h);
    format!("{DECOUPAGE}-{}-{:016x}", bytes.len(), h.finish())
}

/// Ajoute un document reçu en mémoire (glisser-déposer dans la fenêtre) ;
/// `Ok(None)` s'il est déjà présent à l'identique.
pub fn add_bytes(
    memory: &mut Memory,
    embedder: Option<&mut Embedder<'_>>,
    name: &str,
    bytes: &[u8],
) -> Result<Option<usize>> {
    let Some((key, fingerprint)) = cle_nouvelle(memory, name, bytes)? else {
        return Ok(None);
    };
    let text = text_from_bytes(Path::new(name), bytes)?;
    store(memory, embedder, &key, name, &fingerprint, &text).map(Some)
}

/// Ajoute (ou remplace) un texte rédigé par Embryon elle-même (fiche de veille…).
pub fn add_text(
    memory: &mut Memory,
    embedder: Option<&mut Embedder<'_>>,
    key: &str,
    title: &str,
    text: &str,
) -> Result<usize> {
    store(
        memory,
        embedder,
        key,
        title,
        &empreinte(text.as_bytes()),
        text,
    )
}

/// Découpe, indexe et range un texte.
pub(crate) fn store(
    memory: &mut Memory,
    mut embedder: Option<&mut Embedder<'_>>,
    key: &str,
    title: &str,
    fingerprint: &str,
    text: &str,
) -> Result<usize> {
    let pieces = chunk(text, CHUNK_CHARS, OVERLAP_CHARS);
    if pieces.is_empty() {
        bail!("aucun texte");
    }
    let mut chunks = Vec::with_capacity(pieces.len());
    for p in pieces {
        let emb = match embedder.as_deref_mut() {
            Some(e) => Some(e.embed(&format!("{title}\n{p}"))?),
            None => None,
        };
        chunks.push((p, emb));
    }
    let n = chunks.len();
    memory.add_document(key, title, fingerprint, &chunks)?;
    Ok(n)
}

/// Ajoute un fichier ; `Ok(None)` s'il est inchangé depuis le dernier ajout.
pub fn add_file(
    memory: &mut Memory,
    embedder: Option<&mut Embedder<'_>>,
    path: &Path,
) -> Result<Option<usize>> {
    let abs = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let key = abs.to_string_lossy().into_owned();
    let meta = std::fs::metadata(path)?;
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let fingerprint = format!("{DECOUPAGE}-{}-{modified}", meta.len());
    if memory.document_fingerprint(&key)?.as_deref() == Some(fingerprint.as_str()) {
        return Ok(None);
    }
    let bytes = std::fs::read(path)?;
    if let Some(s) = crate::scan::Scan::detecter(path, &bytes) {
        bail!(
            "document scanné ({} pages) : dépose-le dans la fenêtre d'Embryon, elle le lira page par page",
            s.pages()
        );
    }
    let text = text_from_bytes(path, &bytes)?;
    let title = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| key.clone());
    store(memory, embedder, &key, &title, &fingerprint, &text).map(Some)
}

/// Découpe un texte en morceaux d'environ `size` caractères, avec un recouvrement. Les
/// lignes et leurs décalages sont gardés (code, listes, tableaux) ; la coupure se fait de
/// préférence entre deux paragraphes, puis entre deux lignes, deux phrases, deux mots.
pub fn chunk(text: &str, size: usize, overlap: usize) -> Vec<String> {
    let mut clean = String::with_capacity(text.len());
    let mut vides = 0;
    for l in text.replace('\u{0}', "").lines() {
        let l = l.trim_end();
        vides = if l.is_empty() { vides + 1 } else { 0 };
        if vides < 2 {
            clean.push_str(l);
            clean.push('\n');
        }
    }
    let chars: Vec<char> = clean.trim_end().chars().collect();
    // Position juste après la dernière coupure naturelle de la plage.
    let coupure = |a: usize, b: usize| {
        let paires: [&[char]; 4] = [&['\n', '\n'], &['\n'], &['.', ' '], &[' ']];
        paires.iter().find_map(|m| {
            (a..(b + 1).saturating_sub(m.len()))
                .rev()
                .find(|i| chars[*i..].starts_with(m))
                .map(|i| i + m.len())
        })
    };
    let mut out = Vec::new();
    let mut start = 0;
    while start < chars.len() {
        let mut end = (start + size).min(chars.len());
        if end < chars.len() {
            end = coupure(start + size / 2, end).unwrap_or(end);
        }
        let piece: String = chars[start..end].iter().collect();
        let piece = piece.trim_matches('\n').trim_end();
        if !piece.trim().is_empty() {
            out.push(piece.to_owned());
        }
        if end >= chars.len() {
            break;
        }
        // Reprise sur un début de ligne ou de phrase plutôt qu'au milieu d'un mot.
        let reprise = end.saturating_sub(overlap);
        start = coupure(reprise, end - overlap / 2)
            .unwrap_or(reprise)
            .max(start + 1);
    }
    out
}

/// Extraits vraiment utiles pour une question (par le sens et par les mots qui comptent).
pub fn recall(
    memory: &Memory,
    embedder: Option<&mut Embedder<'_>>,
    question: &str,
    k: usize,
    max_distance: f64,
) -> Result<Vec<ChunkHit>> {
    let v = match embedder {
        Some(e) => Some(e.embed(question)?),
        None => None,
    };
    memory.rappeler_extraits(question, v.as_deref(), k, max_distance)
}

#[cfg(test)]
mod tests {
    use super::chunk;

    #[test]
    fn chunks_cover_text_with_overlap_and_prefer_paragraphs() {
        let para = "Phrase un. Phrase deux. ".repeat(30);
        let text = format!("{para}\n\n{para}\n\n{para}");
        let parts = chunk(&text, 1200, 200);
        assert!(parts.len() >= 2);
        assert!(parts.iter().all(|p| p.chars().count() <= 1200));
        // Le recouvrement garde la fin du morceau précédent au début du suivant.
        let tail: String = parts[0]
            .chars()
            .rev()
            .take(20)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        assert!(parts[1].contains(tail.trim()));
    }

    #[test]
    fn code_keeps_its_shape() {
        let code: String = (0..80)
            .map(|i| format!("def f{i}(x):\n    if x:\n        return {i}\n\n\n\n"))
            .collect();
        let parts = chunk(&code, 600, 100);
        assert!(parts.len() > 3);
        for p in &parts {
            assert!(p.contains(":\n    if x:\n        return "), "{p}");
            assert!(!p.contains("\n\n\n"));
            // Chaque morceau commence en début de ligne.
            assert!(p.starts_with("def ") || p.starts_with("    "), "{p}");
        }
        assert!(parts.last().unwrap().ends_with("return 79"));
    }

    #[test]
    fn short_text_is_one_chunk() {
        assert_eq!(
            chunk("Bonjour\r\n  le   monde", 1200, 200),
            vec!["Bonjour\n  le   monde"]
        );
        assert!(chunk("   ", 1200, 200).is_empty());
    }
}
