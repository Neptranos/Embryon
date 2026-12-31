//! L'assistant devine-t-il encore bien quand la conversation est longue ?
//!
//! `cargo run --release -p embryon-llm --example predire_long -- cœur.gguf assistant.gguf texte.md 2000,16000,20000 [couches]`
use anyhow::Result;
use embryon_llm::{Engine, LoadOptions, SessionOptions};

const QUESTIONS: [&str; 2] = [
    "Raconte-moi en quelques phrases comment se forme un arc-en-ciel.",
    "Donne cinq idées de repas simples pour la semaine, avec les ingrédients.",
];

fn main() -> Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let couches = a.get(5).map_or(Ok(999), |n| n.parse())?;
    let texte = std::fs::read_to_string(&a[3])?;
    let mut reste = texte.as_str();
    let engine = Engine::new(false)?;
    let opts = LoadOptions {
        n_gpu_layers: couches,
        ..LoadOptions::default()
    };
    let coeur = engine.load(a[1].as_ref(), &opts)?;
    let so = SessionOptions {
        n_ctx: 32_768,
        ..SessionOptions::default()
    };
    let mut s = coeur.chat(&so, "Tu réponds en français.", 0.0)?;
    s.accelerer(engine.load(a[2].as_ref(), &opts)?)?;
    for cible in a[4].split(',') {
        let cible: usize = cible.parse()?;
        while s.ctx_used() + 1_200 < cible && !reste.is_empty() {
            let n = reste
                .char_indices()
                .nth(3_000)
                .map_or(reste.len(), |(i, _)| i);
            let (morceau, suite) = reste.split_at(n);
            reste = suite;
            s.ask(
                &format!("Note ceci, réponds seulement « ok ».\n\n{morceau}"),
                8,
                |_| {},
            )?;
        }
        for q in QUESTIONS {
            let (_, st) = s.ask(q, 120, |_| {})?;
            println!(
                "contexte {} : {:.1} tokens/s, {} écrits, {}",
                st.ctx_used,
                st.gen_tps,
                st.gen_tokens,
                s.devinettes()
            );
        }
    }
    Ok(())
}
