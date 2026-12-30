//! Journal technique : ce qui s'est passé juste avant une panne.
//!
//! La fenêtre n'a pas de console : sans ce fichier, un arrêt brutal ne laisse aucune trace.
//! Il est écrit dans `journaux/embryon.log` du dossier d'Embryon, en clair : jamais de
//! message, de souvenir ni de page visitée ici (ils restent dans le coffre chiffré).

use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

/// Au-delà, le journal précédent est remplacé.
const TAILLE_MAX: u64 = 5 << 20;

/// Fichier du journal technique.
pub fn fichier(home: &Path) -> PathBuf {
    home.join("journaux").join("embryon.log")
}

fn ouvrir(home: &Path) -> std::io::Result<File> {
    let f = fichier(home);
    if let Some(d) = f.parent() {
        fs::create_dir_all(d)?;
    }
    if fs::metadata(&f).is_ok_and(|m| m.len() > TAILLE_MAX) {
        fs::rename(&f, f.with_extension("ancien.log"))?;
    }
    OpenOptions::new().create(true).append(true).open(f)
}

/// Commence le journal. Sans tampon : la dernière ligne est sur le disque avant une panne.
pub fn demarrer(home: &Path) {
    let Ok(f) = ouvrir(home) else { return };
    let r = tracing_subscriber::registry()
        .with(tracing_subscriber::EnvFilter::new("warn,embryon=info,embryon_llm=info,embryon_runtime=info,embryon_evolution=info,embryon_fenetre=info"))
        .with(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(Mutex::new(f)),
        )
        .with(crate::boite_noire::Alertes)
        .try_init();
    if r.is_err() {
        return;
    }
    embryon_llm::noter_arrets();
    let avant = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // Le lieu suffit ; le message pourrait citer une donnée de Jérémie.
        let lieu = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_default();
        if let Some(l) = info.location() {
            crate::boite_noire::panne(l.file(), l.line());
        }
        let fil = std::thread::current();
        tracing::error!("panne du fil « {} » en {lieu}", fil.name().unwrap_or("?"));
        avant(info);
    }));
    tracing::info!("démarrage d'Embryon {}", env!("CARGO_PKG_VERSION"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn journal_borne() {
        let d = std::env::temp_dir().join(format!("embryon-journal-{}", std::process::id()));
        drop(ouvrir(&d).unwrap());
        File::create(fichier(&d))
            .unwrap()
            .set_len(TAILLE_MAX + 1)
            .unwrap();
        assert_eq!(ouvrir(&d).unwrap().metadata().unwrap().len(), 0);
        assert!(fichier(&d).with_extension("ancien.log").is_file());
        let _ = fs::remove_dir_all(d);
    }
}
