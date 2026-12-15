//! `embryon chat` : discussion dans le terminal, avec mémoire persistante.

use std::io::{BufRead, Write};
use std::path::PathBuf;

use anyhow::Result;
use embryon_core::Config;
use embryon_llm::{Embedder, Engine, LoadOptions, Model, SessionOptions};
use embryon_memory::{Memory, MemoryKind};

use crate::{coffre, docs, souvenirs};

#[derive(clap::Args)]
pub struct Args {
    /// Utilise le modèle réflexe (Gemma 4 E4B) au lieu du cœur.
    #[arg(long)]
    reflex: bool,
    /// Fichier GGUF à utiliser à la place (chemin complet ou relatif au dossier des modèles).
    #[arg(long)]
    model: Option<PathBuf>,
    /// Adaptateur LoRA (expert) à appliquer.
    #[arg(long)]
    lora: Option<PathBuf>,
    /// Intensité de l'adaptateur LoRA.
    #[arg(long, default_value_t = 1.0)]
    lora_scale: f32,
    /// Température (0 = toujours la réponse la plus probable).
    #[arg(long, default_value_t = 1.0)]
    temp: f32,
    /// Nombre maximal de tokens par réponse.
    #[arg(long, default_value_t = 1024)]
    max_tokens: usize,
    /// Taille du contexte (sinon celle de la configuration).
    #[arg(long)]
    ctx: Option<u32>,
    /// Sans coffre ni mémoire (rien n'est enregistré).
    #[arg(long)]
    sans_memoire: bool,
}

const HELP: &str = "Commandes : /image <fichier> [question], /souvenirs [mots], /retiens <texte>, \
/oublie <n°>, /reset, /quitter";

