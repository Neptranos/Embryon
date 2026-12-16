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
