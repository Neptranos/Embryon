//! Micro et haut-parleurs (cpal : WASAPI sous Windows).
//!
//! - [`Microphone`] envoie des morceaux mono, à la fréquence du micro, sur un canal.
//! - [`Player`] joue des extraits à la suite et peut être coupé net (interruption).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use anyhow::{anyhow, Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, FromSample, SampleFormat, SizedSample, Stream, StreamConfig};

use crate::filtered::FilteredResampler as Resampler;
use crate::tts::Speech;

/// Noms des micros et sorties audio disponibles.
pub fn list_devices() -> Result<(Vec<String>, Vec<String>)> {
    let host = cpal::default_host();
    let names = |it: Box<dyn Iterator<Item = Device>>| -> Vec<String> {
        it.filter_map(|d| d.description().ok().map(|x| x.name().to_string()))
            .collect()
    };
    let inputs = names(Box::new(host.input_devices()?));
    let outputs = names(Box::new(host.output_devices()?));
    Ok((inputs, outputs))
}

fn pick(devices: impl Iterator<Item = Device>, wanted: &str) -> Option<Device> {
    let w = wanted.to_lowercase();
    devices.into_iter().find(|d| {
        d.description()
            .map(|x| x.name().to_lowercase().starts_with(&w))
            .unwrap_or(false)
    })
}

fn device_name(d: &Device) -> String {
    d.description()
        .map(|x| x.name().to_string())
        .unwrap_or_else(|_| "?".into())
}

/// Micro ouvert. Le flux s'arrête quand l'objet est détruit.
pub struct Microphone {
    _stream: Stream,
    pub sample_rate: u32,
    pub name: String,
}

impl Microphone {
    /// Ouvre le micro (`wanted` : début du nom, sinon le micro par défaut) et
    /// envoie des morceaux mono sur `tx`.
    pub fn open(wanted: Option<&str>, tx: Sender<Vec<f32>>) -> Result<Self> {
        let host = cpal::default_host();
        let device = match wanted {
            Some(w) => pick(host.input_devices()?, w)
                .ok_or_else(|| anyhow!("micro « {w} » introuvable"))?,
            None => host
                .default_input_device()
                .ok_or_else(|| anyhow!("aucun micro trouvé"))?,
        };
        let sc = device.default_input_config().context("réglages du micro")?;
        let format = sc.sample_format();
        let config: StreamConfig = sc.into();
        let channels = config.channels as usize;
        let stream = match format {
            SampleFormat::F32 => build_input::<f32>(&device, &config, channels, tx)?,
            SampleFormat::I16 => build_input::<i16>(&device, &config, channels, tx)?,
            SampleFormat::I32 => build_input::<i32>(&device, &config, channels, tx)?,
            SampleFormat::U16 => build_input::<u16>(&device, &config, channels, tx)?,
            f => return Err(anyhow!("format de micro non géré : {f}")),
        };
        stream.play()?;
        Ok(Self {
            _stream: stream,
            sample_rate: config.sample_rate,
            name: device_name(&device),
        })
    }
}

fn build_input<T>(
    device: &Device,
    config: &StreamConfig,
    channels: usize,
    tx: Sender<Vec<f32>>,
) -> Result<Stream>
where
    T: SizedSample + Send + 'static,
    f32: FromSample<T>,
{
    let stream = device.build_input_stream(
        *config,
        move |data: &[T], _: &cpal::InputCallbackInfo| {
            let mono: Vec<f32> = data
                .chunks(channels)
                .map(|f| f.iter().map(|s| s.to_sample::<f32>()).sum::<f32>() / channels as f32)
                .collect();
            let _ = tx.send(mono);
        },
        |e| tracing::warn!("micro : {e}"),
        None,
    )?;
    Ok(stream)
}

/// Niveau (efficace, 0 à 1) du son joué en ce moment, mis à jour à chaque bloc
/// envoyé à la carte son (~10 ms). Sert à l'avatar, qui bat au rythme de la voix.
static NIVEAU_SORTIE: AtomicU32 = AtomicU32::new(0);

/// Niveau du son que joue Embryon en ce moment (0 = silence).
pub fn niveau_sortie() -> f32 {
    f32::from_bits(NIVEAU_SORTIE.load(Ordering::Relaxed))
}

struct PlayerState {
    queue: VecDeque<f32>,
    /// Lecture suspendue : du silence sort, la file est gardée.
    suspendue: bool,
}

/// Lecteur audio : file d'attente d'extraits, coupure immédiate possible.
pub struct Player {
    _stream: Stream,
    state: Arc<Mutex<PlayerState>>,
    playing: Arc<AtomicBool>,
    sample_rate: u32,
    pub name: String,
}

