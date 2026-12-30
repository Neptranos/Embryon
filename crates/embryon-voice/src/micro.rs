//! Capture du micro par défaut (cpal : WASAPI sous Windows).

use std::sync::mpsc::{channel, Receiver};

use anyhow::{anyhow, Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use crate::resample::{to_mono, Resampler};

/// Micro ouvert : reçoit des blocs mono à `sample_rate` Hz. Le flux s'arrête quand
/// la valeur est détruite.
pub struct Micro {
    _stream: cpal::Stream,
    /// Blocs d'échantillons mono f32.
    pub rx: Receiver<Vec<f32>>,
    /// Nom du micro.
    pub name: String,
}

/// Ouvre le micro par défaut, converti en mono à `sample_rate` Hz.
pub fn open(sample_rate: u32) -> Result<Micro> {
    let host = cpal::default_host();
    let device = host
        .default_input_device()
        .ok_or_else(|| anyhow!("aucun micro trouvé"))?;
    let name = device
        .description()
        .map(|d| d.name().to_owned())
        .unwrap_or_else(|_| "micro".into());
    let config = device.default_input_config().context("réglages du micro")?;
    let channels = config.channels() as usize;
    let mut resampler = Resampler::new(config.sample_rate(), sample_rate);
    let (tx, rx) = channel();
    let err = |e| tracing::warn!("micro : {e}");
    let stream = match config.sample_format() {
        cpal::SampleFormat::F32 => device.build_input_stream(
            config.into(),
            move |data: &[f32], _: &_| {
                let _ = tx.send(resampler.process(&to_mono(data, channels)));
            },
            err,
            None,
        ),
        cpal::SampleFormat::I16 => device.build_input_stream(
            config.into(),
            move |data: &[i16], _: &_| {
                let f: Vec<f32> = data.iter().map(|&s| s as f32 / 32768.0).collect();
                let _ = tx.send(resampler.process(&to_mono(&f, channels)));
            },
            err,
            None,
        ),
        other => return Err(anyhow!("format de micro non géré : {other:?}")),
    }
    .context("ouverture du micro")?;
    stream.play().context("démarrage du micro")?;
    Ok(Micro {
        _stream: stream,
        rx,
        name,
    })
}

/// Écoute ce que joue la sortie audio par défaut (« loopback » de WASAPI) : sa voix, la
/// musique du PC, une vidéo. Sert à ne pas prendre ces sons pour des sons de la pièce.
/// `voulue` : début du nom de l'appareil (comme `[voix] output_device`), sinon la sortie
/// par défaut. Mono à `sample_rate` Hz. Sous Linux (ALSA), une sortie ne s'écoute pas.
pub fn open_sortie(voulue: Option<&str>, sample_rate: u32) -> Result<Micro> {
    let host = cpal::default_host();
    let device = match voulue {
        Some(w) => {
            let w = w.to_lowercase();
            host.output_devices()?
                .find(|d| {
                    d.description()
                        .map(|x| x.name().to_lowercase().starts_with(&w))
                        .unwrap_or(false)
                })
                .ok_or_else(|| anyhow!("sortie audio « {w} » introuvable"))?
        }
        None => host
            .default_output_device()
            .ok_or_else(|| anyhow!("aucune sortie audio trouvée"))?,
    };
    let name = device
        .description()
        .map(|d| d.name().to_owned())
        .unwrap_or_else(|_| "sortie".into());
    let config = device
        .default_output_config()
        .context("réglages de la sortie audio")?;
    let channels = config.channels() as usize;
    let mut resampler = Resampler::new(config.sample_rate(), sample_rate);
    let (tx, rx) = channel();
    let err = |e| tracing::debug!("écoute de la sortie : {e}");
    let stream = match config.sample_format() {
        cpal::SampleFormat::F32 => device.build_input_stream(
            config.into(),
            move |data: &[f32], _: &_| {
                let _ = tx.send(resampler.process(&to_mono(data, channels)));
            },
            err,
            None,
        ),
        other => return Err(anyhow!("format de sortie non géré : {other:?}")),
    }
    .context("écoute de la sortie audio")?;
    stream
        .play()
        .context("démarrage de l'écoute de la sortie")?;
    Ok(Micro {
        _stream: stream,
        rx,
        name,
    })
}
