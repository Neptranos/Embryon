//! Reconnaissance vocale avec Qwen3-ASR (ou tout modèle audio de llama.cpp au
//! format de conversation Qwen), par la même bibliothèque llama.cpp que le reste :
//! un seul moteur, une seule copie de ggml, la carte graphique en Vulkan.
//!
//! Format attendu par Qwen3-ASR :
//!
//! ```text
//! <|im_start|>user\n<|audio_start|>…audio…<|audio_end|><|im_end|>\n
//! <|im_start|>assistant\nlanguage French<asr_text>{transcription}
//! ```
//!
//! La langue est imposée en pré-remplissant le début de la réponse.

use anyhow::{bail, Context, Result};
use llama_cpp_2::context::LlamaContext;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::LlamaModel;
use llama_cpp_2::mtmd::{
    mtmd_default_marker, MtmdBitmap, MtmdContext, MtmdContextParams, MtmdInputText,
};
use llama_cpp_2::sampling::LlamaSampler;

use crate::engine::{Model, SessionOptions};
use crate::utf8::Utf8Buffer;

/// Fréquence d'échantillonnage attendue (Hz) pour l'audio PCM mono en f32.
pub const ASR_SAMPLE_RATE: u32 = 16_000;

/// Transcripteur : modèle de reconnaissance vocale + son projecteur audio.
pub struct Transcriber<'m> {
    ctx: LlamaContext<'m>,
    model: &'m LlamaModel,
    mtmd: MtmdContext,
    n_batch: usize,
    /// Langue imposée (nom anglais attendu par Qwen3-ASR, ex. « French »), ou détection automatique.
    pub language: Option<String>,
}

impl<'e> Model<'e> {
    /// Prépare la transcription avec le projecteur audio `mmproj` du modèle.
    pub fn transcriber(&self, mmproj: &std::path::Path) -> Result<Transcriber<'_>> {
        if !mmproj.is_file() {
            bail!("projecteur audio introuvable : {}", mmproj.display());
        }
        let p = mmproj
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("chemin non UTF-8 : {}", mmproj.display()))?;
        let mtmd = MtmdContext::init_from_file(p, &self.model, &MtmdContextParams::default())
            .map_err(|e| anyhow::anyhow!("chargement de {} : {e}", mmproj.display()))?;
        if !mtmd.support_audio() {
            bail!("{} ne gère pas l'audio", mmproj.display());
        }
        let opts = SessionOptions {
            n_ctx: 4096,
            n_batch: 1024,
            n_threads: 0,
        };
        Ok(Transcriber {
            ctx: self.new_context(&opts)?,
            model: &self.model,
            mtmd,
            n_batch: opts.n_batch as usize,
            language: Some("French".into()),
        })
    }
}

impl Transcriber<'_> {
    /// Fréquence attendue par le projecteur (16 kHz pour Qwen3-ASR).
    pub fn sample_rate(&self) -> u32 {
        self.mtmd.get_audio_sample_rate().unwrap_or(ASR_SAMPLE_RATE)
    }

    /// Transcrit un extrait PCM mono f32 (à [`sample_rate`](Self::sample_rate)).
    pub fn transcribe(&mut self, pcm: &[f32]) -> Result<String> {
        let bitmap = MtmdBitmap::from_audio_data(pcm)
            .map_err(|e| anyhow::anyhow!("audio invalide : {e}"))?;
        self.run(bitmap)
    }

    /// Transcrit un fichier audio (WAV, MP3, FLAC).
    pub fn transcribe_file(&mut self, path: &std::path::Path) -> Result<String> {
        let p = path
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("chemin non UTF-8 : {}", path.display()))?;
        let bitmap = MtmdBitmap::from_file(&self.mtmd, p, false)
            .map_err(|e| anyhow::anyhow!("audio illisible {} : {e}", path.display()))?;
        self.run(bitmap)
    }

    fn run(&mut self, bitmap: MtmdBitmap) -> Result<String> {
        self.ctx.clear_kv_cache();
        let prefix = match &self.language {
            Some(l) => format!("language {l}<asr_text>"),
            None => String::new(),
        };
        let text = format!(
            "<|im_start|>user\n{}<|im_end|>\n<|im_start|>assistant\n{prefix}",
            mtmd_default_marker()
        );
        let chunks = self
            .mtmd
            .tokenize(
                MtmdInputText {
                    text,
                    add_special: true,
                    parse_special: true,
                },
                &[&bitmap],
            )
            .map_err(|e| anyhow::anyhow!("préparation de l'audio : {e}"))?;
        let n_past = chunks
            .eval_chunks(
                &mut self.mtmd,
                &mut self.ctx,
                0,
                0,
                self.n_batch as i32,
                true,
            )
            .map_err(|e| anyhow::anyhow!("lecture de l'audio : {e}"))?;

        let vocab = self.model.vocab();
        let mut sampler = LlamaSampler::greedy();
        let mut batch = LlamaBatch::new(1, 1);
        let mut utf8 = Utf8Buffer::default();
        let mut out = String::new();
        let mut idx = -1;
        let max = (self.ctx.n_ctx() as i32 - n_past).clamp(0, 1024);
        for pos in (n_past..).take(max as usize) {
            let tok = sampler.sample(&self.ctx, idx);
            sampler.accept(tok);
            if vocab.is_eog(tok) {
                break;
            }
            if !vocab.is_control(tok) {
                out.push_str(&utf8.push(&vocab.token_to_piece(tok, false, None)));
            }
            batch.clear();
            batch.add(tok, pos, &[0], true)?;
            self.ctx.decode(&mut batch).context("transcription")?;
            idx = 0;
        }
        out.push_str(&utf8.flush());
        Ok(clean_transcript(&out))
    }
}

/// Retire l'en-tête « language X<asr_text> » éventuel (détection automatique).
pub fn clean_transcript(raw: &str) -> String {
    let t = match raw.find("<asr_text>") {
        Some(i) => &raw[i + "<asr_text>".len()..],
        None => raw,
    };
    t.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transcript_header_removed() {
        assert_eq!(
            clean_transcript("language French<asr_text> Bonjour Embryon. "),
            "Bonjour Embryon."
        );
        assert_eq!(clean_transcript(" Salut "), "Salut");
    }
}
