//! Mesure : chargement des listes et vitesse du bloqueur.
//! `cargo run --release -p embryon-browser --example shields_bench -- <dossier des listes>`
fn main() {
    let dir = std::env::args().nth(1).expect("dossier des listes");
    let t0 = std::time::Instant::now();
    let s = embryon_browser::Shields::load_dir(std::path::Path::new(&dir))
        .unwrap()
        .expect("aucune liste");
    println!("{} règles chargées en {:?}", s.regles(), t0.elapsed());
    let urls = [
        ("https://www.googletagmanager.com/gtm.js?id=X", "Script"),
        (
            "https://securepubads.g.doubleclick.net/tag/js/gpt.js",
            "Script",
        ),
        (
            "https://fr.wikipedia.org/static/images/icons/wikipedia.png",
            "Image",
        ),
        ("https://www.google-analytics.com/analytics.js", "Script"),
        (
            "https://cdn.jsdelivr.net/npm/vue@3/dist/vue.global.js",
            "Script",
        ),
    ];
    let t1 = std::time::Instant::now();
    for _ in 0..1000 {
        for (u, t) in urls {
            s.bloquer(u, "https://www.lemonde.fr/", t);
        }
    }
    println!("{:?} par requête", t1.elapsed() / 5000);
    for (u, t) in urls {
        println!(
            "{} {u}",
            if s.bloquer(u, "https://www.lemonde.fr/", t) {
                "BLOQUÉ "
            } else {
                "permis "
            }
        );
    }
    // Contrôle minimal (utilisé par la CI avec les vraies listes).
    assert!(
        s.bloquer(urls[0].0, "https://www.lemonde.fr/", urls[0].1),
        "GTM devrait être bloqué"
    );
    assert!(
        !s.bloquer(urls[2].0, "https://www.lemonde.fr/", urls[2].1),
        "Wikipédia devrait passer"
    );
    assert!(s.regles() > 50_000, "trop peu de règles");
}
