//! Montre ce que la voix dira : `echo "texte" | cargo run -p embryon-voice --no-default-features --example nettoyer`.

fn main() {
    for l in std::io::stdin().lines() {
        let l = l.unwrap();
        println!("{l}\n  ⇒ {}", embryon_voice::text::clean_for_speech(&l));
    }
}
