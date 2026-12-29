//! Phonon (Gradium), successeur de Pocket TTS, par la bibliothèque `ptts` elle-même.
//!
//! Le dossier du modèle contient `config.json`, `tokenizer.json` et `model.q8.gguf` (ou
//! `model.safetensors`). Les voix sont des fichiers `.safetensors` du catalogue
//! `gradium/phonon-voices`, chargés sous un nom choisi par l'appelant. Rien n'est téléchargé ici.

use anyhow::{Context, Result};
use ptts::checkpoint::{Checkpoint, ResolveOptions};
use ptts::preprocess::Lang;
use ptts::synth::{DeviceKind, Quant, SpeechOptions, Synth};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub struct Phonon {
    synth: Synth,
    voix: String,
}

impl Phonon {
    /// `voix` : (nom, fichier) ; `defaut` doit être l'un des noms. `q8` lit `model.q8.gguf`,
    /// plus rapide sur le processeur.
    pub fn load(
        dossier: &Path,
        langue: &str,
        voix: &[(String, PathBuf)],
        defaut: &str,
        q8: bool,
        temperature: Option<f32>,
    ) -> Result<Self> {
        let quant = if q8 { Quant::Q80 } else { Quant::F32 };
        let checkpoint = Checkpoint::resolve(
            dossier,
            ResolveOptions {
                quant,
                weights: None,
            },
        )
        .with_context(|| format!("modèle Phonon introuvable dans {}", dossier.display()))?;
        let lang: Lang = langue.parse().context("langue Phonon inconnue")?;
        let mut builder = checkpoint.builder(lang).device(DeviceKind::Cpu);
        if let Some(t) = temperature {
            builder = builder.temperature(t);
        }
        let mut synth = builder.build().context("chargement de Phonon")?;
        for (nom, fichier) in voix {
            synth
                .add_voice_file(nom, fichier)
                .with_context(|| format!("voix {nom} ({})", fichier.display()))?;
        }
        anyhow::ensure!(
            synth.voices().iter().any(|v| v == defaut),
            "voix par défaut {defaut} absente"
        );
        Ok(Self {
            synth,
            voix: defaut.to_string(),
        })
    }

    pub fn sample_rate(&self) -> u32 {
        self.synth.sample_rate()
    }

    pub fn voices(&self) -> Vec<String> {
        self.synth.voices()
    }

    pub fn default_voice(&self) -> &str {
        &self.voix
    }

    /// Dit `text` morceau par morceau ; `voix` vide ou inconnue = voix par défaut. S'arrête dès
    /// que `stop` passe à vrai (la génération en cours est abandonnée).
    pub fn speak_stream(
        &self,
        text: &str,
        voix: Option<&str>,
        stop: &AtomicBool,
        sink: &mut (dyn FnMut(&[f32]) -> Result<()> + Send),
    ) -> Result<()> {
        let nom = voix
            .filter(|v| self.synth.voices().iter().any(|x| x == v))
            .unwrap_or(&self.voix);
        let options = SpeechOptions::default().voice(nom);
        for morceau in self.synth.stream_with(text, &options)? {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            sink(&morceau?)?;
        }
        Ok(())
    }

    pub fn speak(&self, text: &str) -> Result<Vec<f32>> {
        let mut out = Vec::new();
        self.speak_stream(text, None, &AtomicBool::new(false), &mut |c: &[f32]| {
            out.extend_from_slice(c);
            Ok(())
        })?;
        Ok(out)
    }
}
