//! Répartir un modèle MoE entre la carte graphique et la mémoire vive.
//!
//! Tout va sur la carte tant que ça tient. Sinon, les experts des premières couches restent
//! en mémoire vive (comme `--n-cpu-moe` de llama.cpp) : ce sont les poids les plus gros et
//! les moins utilisés, chaque token n'en active que quelques-uns. Déborder de la carte ferait
//! mourir le programme dans le pilote : on calcule donc avant de charger.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use llama_cpp_2::gguf::GgufContext;

const GO: u64 = 1 << 30;
/// Place gardée sur la carte pour le contexte, les calculs et le lecteur d'images
/// (mesuré sur la RX 6900 XT : 32K, projecteur et calculs tiennent dans 3 Go).
const RESERVE_CARTE: u64 = 3 * GO;
/// Mémoire vive à laisser au reste (voix, souvenirs, navigateur, Windows).
const RESERVE_RAM: u64 = 5 * GO / 2;

/// Couches dont les experts restent en mémoire vive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExpertsRam {
    /// Aucune.
    #[default]
    Aucune,
    /// Juste ce qu'il faut pour que le reste tienne sur la carte.
    Auto,
    /// Un nombre fixé.
    Couches(u32),
    /// Toutes.
    Toutes,
}

/// Poids d'un modèle, lus dans l'en-tête de ses fichiers (sans charger les poids).
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Poids {
    pub architecture: String,
    /// Poids qui vont sur la carte (hors experts).
    pub carte: u64,
    /// Poids toujours gardés en mémoire vive.
    pub ram: u64,
    /// Experts, par couche.
    pub experts: BTreeMap<u32, u64>,
}

/// Fichiers d'un modèle, morceaux compris (`…-00001-of-00002.gguf`).
pub(crate) fn morceaux(chemin: &Path) -> Vec<PathBuf> {
    let seul = vec![chemin.to_path_buf()];
    let Some(nom) = chemin.file_name().and_then(|n| n.to_str()) else {
        return seul;
    };
    let Some((debut, total)) = nom
        .strip_suffix(".gguf")
        .and_then(|n| n.rsplit_once("-of-"))
    else {
        return seul;
    };
    let (Some(prefixe), Ok(n)) = (debut.strip_suffix("-00001"), total.parse::<u32>()) else {
        return seul;
    };
    (1..=n)
        .map(|i| chemin.with_file_name(format!("{prefixe}-{i:05}-of-{total}.gguf")))
        .collect()
}

fn couche(nom: &str) -> Option<u32> {
    nom.strip_prefix("blk.")?.split('.').next()?.parse().ok()
}

impl Poids {
    /// Lit les en-têtes. `None` si un fichier est illisible (llama.cpp dira pourquoi).
    pub fn lire(chemin: &Path) -> Option<Self> {
        let mut p = Self::default();
        let mut couches = u32::MAX;
        for (i, f) in morceaux(chemin).iter().enumerate() {
            let g = GgufContext::from_file(f)?;
            if i == 0 {
                let k = g.find_key("general.architecture");
                p.architecture = (k >= 0).then(|| g.val_str(k)).flatten()?.to_owned();
                // Couches de prédiction multiple (MTP), présentes dans le fichier mais pas
                // chargées : elles suivent les couches normales.
                let lire = |cle: &str| {
                    let k = g.find_key(&format!("{}.{cle}", p.architecture));
                    (k >= 0 && g.kv_type(k) == llama_cpp_sys_2::GGUF_TYPE_UINT32)
                        .then(|| g.val_u32(k))
                };
                if let (Some(n), Some(mtp)) = (lire("block_count"), lire("nextn_predict_layers")) {
                    couches = n.saturating_sub(mtp);
                }
            }
            for t in 0..g.n_tensors() {
                if let Some(nom) = g.tensor_name(t) {
                    p.compter(nom, g.tensor_size(t).unwrap_or(0) as u64, couches);
                }
            }
        }
        Some(p)
    }

