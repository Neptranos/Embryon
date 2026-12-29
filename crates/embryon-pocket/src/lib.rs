//! Synthèse vocale Pocket TTS de Kyutai, sur le processeur, sans Python ni réseau.
//!
//! Les modules `audio`, `config`, `defaults`, `model`, `rng`, `text`, `tokenizer` et `weights`
//! sont repris de la version Rust officielle de pocket-tts (kyutai-labs/pocket-tts, `rust/src`,
//! commit 796abfa, licence MIT, voir LICENSE-pocket-tts). Changements pour Embryon : pas de
//! téléchargement (`download.rs` réécrit), pas de SentencePiece, pas de serveur ni de CLI.
//! Le modèle français et la voix « estelle » viennent de
//! `kyutai/pocket-tts-without-voice-cloning` (poids CC BY 4.0, voix CC0).

#![allow(clippy::all)]

pub mod audio;
pub mod config;
pub mod defaults;
pub mod download;
pub mod model;
pub mod phonon;
pub mod rng;
pub mod text;
pub mod tokenizer;
pub mod weights;

use anyhow::{Result, bail};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use model::{LoadOptions, TtsModel, VoiceState};

type F32 = xn::Unquantized<f32, xn::CpuDevice>;
type Int8 = xn::quantized::Q80F32;

/// Les fichiers d'un modèle et d'une voix, déjà sur le disque.
#[derive(Debug, Clone)]
pub struct PocketFiles {
    /// Langue de la configuration embarquée (« french », « french_24l »…).
    pub language: String,
    /// `model.safetensors` de la langue.
    pub model: PathBuf,
    /// `tokenizer.json` de la langue.
    pub tokenizer: PathBuf,
    /// Voix : état précalculé `.safetensors` (comme `embeddings/estelle.safetensors`).
    pub voice: PathBuf,
}

enum Engine {
    F32(TtsModel<F32>, VoiceState<F32>),
    Int8(TtsModel<Int8>, VoiceState<Int8>),
}

/// Un modèle chargé avec sa voix.
pub struct Pocket {
    engine: Engine,
    sample_rate: u32,
}

/// Morceaux de 50 jetons au plus, comme le paquet Python.
const MAX_TOKENS: usize = defaults::MAX_TOKEN_PER_CHUNK;

fn load_typed<Q: model::CpuBackend>(
    files: &PocketFiles,
    options: &LoadOptions,
) -> Result<(TtsModel<Q>, VoiceState<Q>)> {
    for p in [&files.model, &files.tokenizer, &files.voice] {
        if !p.exists() {
            bail!("fichier de Pocket TTS manquant : {}", p.display());
        }
    }
    let (mut config, origin) = config::Config::load(Some(&files.language), None)?;
    let local = |p: &Path| p.to_string_lossy().into_owned();
    config.weights_path = Some(local(&files.model));
    config.weights_path_without_voice_cloning = None;
    config.flow_lm.lookup_table.tokenizer_path = local(&files.tokenizer);
    let m = TtsModel::<Q>::load(config, origin, options)?;
    let v = m.get_state_for_audio_prompt(&local(&files.voice), false)?;
    Ok((m, v))
}

impl Pocket {
    /// Charge le modèle. `int8` : poids compressés, environ deux fois plus rapide.
    /// `threads` : fils de calcul (4 est le plus rapide d'après Kyutai).
    pub fn load(
        files: &PocketFiles,
        int8: bool,
        threads: usize,
        temperature: Option<f32>,
    ) -> Result<Self> {
        xn::set_num_threads(threads.max(1));
        let options = LoadOptions {
            temperature,
            ..LoadOptions::default()
        };
        let engine = if int8 {
            let (m, v) = load_typed::<Int8>(files, &options)?;
            Engine::Int8(m, v)
        } else {
            let (m, v) = load_typed::<F32>(files, &options)?;
            Engine::F32(m, v)
        };
        let sample_rate = match &engine {
            Engine::F32(m, _) => m.sample_rate(),
            Engine::Int8(m, _) => m.sample_rate(),
        } as u32;
        Ok(Self {
            engine,
            sample_rate,
        })
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Produit la voix au fil du calcul : `on_chunk` reçoit chaque bloc dès qu'il est décodé.
    /// Mettre `stop` à vrai arrête la synthèse au bloc suivant.
    pub fn speak_stream(
        &self,
        text: &str,
        stop: &AtomicBool,
        on_chunk: &mut (dyn FnMut(&[f32]) -> Result<()> + Send),
    ) -> Result<()> {
        match &self.engine {
            Engine::F32(m, v) => m.generate_audio_stream(v, text, MAX_TOKENS, None, stop, on_chunk),
            Engine::Int8(m, v) => {
                m.generate_audio_stream(v, text, MAX_TOKENS, None, stop, on_chunk)
            }
        }
    }

    /// Produit toute la voix d'un texte.
    pub fn speak(&self, text: &str) -> Result<Vec<f32>> {
        let mut out = Vec::new();
        let stop = AtomicBool::new(false);
        self.speak_stream(text, &stop, &mut |c: &[f32]| {
            out.extend_from_slice(c);
            Ok(())
        })?;
        Ok(out)
    }
}
