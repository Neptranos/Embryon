//! `embryon memoire` et `embryon charte` : consulter et gérer la mémoire hors discussion.

use std::path::PathBuf;

use anyhow::Result;
use embryon_core::Config;
use embryon_llm::Engine;

use embryon_runtime::index::{load_embedder_model, prepare_index};
use embryon_runtime::souvenirs;

use crate::coffre;

#[derive(clap::Args)]
pub struct Args {
    /// Chercher des souvenirs par mots-clés.
    #[arg(long)]
    chercher: Option<String>,
    /// Oublier le souvenir n°…
    #[arg(long)]
    oublier: Option<i64>,
    /// Relire les conversations pas encore relues et en extraire les souvenirs
    /// (ce que fera la boucle nocturne en phase 5).
    #[arg(long)]
    relire: bool,
    /// Modèle à utiliser pour relire (par défaut : le cœur).
    #[arg(long)]
    reflex: bool,
}

pub fn run(cfg: &Config, args: Args, verbose: bool) -> Result<()> {
    let (_vault, mut memory) = coffre::unlock(cfg)?;

    if let Some(id) = args.oublier {
        if memory.delete_memory(id)? {
            println!("Souvenir n°{id} oublié.");
        } else {
            println!("Pas de souvenir n°{id}.");
        }
        return Ok(());
    }

    if args.relire {
        let pending = memory.conversations_to_review()?;
        if pending.is_empty() {
            println!("Aucune conversation à relire.");
            return Ok(());
        }
        let engine = Engine::new(verbose)?;
        let emb_model = load_embedder_model(cfg, &engine);
        let mut embedder = match &emb_model {
            Some(m) => Some(m.embedder()?),
            None => None,
        };
        if let Some(e) = embedder.as_mut() {
            prepare_index(cfg, &mut memory, e)?;
        }
        let spec = if args.reflex { &cfg.reflex } else { &cfg.core };
        let model = engine.load(
            &cfg.model_path(&spec.file),
            &embryon_llm::LoadOptions {
                n_gpu_layers: spec.n_gpu_layers,
                moe_on_cpu: spec.moe_on_cpu,
                ..Default::default()
            },
        )?;
        for c in pending {
            let added = souvenirs::extract_avec_modele(&model, &memory, embedder.as_mut(), c)?;
            println!(
                "Conversation n°{c} : {} souvenir(s) retenu(s).",
                added.len()
            );
            for a in added {
                println!("  - {a}");
            }
        }
        return Ok(());
    }

    let list = match &args.chercher {
        Some(q) => memory.search_text(q, 50)?,
        None => memory.list_memories(50)?,
    };
    println!("{} souvenir(s) au total.", memory.count_memories()?);
    for s in list {
        println!(
            "  n°{:<5} [{:<10}] {} (importance {}, {})",
            s.id,
            s.kind.as_str(),
            s.content,
            s.importance,
            &s.created_at[..10.min(s.created_at.len())]
        );
    }
    Ok(())
}

#[derive(clap::Args)]
pub struct CharteArgs {
    /// Remplacer la charte par le contenu de ce fichier (Markdown).
    #[arg(long)]
    modifier: Option<PathBuf>,
    /// Revenir à la charte par défaut.
    #[arg(long)]
    par_defaut: bool,
}

pub fn charte(cfg: &Config, args: CharteArgs) -> Result<()> {
    let (_vault, memory) = coffre::unlock(cfg)?;
    if let Some(path) = &args.modifier {
        let text = std::fs::read_to_string(path)?;
        memory.set_meta("charte", &text)?;
        println!("Charte mise à jour ({} caractères).", text.chars().count());
    } else if args.par_defaut {
        memory.set_meta("charte", embryon_core::DEFAULT_CHARTER)?;
        println!("Charte par défaut rétablie.");
    } else {
        let text = memory
            .meta("charte")?
            .unwrap_or_else(|| embryon_core::DEFAULT_CHARTER.to_owned());
        println!("{text}");
    }
    Ok(())
}
