//! Écriture avec et sans l'assistant qui devine les tokens : même texte, et quelle vitesse ?
//!
//! `cargo run --release -p embryon-llm --example predire -- cœur.gguf assistant.gguf [couches] [tokens]`
use anyhow::Result;
use embryon_llm::{Engine, LoadOptions, SessionOptions};

const QUESTIONS: [&str; 3] = [
    "Raconte-moi en quelques phrases comment se forme un arc-en-ciel.",
    "Écris une fonction Python qui trie une liste de dictionnaires par une clé donnée.",
    "Donne cinq idées de repas simples pour la semaine, avec les ingrédients.",
];

fn main() -> Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let couches = a.get(3).map_or(Ok(999), |n| n.parse())?;
    let max = a.get(4).map_or(Ok(200), |n| n.parse())?;
    let engine = Engine::new(false)?;
    let opts = LoadOptions {
        n_gpu_layers: couches,
        ..LoadOptions::default()
    };
    let coeur = engine.load(a[1].as_ref(), &opts)?;
    let assistant = engine.load(a[2].as_ref(), &opts)?;
    let so = SessionOptions::default();
    for temperature in [0.0, 1.0] {
        let mut textes: Vec<Vec<String>> = Vec::new();
        for avec in [false, true] {
            let mut s = coeur.chat(&so, "Tu réponds en français.", temperature)?;
            if avec {
                s.accelerer(&assistant)?;
            }
            println!(
                "T={temperature} assistant={avec}, carte libre : {:?} Mo",
                engine.gpu_free_memory().map(|l| l >> 20)
            );
            let mut v = Vec::new();
            // Une seule conversation : les tours se suivent dans le même contexte.
            for q in QUESTIONS {
                let (texte, st) = s.ask(q, max, |_| {})?;
                println!(
                    "  {:.1} tokens/s, {} tokens, devinettes justes : {:?}",
                    st.gen_tps,
                    st.gen_tokens,
                    s.devinettes_justes()
                );
                v.push(texte);
            }
            textes.push(v);
        }
        if temperature == 0.0 {
            for (x, y) in textes[0].iter().zip(&textes[1]) {
                let n = x.chars().zip(y.chars()).take_while(|(a, b)| a == b).count();
                println!(
                    "  identique : {} ({n} caractères sur {})",
                    x == y,
                    x.chars().count()
                );
            }
        }
    }
    Ok(())
}
