//! `embryon docs` : base documentaire (RAG). Les documents sont découpés en
//! morceaux, vectorisés et rangés dans le coffre chiffré ; `embryon chat`
//! retrouve ensuite les extraits utiles à chaque question.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use embryon_core::Config;
use embryon_llm::{Embedder, Engine};
use embryon_memory::{ChunkHit, Memory};

use crate::{chat, coffre};

/// Extensions lues comme du texte.
const TEXT_EXT: &[&str] = &[
    "txt", "md", "markdown", "rst", "csv", "json", "toml", "yaml", "yml", "xml", "html", "htm",
    "rs", "py", "kt", "java", "c", "h", "cpp", "hpp", "cs", "js", "ts", "go", "sh", "ps1", "sql",
    "tex", "log", "ini", "cfg",
];

/// Taille visée d'un morceau (caractères) et recouvrement entre morceaux.
const CHUNK_CHARS: usize = 1200;
const OVERLAP_CHARS: usize = 200;

#[derive(clap::Args)]
pub struct Args {
    #[command(subcommand)]
    action: Action,
}

#[derive(clap::Subcommand)]
enum Action {
    /// Ajoute un fichier ou un dossier entier (texte, Markdown, code, PDF).
    Ajouter {
        /// Fichiers ou dossiers.
        chemins: Vec<PathBuf>,
    },
    /// Liste les documents.
    Liste,
    /// Retire un document (par son numéro).
    Retirer { id: i64 },
    /// Cherche des extraits.
    Chercher { question: String },
}

pub fn run(cfg: &Config, args: Args, verbose: bool) -> Result<()> {
    let (_vault, mut memory) = coffre::unlock(cfg)?;
    match args.action {
        Action::Liste => {
            let docs = memory.list_documents()?;
            if docs.is_empty() {
                println!(
                    "Aucun document. Ajoute-en avec : embryon docs ajouter <fichier ou dossier>"
                );
            }
            for d in docs {
                println!(
                    "  n°{:<4} {} ({} morceaux) — {}",
                    d.id, d.title, d.chunks, d.path
                );
            }
        }
        Action::Retirer { id } => {
            if memory.delete_document(id)? {
                println!("Document n°{id} retiré.");
            } else {
                println!("Pas de document n°{id}.");
            }
        }
        Action::Ajouter { chemins } => {
            let engine = Engine::new(verbose)?;
            let emb_model = chat::load_embedder_model(cfg, &engine);
            let mut embedder = match &emb_model {
                Some(m) => Some(m.embedder()?),
                None => {
                    eprintln!("⚠ bge-m3 absent : les documents seront cherchables par mots-clés seulement.");
                    None
                }
            };
            if let Some(e) = embedder.as_mut() {
                chat::prepare_index(cfg, &mut memory, e)?;
            }
            let mut files = Vec::new();
            for c in &chemins {
                collect(c, &mut files)?;
            }
            if files.is_empty() {
                bail!("aucun fichier lisible trouvé");
            }
            for f in files {
                match add_file(&mut memory, embedder.as_mut(), &f) {
                    Ok(Some(n)) => println!("  ✔ {} ({n} morceaux)", f.display()),
                    Ok(None) => println!("  = {} (inchangé)", f.display()),
                    Err(e) => println!("  ✘ {} : {e:#}", f.display()),
                }
            }
        }
        Action::Chercher { question } => {
            let engine = Engine::new(verbose)?;
            let emb_model = chat::load_embedder_model(cfg, &engine);
            let mut embedder = match &emb_model {
                Some(m) => Some(m.embedder()?),
                None => None,
            };
            if let Some(e) = embedder.as_mut() {
                chat::prepare_index(cfg, &mut memory, e)?;
            }
            for h in recall(&memory, embedder.as_mut(), &question, 5, 1.0)? {
                println!("--- {} ---\n{}\n", h.title, h.text);
            }
        }
    }
    Ok(())
}