pub fn run(cfg: &Config, args: Args, verbose: bool) -> Result<()> {
    // 1) Coffre et mémoire.
    let mut store = if args.sans_memoire {
        None
    } else {
        let (_vault, memory) = coffre::unlock(cfg)?;
        Some(memory)
    };
    let system = match &store {
        Some(m) => format!(
            "{}\n\nNous sommes le {}.",
            m.meta("charte")?
                .unwrap_or_else(|| embryon_core::DEFAULT_CHARTER.to_owned()),
            chrono::Local::now().format("%d/%m/%Y")
        ),
        None => cfg.system_prompt.clone(),
    };

    // 2) Modèles.
    let spec = if args.reflex { &cfg.reflex } else { &cfg.core };
    let path = cfg.model_path(args.model.as_deref().unwrap_or(&spec.file));
    let engine = Engine::new(verbose)?;

    let emb_model = match &store {
        Some(_) => load_embedder_model(cfg, &engine),
        None => None,
    };
    let mut embedder = match &emb_model {
        Some(m) => Some(m.embedder()?),
        None => None,
    };
    if let (Some(mem), Some(e)) = (store.as_mut(), embedder.as_mut()) {
        prepare_index(cfg, mem, e)?;
    }

    eprintln!("Chargement de {}…", path.display());
    let mut model = engine.load(
        &path,
        &LoadOptions {
            n_gpu_layers: spec.n_gpu_layers,
            moe_on_cpu: spec.moe_on_cpu,
        },
    )?;
    eprintln!(
        "Chargé en {:.1} s ({}).",
        model.load_seconds(),
        model.architecture()
    );
    let mut adapter = match &args.lora {
        Some(p) => Some(model.load_lora(p)?),
        None => None,
    };
    let opts = SessionOptions {
        n_ctx: args.ctx.unwrap_or(spec.n_ctx),
        ..SessionOptions::default()
    };

    let conversation = match &store {
        Some(m) => Some(m.new_conversation()?),
        None => None,
    };

    // 3) Boucle de discussion.
    {
        let mut session = model.chat(&opts, &system, args.temp)?;
        let mut vision: Option<embryon_llm::Vision> = None;
        if let Some(a) = adapter.as_mut() {
            session.set_lora(a, args.lora_scale)?;
            eprintln!(
                "Expert LoRA actif : {}",
                args.lora.as_ref().unwrap().display()
            );
        }
        match &store {
            Some(m) => eprintln!(
                "Mémoire ouverte : {} souvenir(s){}.",
                m.count_memories()?,
                if embedder.is_some() {
                    ""
                } else {
                    " (recherche par mots-clés seulement : modèle bge-m3 absent)"
                }
            ),
            None => eprintln!("Mode sans mémoire : rien ne sera enregistré."),
        }
        eprintln!("{HELP}\n");

        let stdin = std::io::stdin();
        let mut stdout = std::io::stdout();
        loop {
            print!("Toi > ");
            stdout.flush()?;
            let mut line = String::new();
            if stdin.lock().read_line(&mut line)? == 0 {
                break;
            }
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            // Image jointe : « /image chemin [question] ».
            let mut image: Option<PathBuf> = None;
            let mut line = line.to_owned();
            if let Some(rest) = line.strip_prefix("/image") {
                match split_path(rest.trim()) {
                    Some((p, q)) => {
                        if vision.is_none() {
                            match &spec.mmproj {
                                Some(mm) => {
                                    eprintln!("(chargement du lecteur d'images…)");
                                    match model.vision(&cfg.model_path(mm)) {
                                        Ok(v) => vision = Some(v),
                                        Err(e) => {
                                            eprintln!("  ⚠ {e:#}\n");
                                            continue;
                                        }
                                    }
                                }
                                None => {
                                    eprintln!("  ⚠ aucun « mmproj » configuré pour ce modèle\n");
                                    continue;
                                }
                            }
                        }
                        image = Some(p);
                        line = if q.is_empty() {
                            "Décris cette image.".to_owned()
                        } else {
                            q
                        };
                    }
                    None => {
                        eprintln!("  usage : /image <fichier> [question]\n");
                        continue;
                    }
                }
            }
            let line = line.as_str();
            if image.is_none() && line.starts_with('/') {
                match command(line, store.as_ref(), embedder.as_mut(), &mut session) {
                    Ok(true) => continue,
                    Ok(false) => break,
                    Err(e) => {
                        eprintln!("  ⚠ {e:#}\n");
                        continue;
                    }
                }
            }

            let prompt = match &store {
                Some(m) => {
                    let found = souvenirs::recall(cfg, m, embedder.as_mut(), line)?;
                    let extracts =
                        docs::recall(m, embedder.as_mut(), line, 3, cfg.memory.max_distance)?;
                    if verbose && (!found.is_empty() || !extracts.is_empty()) {
                        eprintln!(
                            "  (souvenirs rappelés : {}, extraits de documents : {})",
                            found.len(),
                            extracts.len()
                        );
                    }
                    souvenirs::with_context(line, &found, &extracts)
                }
                None => line.to_owned(),
            };
            print!("Embryon > ");
            stdout.flush()?;
            let print_piece = |piece: &str| {
                print!("{piece}");
                let _ = std::io::stdout().flush();
            };
            let result = match (&image, vision.as_mut()) {
                (Some(img), Some(v)) => session.ask_with_images(
                    v,
                    &[img.as_path()],
                    &prompt,
                    args.max_tokens,
                    print_piece,
                ),
                _ => session.ask(&prompt, args.max_tokens, print_piece),
            };
            match result {
                Ok((answer, stats)) => {
                    if let (Some(m), Some(c)) = (&store, conversation) {
                        let said = match &image {
                            Some(img) => format!("[image : {}] {line}", img.display()),
                            None => line.to_owned(),
                        };
                        m.add_message(c, "user", &said)?;
                        m.add_message(c, "assistant", &answer)?;
                    }
                    eprintln!(
                        "\n  [{:.0} tok/s en lecture, {:.1} tok/s en génération, contexte {}/{}]\n",
                        stats.prompt_tps, stats.gen_tps, stats.ctx_used, opts.n_ctx
                    );
                }
                Err(e) => eprintln!("\n  ⚠ {e:#}\n"),
            }
        }
    }

    // 4) Relire la conversation pour en garder les souvenirs.
    if let (Some(m), Some(c)) = (&store, conversation) {
        if !m.messages(c)?.is_empty() {
            eprintln!("Je relis notre conversation pour m'en souvenir…");
            let added = souvenirs::extract(&model, m, embedder.as_mut(), c)?;
            if added.is_empty() {
                eprintln!("Rien de nouveau à retenir.");
            } else {
                eprintln!("Retenu :");
                for a in added {
                    eprintln!("  - {a}");
                }
            }
        }
    }
    Ok(())
}

