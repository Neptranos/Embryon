//! `embryon docs` : base documentaire (RAG). Les documents sont découpés en
//! morceaux, vectorisés et rangés dans le coffre chiffré ; `embryon chat`
//! retrouve ensuite les extraits utiles à chaque question.

use std::path::PathBuf;

use anyhow::{bail, Result};
use embryon_core::Config;
use embryon_llm::Engine;
use embryon_runtime::docs::{add_file, collect, recall};
use embryon_runtime::index::{load_embedder_model, prepare_index, sens};

use crate::coffre;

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
            let emb_model = load_embedder_model(cfg, &engine);
            let mut embedder = match &emb_model {
                Some(m) => Some(m.embedder()?),
                None => {
                    eprintln!("⚠ bge-m3 absent : les documents seront cherchables par mots-clés seulement.");
                    None
                }
            };
            if let Some(e) = embedder.as_mut() {
                prepare_index(cfg, &mut memory, e)?;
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
            let emb_model = load_embedder_model(cfg, &engine);
            let mut embedder = match &emb_model {
                Some(m) => Some(m.embedder()?),
                None => None,
            };
            if let Some(e) = embedder.as_mut() {
                prepare_index(cfg, &mut memory, e)?;
            }
            let sens = sens(embedder.as_mut(), &question)?;
            for h in recall(&memory, sens.as_deref(), &question, 5, 1.0)? {
                println!("--- {} ---\n{}\n", h.title, h.text);
            }
        }
    }
    Ok(())
}