fn collect(path: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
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

fn is_supported(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_lowercase)
        .unwrap_or_default();
    ext == "pdf" || TEXT_EXT.contains(&ext.as_str())
}

/// Lit le texte d'un fichier (PDF compris).
pub fn read_text(path: &Path) -> Result<String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_lowercase)
        .unwrap_or_default();
    if ext == "pdf" {
        let bytes = std::fs::read(path)?;
        return pdf_extract::extract_text_from_mem(&bytes)
            .map_err(|e| anyhow::anyhow!("PDF illisible (scanné ? essaie /image) : {e}"));
    }
    let bytes = std::fs::read(path)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn add_file(
    memory: &mut Memory,
    mut embedder: Option<&mut Embedder<'_>>,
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
    let fingerprint = format!("{}-{modified}", meta.len());
    if memory.document_fingerprint(&key)?.as_deref() == Some(fingerprint.as_str()) {
        return Ok(None);
    }
    let text = read_text(path)?;
    let pieces = chunk(&text, CHUNK_CHARS, OVERLAP_CHARS);
    if pieces.is_empty() {
        bail!("aucun texte");
    }
    let title = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| key.clone());
    let mut chunks = Vec::with_capacity(pieces.len());
    for p in pieces {
        let emb = match embedder.as_deref_mut() {
            Some(e) => Some(e.embed(&format!("{title}\n{p}"))?),
            None => None,
        };
        chunks.push((p, emb));
    }
    let n = chunks.len();
    memory.add_document(&key, &title, &fingerprint, &chunks)?;
    Ok(Some(n))
}

/// Découpe un texte en morceaux d'environ `size` caractères, en coupant de préférence
/// entre deux paragraphes, puis entre deux phrases, avec un recouvrement.
pub fn chunk(text: &str, size: usize, overlap: usize) -> Vec<String> {
    let clean: String = text.replace("\r\n", "\n").replace('\u{0}', "");
    let chars: Vec<char> = clean.chars().collect();
    let mut out = Vec::new();
    let mut start = 0;
    while start < chars.len() {
        let mut end = (start + size).min(chars.len());
        if end < chars.len() {
            // Cherche une coupure naturelle dans la seconde moitié du morceau.
            let window: String = chars[start + size / 2..end].iter().collect();
            let cut = window
                .rfind("\n\n")
                .map(|i| i + 2)
                .or_else(|| window.rfind(". ").map(|i| i + 2))
                .or_else(|| window.rfind('\n').map(|i| i + 1));
            if let Some(byte_idx) = cut {
                end = start + size / 2 + window[..byte_idx].chars().count();
            }
        }
        let piece: String = chars[start..end].iter().collect::<String>();
        let piece = piece.split_whitespace().collect::<Vec<_>>().join(" ");
        if !piece.is_empty() {
            out.push(piece);
        }
        if end >= chars.len() {
            break;
        }
        start = end.saturating_sub(overlap).max(start + 1);
    }
    out
}

/// Extraits utiles pour une question (par le sens, sinon par mots-clés).
pub fn recall(
    memory: &Memory,
    embedder: Option<&mut Embedder<'_>>,
    question: &str,
    k: usize,
    max_distance: f64,
) -> Result<Vec<ChunkHit>> {
    let mut hits: Vec<ChunkHit> = match embedder {
        Some(e) => memory
            .search_chunks_by_embedding(&e.embed(question)?, k)?
            .into_iter()
            .filter(|h| h.distance.unwrap_or(0.0) <= max_distance)
            .collect(),
        None => Vec::new(),
    };
    if hits.len() < k {
        for h in memory.search_chunks_text(question, k)? {
            if hits.len() >= k {
                break;
            }
            if !hits.iter().any(|x| x.id == h.id) {
                hits.push(h);
            }
        }
    }
    Ok(hits)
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
    fn short_text_is_one_chunk() {
        assert_eq!(
            chunk("Bonjour\r\n  le   monde", 1200, 200),
            vec!["Bonjour le monde"]
        );
        assert!(chunk("   ", 1200, 200).is_empty());
    }
}
