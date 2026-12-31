//! Vecteurs de sens (embeddings) pour la mémoire : un texte → un vecteur normalisé.
//! Modèle prévu : bge-m3 (multilingue, 1024 dimensions), au format GGUF.

use anyhow::{bail, Context, Result};
use llama_cpp_2::context::LlamaContext;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::LlamaModel;

use crate::engine::{Model, SessionOptions};

/// Calcule des vecteurs de sens avec un modèle d'embeddings.
pub struct Embedder<'m> {
    ctx: LlamaContext<'m>,
    modele: &'m Model<'m>,
    model: &'m LlamaModel,
    max_tokens: usize,
}

impl<'e> Model<'e> {
    /// Ouvre un contexte d'embeddings (textes de 512 tokens au plus).
    pub fn embedder(&self) -> Result<Embedder<'_>> {
        Ok(Embedder {
            ctx: self.contexte_de_sens()?,
            modele: self,
            model: &self.model,
            max_tokens: 512,
        })
    }

    fn contexte_de_sens(&self) -> Result<LlamaContext<'_>> {
        let opts = SessionOptions {
            n_ctx: 512,
            n_batch: 512,
            n_threads: 0,
            // Un vecteur se calcule sur tous les tokens du texte.
            toutes_sorties: true,
        };
        self.model
            .new_context(self.backend(), opts.to_params().with_embeddings(true))
            .context("création du contexte d'embeddings")
    }
}

impl Embedder<'_> {
    /// Dimension des vecteurs.
    pub fn dim(&self) -> usize {
        self.model.n_embd() as usize
    }

    /// Vecteur normalisé (norme 1) d'un texte. Les textes trop longs sont tronqués.
    pub fn embed(&mut self, text: &str) -> Result<Vec<f32>> {
        let deja = crate::panne::survenue();
        let e = match self.calculer(text) {
            Ok(v) => return Ok(v),
            Err(e) => e,
        };
        if !crate::panne::de_calcul(&e) {
            return Err(e);
        }
        // Après une panne, ce contexte refuse tout : un neuf suffit, sans recharger le cœur.
        tracing::warn!("{e:#} : contexte de recherche refait");
        self.ctx = self.modele.contexte_de_sens()?;
        let v = self.calculer(text)?;
        if !deja {
            crate::panne::prendre();
        }
        Ok(v)
    }

    fn calculer(&mut self, text: &str) -> Result<Vec<f32>> {
        let mut tokens = self.model.vocab().tokenize(text.as_bytes(), true, false);
        if tokens.is_empty() {
            bail!("texte vide");
        }
        tokens.truncate(self.max_tokens);
        self.ctx.clear_kv_cache();
        let mut batch = LlamaBatch::new(tokens.len(), 1);
        batch.add_sequence(&tokens, 0, true)?;
        self.ctx
            .decode(&mut batch)
            .context("calcul de l'embedding")?;
        let raw = self
            .ctx
            .embeddings_seq_ith(0)
            .context("le modèle n'a pas renvoyé de vecteur (est-ce un modèle d'embeddings ?)")?;
        Ok(normalize(raw))
    }
}

fn normalize(v: &[f32]) -> Vec<f32> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm == 0.0 {
        return v.to_vec();
    }
    v.iter().map(|x| x / norm).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn normalize_gives_unit_norm() {
        let v = super::normalize(&[3.0, 4.0]);
        assert!((v[0] - 0.6).abs() < 1e-6 && (v[1] - 0.8).abs() < 1e-6);
    }
}
