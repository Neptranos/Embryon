//! Reconnaissance des sons ambiants (musique, sonnette, chien, pluie…) :
//! modèle CED mini (Apache 2.0, entraîné sur AudioSet, 527 catégories) exécuté
//! hors ligne par sherpa-onnx, la brique qui fait déjà la voix. Installé par
//! `scripts/windows/sons.ps1` (~10 Mo).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use sherpa_onnx::{AudioTagging, AudioTaggingConfig};

/// Dossier du modèle sous le dossier d'Embryon.
pub const DOSSIER: &str = "modeles/sons/sherpa-onnx-ced-mini-audio-tagging-2024-04-19";

/// Fréquence attendue par le modèle.
pub const FREQUENCE: u32 = 16_000;

pub fn dossier(home: &Path) -> PathBuf {
    home.join(DOSSIER)
}

/// Charge le modèle (une fois par session).
fn modele(dossier: &Path) -> Result<&'static AudioTagging> {
    static M: OnceLock<Option<AudioTagging>> = OnceLock::new();
    let m = M.get_or_init(|| {
        let mut c = AudioTaggingConfig::default();
        c.model.ced = Some(
            dossier
                .join("model.int8.onnx")
                .to_string_lossy()
                .into_owned(),
        );
        c.model.num_threads = 2;
        c.labels = Some(
            dossier
                .join("class_labels_indices.csv")
                .to_string_lossy()
                .into_owned(),
        );
        c.top_k = 30;
        AudioTagging::create(&c)
    });
    m.as_ref().ok_or_else(|| {
        anyhow!(
            "modèle de reconnaissance des sons absent ou illisible ({}) : lance INSTALLER.cmd",
            dossier.display()
        )
    })
}

/// Sons reconnus dans un extrait mono 16 kHz, du plus probable au moins probable.
pub fn etiqueter(dossier: &Path, echantillons: &[f32]) -> Result<Vec<(String, f32)>> {
    if !dossier.join("model.int8.onnx").exists() {
        bail!("modèle de reconnaissance des sons absent : lance INSTALLER.cmd");
    }
    let m = modele(dossier)?;
    let flux = m.create_stream();
    flux.accept_waveform(FREQUENCE as i32, echantillons);
    Ok(m.compute(&flux, 8)
        .into_iter()
        .filter(|e| e.prob >= 0.05)
        .map(|e| (e.name, e.prob))
        .collect())
}

/// Profil d'un son : jusqu'à 30 catégories avec leur probabilité (au moins 2 %), de la plus
/// probable à la moins probable. Sert à l'écoute de l'ambiance.
pub fn profil(dossier: &Path, echantillons: &[f32]) -> Result<Vec<(String, f32)>> {
    if !dossier.join("model.int8.onnx").exists() {
        bail!("modèle de reconnaissance des sons absent : lance INSTALLER.cmd");
    }
    let m = modele(dossier)?;
    let flux = m.create_stream();
    flux.accept_waveform(FREQUENCE as i32, echantillons);
    Ok(m.compute(&flux, 30)
        .into_iter()
        .filter(|e| e.prob >= 0.02)
        .map(|e| (e.name, e.prob))
        .collect())
}

/// Écoute le micro pendant `duree` et renvoie les échantillons (mono 16 kHz).
pub fn enregistrer(duree: Duration) -> Result<Vec<f32>> {
    let micro = embryon_voice::micro::open(FREQUENCE)?;
    let fin = Instant::now() + duree;
    let mut v = Vec::with_capacity((FREQUENCE as f32 * duree.as_secs_f32()) as usize + 1024);
    while Instant::now() < fin {
        if let Ok(bloc) = micro.rx.recv_timeout(Duration::from_millis(200)) {
            v.extend(bloc);
        }
    }
    if v.is_empty() {
        bail!("le micro n'a rien renvoyé");
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    /// Essai réel si `EMBRYON_SONS` désigne le dossier du modèle (CI Windows, ou local).
    #[test]
    fn reconnait_les_extraits_du_modele() {
        let Ok(d) = std::env::var("EMBRYON_SONS") else {
            return;
        };
        let d = std::path::PathBuf::from(d);
        let mut lus = 0;
        for f in std::fs::read_dir(d.join("test_wavs")).unwrap().flatten() {
            let o = std::fs::read(f.path()).unwrap();
            // WAV PCM 16 bits mono 16 kHz : on saute jusqu'au bloc « data ».
            let i = o.windows(4).position(|w| w == b"data").unwrap() + 8;
            let s: Vec<f32> = o[i..]
                .chunks_exact(2)
                .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0)
                .collect();
            let e = super::etiqueter(&d, &s).unwrap();
            println!("{} : {e:?}", f.file_name().to_string_lossy());
            assert!(!e.is_empty());
            lus += 1;
        }
        assert!(lus > 0);
    }
}
