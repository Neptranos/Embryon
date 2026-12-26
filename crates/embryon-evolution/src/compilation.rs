//! Lancer un compilateur sur le PC sans lui donner plus que nécessaire : environnement
//! vidé (sauf l'indispensable), durée limitée, sorties lues au fil de l'eau, et aucune
//! fenêtre noire sous Windows.

use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

/// Durée maximale d'une compilation.
pub const LIMITE: Duration = Duration::from_secs(60);

/// Texte gardé d'une compilation (au-delà, la suite est lue mais jetée).
const TEXTE_MAX: usize = 256 << 10;

/// Variables sans lesquelles un programme Windows ne démarre pas.
const INDISPENSABLES: &[&str] = &["SystemRoot", "windir", "SystemDrive", "ComSpec"];

/// Vide l'environnement hérité de `c` (clés, jetons et chemins personnels n'ont rien à
/// faire dans une compilation), garde l'indispensable et `gardees`, et envoie les
/// fichiers temporaires dans `dossier`.
pub fn environnement_minimal(c: &mut Command, dossier: &Path, gardees: &[&str]) {
    c.env_clear();
    for k in INDISPENSABLES.iter().chain(gardees) {
        if let Some(v) = std::env::var_os(k) {
            c.env(k, v);
        }
    }
    for k in ["TEMP", "TMP", "TMPDIR"] {
        c.env(k, dossier);
    }
}

/// Lance `c` et attend sa fin, `limite` au plus. Rend son état (`None` : arrêté car trop
/// long) et ce qu'il a écrit.
pub fn lancer(mut c: Command, limite: Duration) -> Result<(Option<ExitStatus>, String)> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    let mut enfant = c
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("lancement de {}", c.get_program().to_string_lossy()))?;
    // Sorties lues pendant la compilation : sinon, au-delà de quelques Kio d'erreurs, le
    // compilateur attend qu'on les lise et semble bloqué.
    let texte = Arc::new(Mutex::new(Vec::<u8>::new()));
    let (fini, fins) = std::sync::mpsc::channel::<()>();
    for flux in [
        Box::new(enfant.stderr.take().expect("stderr")) as Box<dyn std::io::Read + Send>,
        Box::new(enfant.stdout.take().expect("stdout")),
    ] {
        let texte = Arc::clone(&texte);
        let fini = fini.clone();
        std::thread::spawn(move || {
            let mut flux = flux;
            let mut tampon = [0u8; 8192];
            while let Ok(n) = flux.read(&mut tampon) {
                if n == 0 {
                    break;
                }
                let mut t = texte.lock().expect("texte");
                let place = TEXTE_MAX.saturating_sub(t.len()).min(n);
                t.extend_from_slice(&tampon[..place]);
            }
            let _ = fini.send(());
        });
    }
    drop(fini);
    let debut = Instant::now();
    let statut = loop {
        if let Some(s) = enfant.try_wait()? {
            break Some(s);
        }
        if debut.elapsed() > limite {
            let _ = enfant.kill();
            let _ = enfant.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    // Un petit-fils encore vivant pourrait garder les tubes ouverts : attente bornée.
    for _ in 0..2 {
        if fins.recv_timeout(Duration::from_secs(2)).is_err() {
            break;
        }
    }
    let t = String::from_utf8_lossy(&texte.lock().expect("texte")).into_owned();
    Ok((statut, t))
}
