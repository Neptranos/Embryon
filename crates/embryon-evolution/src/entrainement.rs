//! Entraînement d'un expert LoRA avec QVAC Fabric (`llama-finetune-lora`, Vulkan).
//!
//! - **Créer** un expert : nouvel adaptateur entraîné sur les exemples vérifiés du domaine.
//! - **Affiner** un expert : on repart de l'adaptateur en service (`--lora`), avec un
//!   taux d'apprentissage plus bas, sur un **mélange** nouveaux + anciens exemples
//!   (« replay », la parade la plus simple et la plus éprouvée contre l'oubli), plus
//!   quelques réponses du modèle de base à des questions générales (auto-distillation).
//! - **Fusionner** deux experts : un nouvel adaptateur entraîné sur l'union de leurs
//!   exemples (gardés pour cela), comparé ensuite aux deux au banc.
//!
//! Le jeu d'entraînement n'est écrit en clair que pendant l'entraînement, puis effacé.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::exemple::{ecrire_jsonl, Exemple};

/// Réglages d'un entraînement.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Reglages {
    pub rang: u32,
    pub modules: String,
    pub epoques: u32,
    /// Taux d'apprentissage pour une création.
    pub lr: f32,
    /// Taux d'apprentissage pour un affinage (plus bas : on corrige sans tout bouleverser).
    pub lr_affinage: f32,
    /// Contexte d'entraînement (tokens) ; les exemples plus longs sont tronqués par Fabric.
    pub ctx: u32,
    /// Couches sur la carte graphique (999 = toutes).
    pub ngl: u32,
    /// Part d'anciens exemples dans un affinage (anti-oubli).
    pub part_anciens: f64,
    /// Part d'exemples « rappel » (réponses du modèle de base) dans un entraînement.
    pub part_rappel: f64,
}

impl Default for Reglages {
    fn default() -> Self {
        Self {
            rang: 16,
            modules: "attn_q,attn_k,attn_v,attn_o,ffn_gate,ffn_up,ffn_down".into(),
            epoques: 2,
            lr: 2e-4,
            lr_affinage: 5e-5,
            ctx: 1024,
            ngl: 999,
            part_anciens: 0.5,
            part_rappel: 0.1,
        }
    }
}

/// Mélange déterministe (SplitMix64) : même graine, même ordre.
pub fn melanger_ordre<T>(v: &mut [T], graine: u64) {
    let mut s = graine;
    let mut suivant = || {
        s = s.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = s;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    for i in (1..v.len()).rev() {
        let j = (suivant() % (i as u64 + 1)) as usize;
        v.swap(i, j);
    }
}

/// Compose le jeu d'un entraînement : tous les nouveaux exemples, plus des anciens et
/// des rappels dans les proportions demandées (par rapport au nombre de nouveaux),
/// le tout mélangé.
pub fn composer(
    nouveaux: &[Exemple],
    anciens: &[Exemple],
    rappels: &[Exemple],
    part_anciens: f64,
    part_rappel: f64,
    graine: u64,
) -> Vec<Exemple> {
    let n = nouveaux.len();
    let prendre = |source: &[Exemple], part: f64, g: u64| -> Vec<Exemple> {
        if part <= 0.0 || source.is_empty() {
            return Vec::new();
        }
        // part = proportion dans le jeu final : k / (n + k) ≈ part.
        let k = ((n as f64 * part / (1.0 - part.min(0.9))).round() as usize).min(source.len());
        let mut s = source.to_vec();
        melanger_ordre(&mut s, g);
        s.truncate(k);
        s
    };
    let mut jeu: Vec<Exemple> = nouveaux.to_vec();
    jeu.extend(prendre(anciens, part_anciens, graine ^ 1));
    jeu.extend(prendre(rappels, part_rappel, graine ^ 2));
    melanger_ordre(&mut jeu, graine);
    jeu
}

/// Ce qu'a donné un entraînement.
#[derive(Debug, Clone)]
pub struct Bilan {
    pub secondes: f64,
    pub adaptateur: PathBuf,
    /// Vulkan vu dans le journal (sinon l'entraînement est parti sur le processeur).
    pub vulkan: bool,
    pub derniere_perte: Option<String>,
    pub journal: PathBuf,
}

/// Lance `llama-finetune-lora`. `depart` = adaptateur à affiner (sinon création).
pub fn entrainer(
    exe: &Path,
    base: &Path,
    jeu: &[Exemple],
    depart: Option<&Path>,
    sortie: &Path,
    r: &Reglages,
) -> Result<Bilan> {
    if !exe.is_file() {
        bail!(
            "outil d'entraînement introuvable : {}\n→ lance INSTALLER.cmd (étape QVAC Fabric)",
            exe.display()
        );
    }
    if jeu.is_empty() {
        bail!("aucun exemple à apprendre");
    }
    let dossier = sortie.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dossier)?;
    let journal = sortie.with_extension("log");
    let donnees = sortie.with_extension("jsonl.tmp");
    ecrire_jsonl(&donnees, jeu)?;
    let reponse = lancer(exe, base, &donnees, depart, sortie, &journal, r);
    // Données effacées quoi qu'il arrive.
    let _ = std::fs::remove_file(&donnees);
    let _ = std::fs::remove_dir_all(sortie.with_extension("checkpoints"));
    reponse
}

