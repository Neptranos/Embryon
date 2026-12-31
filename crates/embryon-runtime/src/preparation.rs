//! Ce que le modèle a lu en premier (invite et outils), gardé d'un lancement à l'autre : le
//! relire prend 10 à 17 s, le remettre moins d'une seconde.
//!
//! Le fichier est scellé par le coffre : l'invite contient la charte, et llama.cpp ne doit
//! relire que ce qu'Embryon a écrit. Il vit dans le dossier du coffre et part avec lui.

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result};
use embryon_llm::ChatSession;
use embryon_memory::Memory;

/// Au-delà, le lire sur le disque ne ferait plus gagner grand-chose.
const TAILLE_MAX: usize = 600 << 20;

/// Le programme et le modèle exacts : un autre des deux peut ranger ses octets autrement.
fn empreinte(modele: &Path) -> Option<Vec<u8>> {
    let fiche = |p: &Path| {
        let m = p.metadata().ok()?;
        let t = m.modified().ok()?;
        let s = t.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
        Some(format!("{}|{}|{s}", p.display(), m.len()))
    };
    let programme = fiche(&std::env::current_exe().ok()?)?;
    Some(format!("{programme}|{}\0", fiche(modele)?).into_bytes())
}

fn fichier(coffre: &Path) -> PathBuf {
    coffre.join("preparation.scelle")
}

fn reprendre(
    session: &mut ChatSession<'_>,
    memory: &Memory,
    coffre: &Path,
    modele: &Path,
) -> Result<bool> {
    let f = fichier(coffre);
    if !f.is_file() {
        return Ok(false);
    }
    let clair = memory.sceau()?.dechiffrer(&std::fs::read(&f)?)?;
    let attendue = empreinte(modele).context("programme ou modèle illisible")?;
    Ok(clair
        .strip_prefix(&attendue[..])
        .is_some_and(|t| session.rendre_tete(t)))
}

/// Prépare la première réponse, avec ce qui a été gardé la dernière fois si rien n'a changé.
/// `prevenir` est appelé avant une longue lecture.
pub fn ouvrir(
    session: &mut ChatSession<'_>,
    memory: &Memory,
    coffre: &Path,
    modele: &Path,
    prevenir: &dyn Fn(),
) -> Result<()> {
    let debut = Instant::now();
    let reprise = reprendre(session, memory, coffre, modele).unwrap_or_else(|e| {
        tracing::info!("préparation gardée inutilisable : {e:#}");
        false
    });
    if reprise && session.tete_prete() {
        tracing::info!("contexte de départ : déjà préparé");
    } else {
        tracing::info!("contexte de départ : à lire");
        prevenir();
    }
    session.prechauffer()?;
    tracing::info!(
        "contexte de départ : {} tokens en {:.1} s",
        session.ctx_used(),
        debut.elapsed().as_secs_f64()
    );
    if reprise {
        let debut = Instant::now();
        session.echauffer()?;
        tracing::info!(
            "première réponse préparée en {:.1} s",
            debut.elapsed().as_secs_f64()
        );
    }
    Ok(())
}

/// Garde la préparation si elle vient d'être lue, sans faire attendre.
pub fn garder(session: &mut ChatSession<'_>, memory: &Memory, coffre: &Path, modele: &Path) {
    let Some(tete) = session.tete_a_garder().filter(|t| t.len() <= TAILLE_MAX) else {
        return;
    };
    let (Some(e), Ok(sceau)) = (empreinte(modele), memory.sceau()) else {
        return;
    };
    let f = fichier(coffre);
    std::thread::spawn(move || {
        let ecrire = || -> Result<usize> {
            let mut clair = e;
            clair.extend_from_slice(&tete);
            let scelle = sceau.chiffrer(&clair)?;
            let tmp = f.with_extension("part");
            std::fs::write(&tmp, &scelle)?;
            std::fs::rename(&tmp, &f)?;
            Ok(scelle.len())
        };
        match ecrire() {
            Ok(n) => tracing::info!("préparation gardée : {} Mo", n >> 20),
            Err(e) => tracing::warn!("préparation non gardée : {e:#}"),
        }
    });
}
