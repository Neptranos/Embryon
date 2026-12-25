//! `embryon langage` : les langages qu'Embryon a appris seule (voir, installer une
//! recette, essayer, exécuter un programme dans le bac à sable).

use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{bail, Result};
use embryon_core::Config;
use embryon_evolution::langages::{installes, LangageInstalle};
use embryon_runtime::apprentissage;
use embryon_runtime::evolution::dossier_langages;

#[derive(clap::Args)]
pub struct Args {
    /// Installer le langage décrit par cette recette (TOML). L'accord est demandé.
    #[arg(long)]
    installer: Option<PathBuf>,
    /// Accord donné d'avance (pour un essai automatique).
    #[arg(long)]
    oui: bool,
    /// Refaire les deux essais d'un langage installé.
    #[arg(long)]
    essayer: Option<String>,
    /// Exécuter un fichier avec un langage appris : `--executer <id> <fichier>`.
    #[arg(long, num_args = 2, value_names = ["ID", "FICHIER"])]
    executer: Option<Vec<String>>,
}

fn charger(cfg: &Config, id: &str) -> Result<LangageInstalle> {
    let b = cfg.home.join("bac-a-sable");
    LangageInstalle::charger(
        &dossier_langages(cfg).join(id),
        &b.join("travail"),
        Some(&b.join("cache")),
    )
}

pub fn run(cfg: &Config, args: Args) -> Result<()> {
    if let Some(f) = args.installer {
        let texte = std::fs::read_to_string(&f)?;
        let oui = args.oui;
        let b = apprentissage::installer(cfg, &texte, |titre, detail| {
            println!("{titre}\n\n{detail}\n");
            if oui {
                return true;
            }
            print!("Installer ? [o/N] ");
            let _ = std::io::stdout().flush();
            let mut r = String::new();
            let _ = std::io::stdin().read_line(&mut r);
            matches!(r.trim().to_lowercase().as_str(), "o" | "oui" | "y" | "yes")
        })?;
        print!("{}", b.journal);
        println!(
            "{} appris : essais réussis, {} exercices avec tests. Il rejoint les séances de la nuit \
             (expert code-{} dès assez de solutions vérifiées).",
            b.recette.nom, b.exercices, b.recette.id
        );
        return Ok(());
    }
    if let Some(id) = args.essayer {
        charger(cfg, &id)?.essayer()?;
        println!("{id} : essais réussis (le bac à sable juge juste).");
        return Ok(());
    }
    if let Some(v) = args.executer {
        let l = charger(cfg, &v[0])?;
        let s = l.lancer(&std::fs::read_to_string(&v[1])?, Duration::from_secs(20))?;
        print!("{}", s.sortie);
        eprint!("{}", s.erreurs);
        if !s.reussi {
            bail!("le programme a échoué");
        }
        return Ok(());
    }
    let v = installes(&dossier_langages(cfg));
    println!("Langages connus : Python, Rust (d'office)");
    if v.is_empty() {
        println!("Aucun langage appris pour l'instant.");
    }
    for r in v {
        println!("- {} ({}) : {} [{}]", r.nom, r.id, r.projet, r.licence);
    }
    Ok(())
}
