//! Le lecteur de musique ou de vidéo, quel qu'il soit, par les commandes multimédias de Windows
//! (celles des touches lecture et pause d'un clavier) : l'application peut rester cachée.

use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use windows::core::RuntimeType;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Gestion,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Etat,
};
use windows_future::{AsyncStatus, IAsyncOperation};

use crate::mains::{Commande, Lecteur};

/// Attend une opération de Windows, 2 s au plus.
fn attendre<T: RuntimeType + 'static>(op: IAsyncOperation<T>) -> Result<T> {
    let t0 = Instant::now();
    while op.Status()? == AsyncStatus::Started {
        if t0.elapsed() > Duration::from_secs(2) {
            let _ = op.Cancel();
            bail!("Windows n'a pas répondu");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(op.GetResults()?)
}

fn sessions() -> Result<Vec<Session>> {
    let v = attendre(Gestion::RequestAsync()?)?.GetSessions()?;
    Ok((0..v.Size()?).filter_map(|i| v.GetAt(i).ok()).collect())
}

pub fn lister() -> Result<Vec<Lecteur>> {
    Ok(sessions()?
        .iter()
        .filter_map(|s| {
            let titre = s
                .TryGetMediaPropertiesAsync()
                .ok()
                .and_then(|o| attendre(o).ok())
                .map(|p| {
                    let t = p.Title().unwrap_or_default().to_string();
                    match p.Artist().unwrap_or_default().to_string() {
                        a if a.is_empty() => t,
                        a => format!("{t} — {a}"),
                    }
                })
                .unwrap_or_default();
            let etat = s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus());
            Some(Lecteur {
                id: s.SourceAppUserModelId().ok()?.to_string(),
                titre,
                joue: etat.is_ok_and(|e| e == Etat::Playing),
            })
        })
        .collect())
}

pub fn commander(id: &str, c: Commande) -> Result<bool> {
    let s = sessions()?
        .into_iter()
        .find(|s| s.SourceAppUserModelId().is_ok_and(|x| x == id))
        .ok_or_else(|| anyhow!("ce lecteur s'est fermé"))?;
    attendre(match c {
        Commande::Lecture => s.TryPlayAsync()?,
        Commande::Pause => s.TryPauseAsync()?,
        Commande::Suivant => s.TrySkipNextAsync()?,
        Commande::Precedent => s.TrySkipPreviousAsync()?,
    })
}
