//! Modèle d'embeddings et index vectoriel de la mémoire.

use anyhow::Result;
use embryon_core::Config;
use embryon_llm::{Embedder, Engine, LoadOptions, Model};
use embryon_memory::Memory;

/// Charge bge-m3 s'il est présent ; sinon la mémoire marche par mots-clés.
pub fn load_embedder_model<'e>(cfg: &Config, engine: &'e Engine) -> Option<Model<'e>> {
    let path = cfg.model_path(&cfg.memory.embedding_model);
    if !path.is_file() {
        return None;
    }
    match engine.load(
        &path,
        &LoadOptions {
            n_gpu_layers: cfg.memory.n_gpu_layers,
            ..LoadOptions::default()
        },
    ) {
        Ok(m) => Some(m),
        Err(e) => {
            eprintln!("  ⚠ modèle d'embeddings non chargé : {e:#}");
            None
        }
    }
}

/// Vecteur de sens d'un texte, à calculer une fois puis à donner à chaque recherche.
pub fn sens(embedder: Option<&mut Embedder<'_>>, texte: &str) -> Result<Option<Vec<f32>>> {
    embedder.map(|e| e.embed(texte)).transpose()
}

/// Fixe la dimension de l'index et calcule les vecteurs manquants.
pub fn prepare_index(cfg: &Config, mem: &mut Memory, e: &mut Embedder<'_>) -> Result<()> {
    let name = cfg.memory.embedding_model.to_string_lossy().into_owned();
    mem.set_embedding_dim(e.dim(), &name)?;
    let missing = mem.memories_without_embedding()?;
    if !missing.is_empty() {
        eprintln!("Indexation de {} souvenir(s)…", missing.len());
        for m in missing {
            let v = e.embed(&m.content)?;
            mem.set_memory_embedding(m.id, &v)?;
        }
    }
    let chunks = mem.chunks_without_embedding()?;
    if !chunks.is_empty() {
        eprintln!("Indexation de {} extrait(s) de documents…", chunks.len());
        for (id, text) in chunks {
            let v = e.embed(&text)?;
            mem.set_chunk_embedding(id, &v)?;
        }
    }
    Ok(())
}