    fn compter(&mut self, nom: &str, taille: u64, couches: u32) {
        match couche(nom) {
            Some(c) if c >= couches => {}
            Some(c) if nom.contains("_exps") => *self.experts.entry(c).or_default() += taille,
            // Table de n-grammes (Qwen4, E4B) : lue sur le disque à la demande.
            None if nom.starts_with("per_layer_token_embd") => {}
            None if nom.starts_with("token_embd") => self.ram += taille,
            _ => self.carte += taille,
        }
    }

    /// Nombre de premières couches dont les experts doivent rester en mémoire vive.
    pub fn couches_en_ram(&self, carte_libre: u64, ram_libre: u64) -> Result<u32> {
        let experts: u64 = self.experts.values().sum();
        let mut sur_carte = self.carte + experts + RESERVE_CARTE;
        let mut en_ram = self.ram;
        let mut n = 0;
        for (c, taille) in &self.experts {
            if sur_carte <= carte_libre {
                break;
            }
            sur_carte -= taille;
            en_ram += taille;
            n = c + 1;
        }
        let go = |o: u64| o as f64 / GO as f64;
        // Sans rien à déplacer (modèle dense), llama.cpp décide comme avant.
        if n > 0 && (sur_carte > carte_libre || en_ram + RESERVE_RAM > ram_libre) {
            bail!(
                "pas assez de mémoire pour ce modèle : {:.1} Go libres sur la carte et {:.1} Go \
                 en mémoire vive. Ferme un jeu ou un autre programme lourd, puis réessaie",
                go(carte_libre),
                go(ram_libre)
            );
        }
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ordres de grandeur de Qwen4-35B-A3B UD-IQ3_XXS.
    fn qwen4() -> Poids {
        let mut p = Poids::default();
        p.compter("output.weight", GO / 4, 40);
        p.compter("token_embd.weight", GO / 4, 40);
        p.compter("per_layer_token_embd.weight", 11 * GO, 40);
        for c in 0..41 {
            p.compter(&format!("blk.{c}.attn_qkv.weight"), GO / 16, 40);
            p.compter(&format!("blk.{c}.ffn_gate_up_exps.weight"), GO / 5, 40);
            p.compter(&format!("blk.{c}.ffn_down_exps.weight"), GO / 10, 40);
        }
        p
    }

    #[test]
    fn repartition() {
        let p = qwen4();
        assert_eq!(p.experts.len(), 40, "la couche MTP ne compte pas");
        // Grande carte : tout dessus.
        assert_eq!(p.couches_en_ram(24 * GO, 12 * GO).unwrap(), 0);
        // 16 Go : quelques couches en mémoire vive, et le reste tient.
        let n = p.couches_en_ram(15 * GO, 12 * GO).unwrap();
        assert!((7..=11).contains(&n), "{n}");
        // Carte occupée par un jeu, ou mémoire vive pleine : refus clair, pas de plantage.
        assert!(p.couches_en_ram(6 * GO, 10 * GO).is_err());
        assert!(p.couches_en_ram(15 * GO, 4 * GO).is_err());
    }

    #[test]
    fn modele_dense_laisse_a_llama_cpp() {
        let mut p = Poids::default();
        p.compter("blk.0.ffn_up.weight", 8 * GO, u32::MAX);
        assert_eq!(p.couches_en_ram(4 * GO, 8 * GO).unwrap(), 0);
    }

    #[test]
    fn noms_des_morceaux() {
        assert_eq!(morceaux(Path::new("m/a.gguf")), [PathBuf::from("m/a.gguf")]);
        assert_eq!(
            morceaux(Path::new("m/a-00001-of-00002.gguf")),
            [
                PathBuf::from("m/a-00001-of-00002.gguf"),
                PathBuf::from("m/a-00002-of-00002.gguf")
            ]
        );
    }
}
