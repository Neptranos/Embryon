//! Mesure : `cargo run --release -p embryon-pocket --example mesure -- <dossier> <int8 0|1> "texte" [sortie.wav]`.
//! `TEMP_TTS` change la température, `POCKET_TTS_SEED` le tirage.
//! Le dossier contient model.safetensors, tokenizer.json et estelle.safetensors.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let dir = PathBuf::from(&a[1]);
    let files = embryon_pocket::PocketFiles {
        language: std::env::var("LANGUE").unwrap_or("french".into()),
        model: dir.join("model.safetensors"),
        tokenizer: dir.join("tokenizer.json"),
        voice: dir.join("estelle.safetensors"),
    };
    let t0 = Instant::now();
    let p = embryon_pocket::Pocket::load(
        &files,
        a[2] == "1",
        4,
        std::env::var("TEMP_TTS").ok().and_then(|t| t.parse().ok()),
    )?;
    println!("chargé en {:.2} s", t0.elapsed().as_secs_f32());
    let t0 = Instant::now();
    let mut first = None;
    let mut n = 0usize;
    let mut tout: Vec<f32> = Vec::new();
    p.speak_stream(&a[3], &AtomicBool::new(false), &mut |c: &[f32]| {
        first.get_or_insert(t0.elapsed().as_secs_f32());
        n += c.len();
        tout.extend_from_slice(c);
        Ok(())
    })?;
    if let Some(f) = a.get(4) {
        let sr = p.sample_rate();
        let mut w = Vec::with_capacity(44 + tout.len() * 2);
        let d = (tout.len() * 2) as u32;
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36 + d).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&[1, 0, 1, 0]);
        w.extend_from_slice(&sr.to_le_bytes());
        w.extend_from_slice(&(sr * 2).to_le_bytes());
        w.extend_from_slice(&[2, 0, 16, 0]);
        w.extend_from_slice(b"data");
        w.extend_from_slice(&d.to_le_bytes());
        for x in &tout {
            w.extend_from_slice(&((x.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
        }
        std::fs::write(f, w)?;
    }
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