impl Player {
    /// `tap` reçoit une copie mono de tout ce qui est joué (référence de
    /// l'annulation d'écho), à la fréquence de la sortie.
    pub fn open(wanted: Option<&str>, tap: Option<Sender<Vec<f32>>>) -> Result<Self> {
        let host = cpal::default_host();
        let device = match wanted {
            Some(w) => pick(host.output_devices()?, w)
                .ok_or_else(|| anyhow!("sortie audio « {w} » introuvable"))?,
            None => host
                .default_output_device()
                .ok_or_else(|| anyhow!("aucune sortie audio trouvée"))?,
        };
        let sc = device
            .default_output_config()
            .context("réglages de la sortie audio")?;
        let format = sc.sample_format();
        let config: StreamConfig = sc.into();
        let state = Arc::new(Mutex::new(PlayerState {
            queue: VecDeque::new(),
            suspendue: false,
        }));
        let playing = Arc::new(AtomicBool::new(false));
        let channels = config.channels as usize;
        let (s, p) = (state.clone(), playing.clone());
        let stream = match format {
            SampleFormat::F32 => build_output::<f32>(&device, &config, channels, s, p, tap)?,
            SampleFormat::I16 => build_output::<i16>(&device, &config, channels, s, p, tap)?,
            SampleFormat::I32 => build_output::<i32>(&device, &config, channels, s, p, tap)?,
            SampleFormat::U16 => build_output::<u16>(&device, &config, channels, s, p, tap)?,
            f => return Err(anyhow!("format de sortie non géré : {f}")),
        };
        stream.play()?;
        Ok(Self {
            _stream: stream,
            state,
            playing,
            sample_rate: config.sample_rate,
            name: device_name(&device),
        })
    }

    /// Ajoute un extrait à la file (rééchantillonné à la fréquence de la sortie).
    pub fn enqueue(&self, speech: &Speech) {
        let samples = if speech.sample_rate == self.sample_rate {
            speech.samples.clone()
        } else {
            Resampler::new(speech.sample_rate, self.sample_rate).process(&speech.samples, true)
        };
        self.control().enqueue(samples);
    }

    /// Coupe la parole immédiatement et vide la file.
    pub fn stop(&self) {
        self.control().stop();
    }

    /// Fréquence de la sortie.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Secondes de son encore à jouer.
    pub fn reste_s(&self) -> f32 {
        self.state.lock().unwrap().queue.len() as f32 / self.sample_rate.max(1) as f32
    }

    /// Vrai tant qu'il reste du son à jouer.
    pub fn is_playing(&self) -> bool {
        self.playing.load(Ordering::SeqCst)
    }

    /// Commande d'arrêt utilisable depuis un autre fil.
    pub fn control(&self) -> PlayerControl {
        PlayerControl {
            state: self.state.clone(),
            playing: self.playing.clone(),
        }
    }

    /// Indicateur partagé « en train de parler ».
    pub fn playing_flag(&self) -> Arc<AtomicBool> {
        self.playing.clone()
    }

    /// Attend la fin de la lecture.
    pub fn wait(&self) {
        while self.is_playing() {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}

/// Arrêt du lecteur depuis un autre fil.
#[derive(Clone)]
pub struct PlayerControl {
    state: Arc<Mutex<PlayerState>>,
    playing: Arc<AtomicBool>,
}

impl PlayerControl {
    /// Ajoute du son déjà à la fréquence de la sortie.
    pub fn enqueue(&self, samples: Vec<f32>) {
        if samples.is_empty() {
            return;
        }
        let mut st = self.state.lock().unwrap();
        st.queue.extend(samples);
        self.playing.store(true, Ordering::SeqCst);
    }

    pub fn stop(&self) {
        let mut st = self.state.lock().unwrap();
        st.queue.clear();
        st.suspendue = false;
        self.playing.store(false, Ordering::SeqCst);
        NIVEAU_SORTIE.store(0, Ordering::Relaxed);
    }

    /// Suspend la lecture (silence immédiat), ou la reprend où elle en était.
    pub fn suspendre(&self, oui: bool) {
        self.state.lock().unwrap().suspendue = oui;
    }

    /// Vrai tant qu'il reste du son à jouer, même suspendu.
    pub fn is_playing(&self) -> bool {
        self.playing.load(Ordering::SeqCst)
    }
}

fn build_output<T>(
    device: &Device,
    config: &StreamConfig,
    channels: usize,
    state: Arc<Mutex<PlayerState>>,
    playing: Arc<AtomicBool>,
    tap: Option<Sender<Vec<f32>>>,
) -> Result<Stream>
where
    T: SizedSample + FromSample<f32> + Send + 'static,
{
    let stream = device.build_output_stream(
        *config,
        move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
            let mut st = state.lock().unwrap();
            let mut copy = Vec::with_capacity(data.len() / channels);
            for frame in data.chunks_mut(channels) {
                let v = if st.suspendue {
                    0.0
                } else {
                    st.queue.pop_front().unwrap_or(0.0)
                };
                copy.push(v);
                for s in frame.iter_mut() {
                    *s = T::from_sample(v);
                }
            }
            let n = copy.len().max(1) as f32;
            let rms = (copy.iter().map(|v| v * v).sum::<f32>() / n)
                .sqrt()
                .min(1.0);
            NIVEAU_SORTIE.store(rms.to_bits(), Ordering::Relaxed);
            if let Some(t) = &tap {
                let _ = t.send(copy);
            }
            if st.queue.is_empty() {
                playing.store(false, Ordering::SeqCst);
            }
        },
        |e| tracing::warn!("sortie audio : {e}"),
        None,
    )?;
    Ok(stream)
}
