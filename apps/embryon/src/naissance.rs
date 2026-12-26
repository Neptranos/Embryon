//! `embryon naissance` : où elle en est, vies mises de côté, retour à l'une d'elles. La
//! naissance elle-même se demande dans la fenêtre, avec Jérémie.

use anyhow::{bail, Result};
use embryon_core::Config;
use embryon_memory::Vault;
use embryon_naissance::{self as naissance, vies, Phase};

use crate::coffre;

#[derive(clap::Args)]
pub struct Args {
    /// Revenir à une vie mise de côté (son nom). La vie actuelle est mise de côté à son tour.
    /// Ferme d'abord la fenêtre d'Embryon.
    #[arg(long, value_name = "NOM")]
    reprendre: Option<String>,
}

pub fn run(cfg: &Config, args: Args) -> Result<()> {
    let vies = vies::lister(cfg);
    let nom = |p: &std::path::Path| {
        p.file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    if let Some(voulue) = &args.reprendre {
        let Some(vie) = vies.iter().find(|p| nom(p) == *voulue) else {
            bail!("vie « {voulue} » introuvable (liste : embryon naissance)");
        };
        if Vault::exists(&cfg.vault_dir()) {
            let (v, m) = coffre::unlock(cfg)?;
            let actuelle = vies::mettre_de_cote(cfg, v, m)?;
            println!("Vie actuelle gardée dans {}.", actuelle.dossier.display());
            if let Some(e) = actuelle.copie_manquante {
                eprintln!("Attention : sa deuxième copie n'est pas faite ({e}).");
            }
            if let Err(e) = vies::reprendre(cfg, vie) {
                // Ne pas laisser Embryon sans aucune vie.
                vies::reprendre(cfg, &actuelle.dossier)?;
                return Err(e);
            }
        } else {
            vies::reprendre(cfg, vie)?;
        }
        println!("Embryon a repris sa vie du {voulue}, avec le mot de passe et le code de secours d'alors.");
        return Ok(());
    }
    println!("{} vie(s) mise(s) de côté", vies.len());
    for v in &vies {
        println!("- {}", nom(v));
    }
    if !Vault::exists(&cfg.vault_dir()) {
        println!("Aucun coffre : elle naîtra au premier lancement de la fenêtre.");
        return Ok(());
    }
    let (_v, m) = coffre::unlock(cfg)?;
    match naissance::etat(&m)? {
        None => println!("Ce coffre date d'avant les naissances."),
        Some(n) => {
            println!(
                "{}",
                match n.phase {
                    Phase::ANaitre => "Elle attend son premier réveil.",
                    Phase::Decouvre => "Elle est en train de naître.",
                    Phase::Nee => "Elle est née.",
                }
            );
            if let Some(a) = naissance::age(&m, naissance::maintenant()) {
                println!("Âge : {a}. Découvertes : {}.", n.decouvertes.len());
            }
        }
    }
    Ok(())
}
