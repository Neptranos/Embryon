//! Lecture d'une image sur le processeur : `image <modèle> <mmproj> <image>`.
use std::time::Instant;

use embryon_llm::{Engine, ImageInput, LoadOptions, SessionOptions};

fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let e = Engine::new(false)?;
    let m = e.load(
        a[1].as_ref(),
        &LoadOptions {
            n_gpu_layers: 0,
            ..LoadOptions::default()
        },
    )?;
    let mut s = m.chat(&SessionOptions::default(), "", 0.0)?;
    let t = Instant::now();
    let mut v = m.vision(a[2].as_ref())?;
    println!("chargement : {:.1} s", t.elapsed().as_secs_f64());
    for _ in 0..2 {
        s.reset();
        let t = Instant::now();
        let mut premier = None;
        let (r, st) = s.ask_with_images(
            &mut v,
            &[ImageInput::Path(a[3].as_ref())],
            "Quels textes et quels boutons lis-tu dans cette image ?",
            120,
            |_| {
                premier.get_or_insert_with(|| t.elapsed().as_secs_f64());
            },
        )?;
        println!(
            "premier mot : {:.1} s, {} tokens lus\n{r}",
            premier.unwrap_or(0.0),
            st.prompt_tokens
        );
    }
    Ok(())
}