/// Traite une commande « /… ». Renvoie `false` pour quitter.
fn command(
    line: &str,
    store: Option<&Memory>,
    embedder: Option<&mut Embedder<'_>>,
    session: &mut embryon_llm::ChatSession<'_>,
) -> Result<bool> {
    let (cmd, rest) = line.split_once(' ').unwrap_or((line, ""));
    let rest = rest.trim();
    let need_memory = || store.ok_or_else(|| anyhow::anyhow!("mode sans mémoire"));
    match cmd {
        "/quitter" | "/quit" | "/exit" => return Ok(false),
        "/reset" => {
            session.reset();
            eprintln!("(conversation oubliée ; les souvenirs restent)\n");
        }
        "/aide" | "/help" => eprintln!("{HELP}\n"),
        "/souvenirs" => {
            let m = need_memory()?;
            let list = if rest.is_empty() {
                m.list_memories(30)?
            } else {
                m.search_text(rest, 30)?
            };
            if list.is_empty() {
                eprintln!("(aucun souvenir)");
            }
            for s in list {
                eprintln!("  n°{} [{}] {}", s.id, s.kind.as_str(), s.content);
            }
            eprintln!();
        }
        "/retiens" => {
            let m = need_memory()?;
            if rest.is_empty() {
                anyhow::bail!("usage : /retiens <texte>");
            }
            let emb = match embedder {
                Some(e) => Some(e.embed(rest)?),
                None => None,
            };
            let id = m.add_memory(MemoryKind::Fait, rest, 4, None, emb.as_deref())?;
            eprintln!("(retenu, n°{id})\n");
        }
        "/oublie" => {
            let m = need_memory()?;
            let id: i64 = rest
                .parse()
                .map_err(|_| anyhow::anyhow!("usage : /oublie <n°>"))?;
            if m.delete_memory(id)? {
                eprintln!("(souvenir n°{id} oublié)\n");
            } else {
                eprintln!("(pas de souvenir n°{id})\n");
            }
        }
        other => eprintln!("Commande inconnue : {other}. {HELP}\n"),
    }
    Ok(true)
}

/// Charge bge-m3 s'il est présent ; sinon la mémoire marche par mots-clés.
pub fn load_embedder_model<'e>(cfg: &Config, engine: &'e Engine) -> Option<Model<'e>> {
    let path = cfg.model_path(&cfg.memory.embedding_model);
    if !path.is_file() {
        return None;
    }
    match engine.load(&path, &LoadOptions::default()) {
        Ok(m) => Some(m),
        Err(e) => {
            eprintln!("  ⚠ modèle d'embeddings non chargé : {e:#}");
            None
        }
    }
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

/// Sépare « chemin question » ; le chemin peut être entre guillemets (espaces).
fn split_path(s: &str) -> Option<(PathBuf, String)> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let (path, rest) = if let Some(q) = s.strip_prefix('"') {
        let end = q.find('"')?;
        (&q[..end], &q[end + 1..])
    } else {
        s.split_once(' ').unwrap_or((s, ""))
    };
    Some((PathBuf::from(path), rest.trim().to_owned()))
}

#[cfg(test)]
mod tests {
    use super::split_path;
    use std::path::PathBuf;

    #[test]
    fn image_path_with_and_without_quotes() {
        assert_eq!(
            split_path(r#""C:\Mes photos\chat.jpg" Qui est-ce ?"#),
            Some((
                PathBuf::from(r"C:\Mes photos\chat.jpg"),
                "Qui est-ce ?".into()
            ))
        );
        assert_eq!(
            split_path("photo.png"),
            Some((PathBuf::from("photo.png"), String::new()))
        );
        assert_eq!(split_path("  "), None);
    }
}
