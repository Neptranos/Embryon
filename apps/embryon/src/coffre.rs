//! Ouverture du coffre : création au premier lancement, puis mot de passe.

use std::path::Path;

use anyhow::{bail, Result};
use embryon_core::Config;
use embryon_memory::{sauvegarde, KdfParams, Memory, UnlockError, Vault};

/// Variable d'environnement lue à la place de la saisie (tests automatiques uniquement).
const ENV_PASSWORD: &str = "EMBRYON_MOT_DE_PASSE";

fn read_secret(prompt: &str) -> Result<String> {
    if let Ok(p) = std::env::var(ENV_PASSWORD) {
        return Ok(p);
    }
    Ok(rpassword::prompt_password(prompt)?)
}

/// Ouvre le coffre et sa mémoire. Le crée (avec la charte par défaut) s'il n'existe pas.
pub fn unlock(cfg: &Config) -> Result<(Vault, Memory)> {
    let dir = cfg.vault_dir();
    if !Vault::exists(&dir) {
        return create(cfg);
    }
    for attempt in 1..=3 {
        let pw = read_secret("Mot de passe d'Embryon : ")?;
        match Vault::open(&dir, &pw) {
            Ok(v) => {
                let m = Memory::open(&v)?;
                // Une copie par jour d'utilisation ; un échec n'empêche pas de continuer.
                if let Err(e) =
                    m.sauvegarder_et_copier(&dir, cfg.memory.copie_sauvegardes.as_deref())
                {
                    eprintln!("Attention : sauvegarde du coffre ({e:#}).");
                }
                return Ok((v, m));
            }
            Err(UnlockError::WrongSecret)
                if attempt < 3 && std::env::var(ENV_PASSWORD).is_err() =>
            {
                eprintln!("Mot de passe incorrect.");
            }
            Err(UnlockError::WrongSecret) => {
                bail!("mot de passe incorrect. Mot de passe oublié : embryon coffre --secours")
            }
            Err(e) => return Err(e.into()),
        }
    }
    unreachable!()
}

fn create(cfg: &Config) -> Result<(Vault, Memory)> {
    let dir = cfg.vault_dir();
    eprintln!(
        "Premier lancement : création du coffre chiffré d'Embryon dans {}.",
        dir.display()
    );
    eprintln!(
        "Il protège sa mémoire et ta charte. Choisis un mot de passe (8 caractères minimum)."
    );
    let pw = loop {
        let a = read_secret("Nouveau mot de passe : ")?;
        if std::env::var(ENV_PASSWORD).is_ok() {
            break a;
        }
        let b = read_secret("Confirme-le : ")?;
        if a != b {
            eprintln!("Les deux saisies diffèrent, recommence.");
            continue;
        }
        if a.chars().count() < 8 {
            eprintln!("Trop court (8 caractères minimum).");
            continue;
        }
        break a;
    };
    let (vault, recovery) = Vault::create(&dir, &pw, KdfParams::default())?;
    let memory = Memory::open(&vault)?;
    memory.set_meta("charte", embryon_core::DEFAULT_CHARTER)?;

    eprintln!();
    eprintln!("╔══════════════════════════════════════════════════════════════╗");
    eprintln!("║  CODE DE SECOURS (à noter sur papier, il ne sera plus affiché) ║");
    eprintln!("║                                                              ║");
    eprintln!("║      {recovery:<54}  ║");
    eprintln!("║                                                              ║");
    eprintln!("║  Sans lui, un mot de passe oublié rend la mémoire illisible. ║");
    eprintln!("╚══════════════════════════════════════════════════════════════╝");
    eprintln!();
    Ok((vault, memory))
}