fn lancer(
    exe: &Path,
    base: &Path,
    donnees: &Path,
    depart: Option<&Path>,
    sortie: &Path,
    journal: &Path,
    r: &Reglages,
) -> Result<Bilan> {
    let lr = if depart.is_some() {
        r.lr_affinage
    } else {
        r.lr
    };
    let ctx = r.ctx.to_string();
    let mut cmd = Command::new(exe);
    cmd.arg("-m")
        .arg(base)
        .arg("-f")
        .arg(donnees)
        .arg("--assistant-loss-only")
        .args(["-ngl", &r.ngl.to_string(), "-fa", "off"])
        .args(["-c", &ctx, "-b", &ctx, "-ub", &ctx])
        .args(["--num-epochs", &r.epoques.to_string()])
        .args(["--learning-rate", &lr.to_string()])
        .args(["--lr-scheduler", "cosine", "--warmup-ratio", "0.05"])
        .args(["--lora-seed", "42"])
        .arg("--checkpoint-save-dir")
        .arg(sortie.with_extension("checkpoints"))
        .args(["--checkpoint-save-steps", "100000"])
        .arg("--output-adapter")
        .arg(sortie)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    match depart {
        Some(a) => {
            cmd.arg("--lora").arg(a);
        }
        None => {
            cmd.args(["--lora-rank", &r.rang.to_string()])
                .args(["--lora-alpha", &(r.rang * 2).to_string()])
                .args(["--lora-modules", &r.modules]);
        }
    }

    let log = Arc::new(Mutex::new(
        std::fs::File::create(journal)
            .with_context(|| format!("création de {}", journal.display()))?,
    ));
    writeln!(log.lock().unwrap(), "{cmd:?}\n")?;
    let debut = Instant::now();
    let mut enfant = cmd
        .spawn()
        .with_context(|| format!("lancement de {}", exe.display()))?;
    let vues = Arc::new(Mutex::new(Vec::<String>::new()));
    let mut fils = Vec::new();
    for flux in [
        Box::new(enfant.stdout.take().expect("stdout")) as Box<dyn std::io::Read + Send>,
        Box::new(enfant.stderr.take().expect("stderr")),
    ] {
        let log = Arc::clone(&log);
        let vues = Arc::clone(&vues);
        fils.push(std::thread::spawn(move || {
            for l in BufReader::new(flux).lines().map_while(Result::ok) {
                let _ = writeln!(log.lock().unwrap(), "{l}");
                let bas = l.to_lowercase();
                if bas.contains("epoch") || bas.contains("loss") || bas.contains("error") {
                    tracing::info!("fabric : {l}");
                }
                vues.lock().unwrap().push(l);
            }
        }));
    }
    let statut = enfant.wait()?;
    for f in fils {
        let _ = f.join();
    }
    let lignes = vues.lock().unwrap();
    if !statut.success() {
        let fin: Vec<&str> = lignes
            .iter()
            .rev()
            .take(12)
            .rev()
            .map(String::as_str)
            .collect();
        bail!(
            "l'entraînement a échoué ({statut}) :\n{}\nJournal : {}",
            fin.join("\n"),
            journal.display()
        );
    }
    if !sortie.is_file() {
        bail!("l'entraînement n'a pas produit {}", sortie.display());
    }
    Ok(Bilan {
        secondes: debut.elapsed().as_secs_f64(),
        adaptateur: sortie.to_path_buf(),
        vulkan: lignes.iter().any(|l| l.contains("ggml_vulkan")),
        derniere_perte: lignes
            .iter()
            .rev()
            .find(|l| l.to_lowercase().contains("loss"))
            .cloned(),
        journal: journal.to_path_buf(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exemple::{Message, Verification};

    fn ex(i: usize, v: Verification) -> Exemple {
        Exemple {
            domaine: "d".into(),
            messages: vec![Message::user(format!("q{i}")), Message::assistant("r")],
            verification: v,
            origine: String::new(),
            date: String::new(),
        }
    }

    #[test]
    fn composition_anti_oubli() {
        let nouveaux: Vec<_> = (0..10).map(|i| ex(i, Verification::Tests)).collect();
        let anciens: Vec<_> = (100..200).map(|i| ex(i, Verification::Tests)).collect();
        let rappels: Vec<_> = (300..400).map(|i| ex(i, Verification::Rappel)).collect();
        let jeu = composer(&nouveaux, &anciens, &rappels, 0.5, 0.1, 7);
        // 10 nouveaux + 10 anciens (50 %) + 1 rappel (~10 %).
        assert_eq!(jeu.len(), 21);
        assert_eq!(
            jeu.iter()
                .filter(|e| e.verification == Verification::Rappel)
                .count(),
            1
        );
        for n in &nouveaux {
            assert!(jeu.contains(n));
        }
        // Déterministe.
        assert_eq!(jeu, composer(&nouveaux, &anciens, &rappels, 0.5, 0.1, 7));
        // Sans anciens : seulement les nouveaux (+ rappels).
        assert_eq!(composer(&nouveaux, &[], &[], 0.5, 0.1, 7).len(), 10);
    }

    #[test]
    fn entrainer_sans_outil() {
        let e = entrainer(
            Path::new("/nulle-part/llama-finetune-lora"),
            Path::new("b.gguf"),
            &[ex(0, Verification::Tests)],
            None,
            Path::new("/tmp/x.gguf"),
            &Reglages::default(),
        )
        .unwrap_err();
        assert!(e.to_string().contains("introuvable"));
    }
}
