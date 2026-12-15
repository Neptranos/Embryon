//! `embryon chat` : discussion dans le terminal.

use std::io::{BufRead, Write};
use std::path::PathBuf;

use anyhow::Result;
use embryon_core::Config;
use embryon_llm::{Engine, LoadOptions, SessionOptions};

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
}

pub fn run(cfg: &Config, args: Args, verbose: bool) -> Result<()> {
    let spec = if args.reflex { &cfg.reflex } else { &cfg.core };
    let path = cfg.model_path(args.model.as_deref().unwrap_or(&spec.file));

    let engine = Engine::new(verbose)?;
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
    let mut session = model.chat(&opts, &cfg.system_prompt, args.temp)?;
    if let Some(a) = adapter.as_mut() {
        session.set_lora(a, args.lora_scale)?;
        eprintln!(
            "Expert LoRA actif : {}",
            args.lora.as_ref().unwrap().display()
        );
    }

    eprintln!("Écris ton message. /reset pour oublier la conversation, /quitter pour sortir.\n");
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
        match line {
            "" => continue,
            "/quitter" | "/quit" | "/exit" => break,
            "/reset" => {
                session.reset();
                eprintln!("(conversation oubliée)\n");
                continue;
            }
            _ => {}
        }
        print!("Embryon > ");
        stdout.flush()?;
        let result = session.ask(line, args.max_tokens, |piece| {
            print!("{piece}");
            let _ = std::io::stdout().flush();
        });
        match result {
            Ok((_, stats)) => eprintln!(
                "\n  [{:.0} tok/s en lecture, {:.1} tok/s en génération, contexte {}/{}]\n",
                stats.prompt_tps, stats.gen_tps, stats.ctx_used, opts.n_ctx
            ),
            Err(e) => eprintln!("\n  ⚠ {e:#}\n"),
        }
    }
    Ok(())
}
