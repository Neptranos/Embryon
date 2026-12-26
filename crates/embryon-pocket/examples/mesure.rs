//! Mesure : `cargo run --release -p embryon-pocket --example mesure -- <dossier> <int8 0|1> "texte"`.
//! Le dossier contient model.safetensors, tokenizer.json et estelle.safetensors.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let dir = PathBuf::from(&a[1]);
    let files = embryon_pocket::PocketFiles {
        language: "french".into(),
        model: dir.join("model.safetensors"),
        tokenizer: dir.join("tokenizer.json"),
        voice: dir.join("estelle.safetensors"),
    };
    let t0 = Instant::now();
    let p = embryon_pocket::Pocket::load(&files, a[2] == "1", 4, None)?;
    println!("chargé en {:.2} s", t0.elapsed().as_secs_f32());
    let t0 = Instant::now();
    let mut first = None;
    let mut n = 0usize;
    p.speak_stream(&a[3], &AtomicBool::new(false), &mut |c: &[f32]| {
        first.get_or_insert(t0.elapsed().as_secs_f32());
        n += c.len();
        Ok(())
    })?;
    let dur = n as f32 / p.sample_rate() as f32;
    println!(
        "premier son {:.2} s, {:.1} s de voix en {:.2} s ({:.2} s/s)",
        first.unwrap_or(0.0),
        dur,
        t0.elapsed().as_secs_f32(),
        t0.elapsed().as_secs_f32() / dur
    );
    Ok(())
}
