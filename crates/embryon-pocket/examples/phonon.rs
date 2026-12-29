//! Essai de Phonon : `cargo run --release -p embryon-pocket --example phonon -- <dossier> <langue>
//! <voix.safetensors> "texte" sortie.wav`.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let t0 = Instant::now();
    let p = embryon_pocket::phonon::Phonon::load(
        &PathBuf::from(&a[1]),
        &a[2],
        &[("voix".into(), PathBuf::from(&a[3]))],
        "voix",
        true,
        None,
    )?;
    println!("chargé en {:.2} s", t0.elapsed().as_secs_f32());
    let t0 = Instant::now();
    let mut first = None;
    let mut tout = Vec::new();
    p.speak_stream(&a[4], None, &AtomicBool::new(false), &mut |c: &[f32]| {
        first.get_or_insert(t0.elapsed().as_secs_f32());
        tout.extend_from_slice(c);
        Ok(())
    })?;
    let dur = tout.len() as f32 / p.sample_rate() as f32;
    println!(
        "premier son {:.2} s, {dur:.1} s de voix en {:.2} s",
        first.unwrap_or(0.0),
        t0.elapsed().as_secs_f32()
    );
    let pcm: Vec<i16> = tout
        .iter()
        .map(|x| (x.clamp(-1.0, 1.0) * 32767.0) as i16)
        .collect();
    let mut w = Vec::new();
    let sr = p.sample_rate();
    let d = (pcm.len() * 2) as u32;
    for (b, v) in [(b"RIFF", 36 + d), (b"WAVE", 0)] {
        w.extend_from_slice(b);
        if v > 0 {
            w.extend_from_slice(&v.to_le_bytes());
        }
    }
    w.extend_from_slice(b"fmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&[1, 0, 1, 0]);
    w.extend_from_slice(&sr.to_le_bytes());
    w.extend_from_slice(&(sr * 2).to_le_bytes());
    w.extend_from_slice(&[2, 0, 16, 0]);
    w.extend_from_slice(b"data");
    w.extend_from_slice(&d.to_le_bytes());
    for s in pcm {
        w.extend_from_slice(&s.to_le_bytes());
    }
    std::fs::write(&a[5], w)?;
    Ok(())
}
