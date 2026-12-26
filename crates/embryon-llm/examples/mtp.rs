//! Mesure brute du décodage spéculatif de Gemma 4 : cœur seul, puis avec son prédicteur (MTP).
use std::num::NonZeroU32;
use std::time::Instant;

use llama_cpp_2::context::params::{KvCacheType, LlamaContextParams};
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::params::LlamaModelParams;
use llama_cpp_2::model::LlamaModel;
use llama_cpp_2::sampling::LlamaSampler;
use llama_cpp_2::speculative::{MtpSpeculative, MtpSpeculativeParams};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let ngl: u32 = a[3].parse().unwrap();
    let n: usize = a[4].parse().unwrap();
    let b = LlamaBackend::builder()
        .with_void_logging(true)
        .init()
        .unwrap();
    let mp = LlamaModelParams::default().with_n_gpu_layers(ngl);
    let m = LlamaModel::load_from_file(&b, &a[1], &mp).unwrap();
    let d = LlamaModel::load_from_file(&b, &a[2], &mp).unwrap();
    let p = || {
        LlamaContextParams::default()
            .with_n_ctx(NonZeroU32::new(4096))
            .with_n_batch(288)
            .with_n_ubatch(288)
            .with_swa_full(false)
            .with_type_k(KvCacheType::Q8_0)
            .with_type_v(KvCacheType::Q8_0)
    };
    let v = m.vocab();
    for (nom, q) in [
        ("conversation", "Raconte-moi en quelques phrases comment se forme un arc-en-ciel."),
        ("code", "Écris une fonction Python qui trie une liste de dictionnaires par une clé donnée, avec des tests."),
        ("liste", "Donne dix idées de repas simples pour la semaine, avec les ingrédients."),
    ] {
        let texte = format!("<|turn>user\n{q}<turn|>\n<|turn>model\n");
        let toks = v.tokenize(texte.as_bytes(), true, true);
        for temp in [0.0f32, 1.0] {
            let mut reference = Vec::new();
            for n_max in [0i32, 1, 2, 3, 4] {
                let mut s = if temp == 0.0 {
                    LlamaSampler::greedy()
                } else {
                    LlamaSampler::chain_simple([
                        LlamaSampler::top_k(64),
                        LlamaSampler::top_p(0.95, 1),
                        LlamaSampler::temp(temp),
                        LlamaSampler::dist(7),
                    ])
                };
                let mut ctx = m.new_context(&b, p()).unwrap();
                let mut batch = LlamaBatch::new(512, 1);
                let mut ecrits = Vec::new();
                let mut pos = toks.len() as i32;
                let (mut proposes, mut gardes) = (0, 0);
                let t;
                if n_max == 0 {
                    batch.add_sequence(&toks, 0, false).unwrap();
                    ctx.decode(&mut batch).unwrap();
                    let mut tok = s.sample(&ctx, -1);
                    t = Instant::now();
                    while ecrits.len() < n && !v.is_eog(tok) {
                        ecrits.push(tok);
                        batch.clear();
                        batch.add(tok, pos, &[0], true).unwrap();
                        pos += 1;
                        ctx.decode(&mut batch).unwrap();
                        tok = s.sample(&ctx, 0);
                    }
                } else {
                    let dctx = d.new_context_with_ctx_other(&b, p().with_context_type(llama_cpp_2::context::params::LlamaContextType::Mtp), &ctx).unwrap();
                    let mut sp = MtpSpeculative::new(
                        ctx,
                        dctx,
                        MtpSpeculativeParams { n_max, n_min: 0, p_min: 0.0 },
                    )
                    .unwrap();
                    batch.add_sequence(&toks, 0, false).unwrap();
                    sp.target_context_mut().decode(&mut batch).unwrap();
                    sp.process(&batch).unwrap();
                    sp.begin(&toks).unwrap();
                    let mut tok = s.sample(sp.target_context(), -1);
                    t = Instant::now();
                    'g: while ecrits.len() < n && !v.is_eog(tok) {
                        let br = sp.draft(pos, tok, &[]).unwrap();
                        ecrits.push(tok);
                        batch.clear();
                        batch.add(tok, pos, &[0], true).unwrap();
                        for (i, x) in br.iter().enumerate() {
                            batch.add(*x, pos + 1 + i as i32, &[0], true).unwrap();
                        }
                        sp.target_context_mut().decode(&mut batch).unwrap();
                        sp.process(&batch).unwrap();
                        pos += 1;
                        proposes += br.len();
                        let mut k = 0;
                        loop {
                            tok = s.sample(sp.target_context(), k as i32);
                            if k < br.len() && br[k] == tok && !v.is_eog(tok) {
                                k += 1;
                                pos += 1;
                                ecrits.push(tok);
                                continue;
                            }
                            break;
                        }
                        gardes += k;
                        if !br.is_empty() {
                            sp.accept(k as u16).unwrap();
                        }
                        if !sp
                            .target_context_mut()
                            .clear_kv_cache_seq(Some(0), Some(pos as u32), None)
                            .unwrap()
                        {
                            println!("retrait impossible");
                            break 'g;
                        }
                    }
                }
                let s = t.elapsed().as_secs_f64();
                if n_max == 0 {
                    reference = ecrits.clone();
                }
                let pareil = ecrits.iter().zip(&reference).take_while(|(a, b)| a == b).count();
                println!(
                    "{nom} T={temp} n_max={n_max} : {:.1} t/s ({} tokens), gardés {gardes}/{proposes}, identique jusqu'à {pareil}/{}",
                    ecrits.len() as f64 / s, ecrits.len(), reference.len()
                );
            }
        }
    }
}
