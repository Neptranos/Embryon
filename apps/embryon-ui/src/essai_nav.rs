//! Essai du vrai navigateur de la fenêtre (onglet WebView2 piloté en DevTools), sans
//! coffre ni modèle : `EMBRYON_ESSAI_NAVIGATEUR=1 embryon-fenetre`. Ouvre l'onglet,
//! cherche, lit, ouvre une page, mesure chaque étape, écrit le compte rendu dans
//! `journaux/essai-navigateur.txt` et ferme la fenêtre (code 0 si tout a marché).
//! Sert en CI Windows et sur le PC de Jérémie pour reproduire un blocage.

use std::sync::Arc;
use std::time::{Duration, Instant};

use tauri::AppHandle;

use crate::outils::NavHolder;

pub fn demande() -> bool {
    std::env::var_os("EMBRYON_ESSAI_NAVIGATEUR").is_some()
}

pub fn lancer(nav: Arc<NavHolder>, app: AppHandle, home: std::path::PathBuf) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(3));
        let mut lignes = Vec::new();
        let mut ok = true;
        let mut etape = |nom: &str, r: anyhow::Result<String>, t: Instant| {
            let ms = t.elapsed().as_millis();
            let l = match r {
                Ok(d) => format!("OK    {nom} en {ms} ms : {d}"),
                Err(e) => {
                    ok = false;
                    format!("ÉCHEC {nom} en {ms} ms : {e:#}")
                }
            };
            println!("{l}");
            lignes.push(l);
        };
        let t = Instant::now();
        let n = nav.get();
        let n = match n {
            Ok(n) => {
                etape("ouverture de l'onglet", Ok("DevTools connecté".into()), t);
                Some(n)
            }
            Err(e) => {
                etape("ouverture de l'onglet", Err(e), t);
                None
            }
        };
        if let Some(n) = n {
            let t = Instant::now();
            etape(
                "recherche « langage Rust »",
                n.chercher_partout("langage Rust")
                    .map(|(p, obstacles)| format!("« {} » ; obstacles : {obstacles:?}", p.titre)),
                t,
            );
            // L'onglet doit être visible par Jérémie, à la taille du panneau. La page ne le
            // montre que si l'écran de discussion est affiché (pas pendant le chargement du
            // modèle ni devant le verrou) : l'attendre, et dire laquelle des deux manque.
            use tauri::Manager;
            let t = Instant::now();
            while !nav.place().visible && t.elapsed() < Duration::from_secs(120) {
                std::thread::sleep(Duration::from_millis(200));
            }
            let p = nav.place();
            etape(
                "place donnée par la page",
                if p.visible {
                    Ok(format!(
                        "{:.0} × {:.0} en ({:.0}, {:.0})",
                        p.largeur, p.hauteur, p.x, p.y
                    ))
                } else {
                    Err(anyhow::anyhow!(
                        "la page n'a pas montré le panneau en 120 s ({:.0} × {:.0}) : écran de discussion pas affiché ?",
                        p.largeur,
                        p.hauteur
                    ))
                },
                t,
            );
            std::thread::sleep(Duration::from_millis(300));
            let taille = app
                .get_webview(crate::outils::ONGLET)
                .ok_or_else(|| anyhow::anyhow!("onglet introuvable"))
                .and_then(|w| Ok((w.size()?, w.position()?)))
                .and_then(|(s, p)| {
                    let d = format!("{} × {} pixels en ({}, {})", s.width, s.height, p.x, p.y);
                    if s.width < 100 || s.height < 100 {
                        anyhow::bail!("onglet trop petit : {d}");
                    }
                    Ok(d)
                });
            etape("taille de l'onglet", taille, Instant::now());
            let t = Instant::now();
            etape(
                "lecture des résultats",
                n.lire(1)
                    .map(|p| format!("« {} », {} caractères", p.titre, p.texte.chars().count())),
                t,
            );
            let t = Instant::now();
            etape(
                "ouverture d'une page",
                n.naviguer("https://fr.wikipedia.org/wiki/Rust_(langage)"),
                t,
            );
            let t = Instant::now();
            etape(
                "lecture de la page",
                n.lire(1)
                    .map(|p| format!("« {} », {} caractères", p.titre, p.texte.chars().count())),
                t,
            );
        }
        let f = home.join("journaux").join("essai-navigateur.txt");
        let _ = std::fs::create_dir_all(f.parent().unwrap_or(&home));
        let _ = std::fs::write(&f, lignes.join("\n") + "\n");
        println!("{} ({})", if ok { "RÉUSSI" } else { "ÉCHOUÉ" }, f.display());
        app.exit(if ok { 0 } else { 1 });
    });
}