/// `embryon coffre` : changer le mot de passe, ou le réinitialiser avec le code de secours ;
/// sauvegarder et restaurer.
#[derive(clap::Args)]
pub struct Args {
    /// Utiliser le code de secours (mot de passe oublié).
    #[arg(long)]
    secours: bool,
    /// Faire une sauvegarde maintenant (sinon : une par jour d'utilisation).
    #[arg(long, conflicts_with_all = ["sauvegardes", "restaurer"])]
    sauvegarder: bool,
    /// Lister les sauvegardes.
    #[arg(long, conflicts_with = "restaurer")]
    sauvegardes: bool,
    /// Remettre une sauvegarde en place (son nom, ou « derniere »). Le coffre actuel est
    /// gardé sous un autre nom. Ferme d'abord la fenêtre d'Embryon.
    #[arg(long, value_name = "NOM")]
    restaurer: Option<String>,
    /// Chercher les sauvegardes dans ce dossier (par exemple la copie `S:\My files\Embryon`)
    /// au lieu de celui d'Embryon.
    #[arg(long, value_name = "DOSSIER")]
    depuis: Option<std::path::PathBuf>,
}

fn nom(p: &std::path::Path) -> String {
    p.file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn restaurer(cfg: &Config, dossier: &Path, voulue: &str, secours: bool) -> Result<()> {
    let coffre = cfg.vault_dir();
    let toutes = sauvegarde::lister(dossier);
    let choix = if voulue == "derniere" {
        toutes.last()
    } else {
        toutes.iter().find(|p| nom(p) == voulue)
    };
    let Some(s) = choix else {
        bail!("sauvegarde « {voulue} » introuvable (liste : embryon coffre --sauvegardes)");
    };
    eprintln!("Sauvegarde du {}.", nom(s));
    let ancien = sauvegarde::restaurer(s, &coffre, |d| {
        Ok(if secours {
            Vault::open_with_recovery(d, &read_secret("Code de secours : ")?)?
        } else {
            Vault::open(
                d,
                &read_secret("Mot de passe (celui du jour de la sauvegarde) : ")?,
            )?
        })
    })?;
    println!("Sauvegarde remise en place.");
    if let Some(a) = ancien {
        println!("L'ancien coffre est gardé dans {}.", a.display());
    }
    Ok(())
}

pub fn run(cfg: &Config, args: Args) -> Result<()> {
    let dir = cfg.vault_dir();
    let d = args
        .depuis
        .clone()
        .unwrap_or_else(|| sauvegarde::dossier(&dir));
    if args.sauvegardes {
        let l = sauvegarde::lister(&d);
        println!("{} sauvegarde(s) dans {}", l.len(), d.display());
        for s in l {
            println!("- {}", nom(&s));
        }
        return Ok(());
    }
    if let Some(n) = &args.restaurer {
        return restaurer(cfg, &d, n, args.secours);
    }
    if !Vault::exists(&dir) {
        bail!("aucun coffre : il sera créé au premier « embryon chat »");
    }
    let mut vault = if args.secours {
        let code = read_secret("Code de secours : ")?;
        Vault::open_with_recovery(&dir, &code)?
    } else {
        let pw = read_secret("Mot de passe actuel : ")?;
        Vault::open(&dir, &pw)?
    };
    if args.sauvegarder {
        let s = Memory::open(&vault)?.sauvegarder(&dir)?;
        println!("Sauvegarde vérifiée : {}", s.display());
        if let Some(copie) = &cfg.memory.copie_sauvegardes {
            match sauvegarde::copier_maintenant(&dir, copie)? {
                Some(c) => println!("Copiée dans {}", c.display()),
                None => println!("Une copie récente existe déjà dans {}", copie.display()),
            }
        }
        return Ok(());
    }
    let a = rpassword::prompt_password("Nouveau mot de passe : ")?;
    let b = rpassword::prompt_password("Confirme-le : ")?;
    if a != b {
        bail!("les deux saisies diffèrent");
    }
    vault.change_password(&a, KdfParams::default())?;
    eprintln!("Mot de passe changé. Le code de secours reste le même.");
    eprintln!("Les sauvegardes déjà faites gardent l'ancien mot de passe.");
    Ok(())
}
