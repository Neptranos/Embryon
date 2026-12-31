//! Répartir un modèle MoE entre la carte graphique et la mémoire vive.
//!
//! Tout va sur la carte tant que ça tient. Sinon, les experts des premières couches restent
//! en mémoire vive (comme `--n-cpu-moe` de llama.cpp) : ce sont les poids les plus gros et
//! les moins utilisés, chaque token n'en active que quelques-uns. Déborder de la carte ferait
//! mourir le programme dans le pilote : on calcule donc avant de charger.
//!
//! Mesuré sur la RX 6900 XT avec Gemma 4 (25/12, à 3 000 tokens) : aucune couche en RAM
//! 66 tokens/s, une 43, deux 42, quatre 37. La première coûte le plus : on l'évite tant qu'un
//! petit contexte tient, puis on prend de quoi être à l'aise.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use llama_cpp_2::gguf::GgufContext;

const MO: u64 = 1 << 20;
/// Place qui suffit à côté du modèle : le contexte de 32K, ses calculs et la première minute de
/// conversation en prennent 1 050 (30/12), et il doit rester 800 Mo réels. Une ou deux couches
/// en mémoire vive coûtent moins qu'une mémoire de conversation coupée.
const PLACE_SERREE: u64 = 1_900 * MO;
/// Place visée quand des couches vont de toute façon en mémoire vive.
const PLACE_A_L_AISE: u64 = 2_200 * MO;
/// De plus pour que l'assistant tienne : ~400 Mo, et de quoi rester loin du seuil où il est rendu.
pub const PLACE_ASSISTANT: u64 = 500 * MO;
/// Couches laissées au moins en mémoire vive par le mode frais. Mesuré le 30/12 en écriture : trois
/// et l'assistant, 52 à 63 tokens/s et 72 à 78 °C ; aucune, 82 tokens/s et 90 °C en quelques secondes.
pub const COUCHES_FRAIS: u32 = 3;
/// Mémoire vive à laisser au reste (Windows, voix, navigateur) quand on y met des experts.
const RAM_RESERVEE: u64 = 2_048 * MO;
/// Au-delà, mieux vaut un autre modèle.
pub const COUCHES_MAX: u32 = 12;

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
pub struct Poids {
    /// Poids qui vont sur la carte (hors experts).
    carte: u64,
    /// Table des mots : en mémoire vive, sauf si elle sert aussi à écrire.
    mots: u64,
    /// Le modèle a une matrice de sortie à part (sinon la table des mots va sur la carte).
    sortie: bool,
    /// Experts, par couche.
    experts: BTreeMap<u32, u64>,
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
                let architecture = (k >= 0).then(|| g.val_str(k)).flatten()?.to_owned();
                // Couches de prédiction multiple (MTP), présentes dans le fichier mais pas
                // chargées : elles suivent les couches normales.
                let lire = |cle: &str| {
                    let k = g.find_key(&format!("{architecture}.{cle}"));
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

    /// La même table des mots sert-elle à lire et à écrire ?
    pub(crate) fn table_partagee(&self) -> bool {
        self.mots > 0 && !self.sortie
    }

    fn compter(&mut self, nom: &str, taille: u64, couches: u32) {
        match couche(nom) {
            Some(c) if c >= couches => {}
            Some(c) if nom.contains("_exps") => *self.experts.entry(c).or_default() += taille,
            // Table de n-grammes (Qwen4, E4B) : lue sur le disque à la demande.
            None if nom.starts_with("per_layer_token_embd") => {}
            None if nom.starts_with("token_embd") => self.mots += taille,
            None if nom == "output.weight" => {
                self.sortie = true;
                self.carte += taille;
            }
            _ => self.carte += taille,
        }
    }

    /// Nombre de premières couches dont les experts doivent rester en mémoire vive, selon la
    /// mémoire libre de la carte **avant** le chargement (`None` : pas de carte) et la mémoire
    /// vive libre. Si celle-ci manque, on se contente du strict nécessaire sur la carte.
    /// `en_plus` : place voulue pour l'assistant, seulement si des couches y vont déjà. `min` :
    /// couches qui y vont de toute façon.
    pub fn couches_en_ram(
        &self,
        libre: Option<usize>,
        ram: Option<usize>,
        en_plus: u64,
        min: u32,
    ) -> u32 {
        let Some(libre) = libre.map(|l| l as u64) else {
            return 0;
        };
        let mots = if self.sortie { 0 } else { self.mots };
        let modele = self.carte + mots + self.experts.values().sum::<u64>();
        if min == 0 && libre >= modele + PLACE_SERREE {
            return 0;
        }
        let ram = ram.map_or(u64::MAX, |r| (r as u64).saturating_sub(RAM_RESERVEE));
        let minimum = (modele + PLACE_SERREE).saturating_sub(libre);
        let manque = (modele + PLACE_A_L_AISE + en_plus).saturating_sub(libre);
        let mut rendu = 0;
        let mut n = 0;
        for (c, taille) in &self.experts {
            let assez = rendu >= manque || (rendu >= minimum && rendu + taille > ram);
            if (assez && n >= min) || n >= COUCHES_MAX {
                break;
            }
            rendu += taille;
            n = c + 1;
        }
        n
    }

    /// Pour les tests des autres crates.
    #[doc(hidden)]
    pub fn experts_factices(&mut self, couches: u32, taille: u64) {
        self.experts = (0..couches).map(|c| (c, taille)).collect();
    }

    /// Mémoire vive qu'il faut pour faire tourner ce modèle sur le processeur seul (octets).
    /// La table par couche d'E4B, lue sur le disque à la demande, n'y est pas.
    pub fn ram_sur_processeur(&self) -> u64 {
        self.carte + self.mots + self.experts.values().sum::<u64>()
    }

    /// Mémoire rendue à la carte par les experts des `n` premières couches (octets).
    pub fn experts_des_couches(&self, n: u32) -> usize {
        self.experts.range(..n).map(|(_, t)| *t).sum::<u64>() as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tailles du cœur Gemma 4 26B (12,4 Go, 30 couches, table des mots partagée).
    fn gemma4() -> Poids {
        let mut p = Poids::default();
        p.compter("token_embd.weight", 600 * MO, 30);
        for c in 0..30 {
            p.compter(&format!("blk.{c}.attn_q.weight"), 48 * MO, 30);
            p.compter(&format!("blk.{c}.ffn_gate_up_exps.weight"), 345 * MO, 30);
        }
        p
    }

    /// Ordres de grandeur de Qwen4-35B-A3B IQ3_XXS, table de n-grammes comprise.
    fn qwen4() -> Poids {
        let mut p = Poids::default();
        p.compter("output.weight", 280 * MO, 40);
        p.compter("token_embd.weight", 200 * MO, 40);
        p.compter("per_layer_token_embd.weight", 11_000 * MO, 40);
        for c in 0..41 {
            p.compter(&format!("blk.{c}.attn_qkv_gate.weight"), 40 * MO, 40);
            p.compter(&format!("blk.{c}.ffn_gate_exps.weight"), 200 * MO, 40);
            p.compter(&format!("blk.{c}.ffn_down_exps.weight"), 110 * MO, 40);
        }
        p
    }

    fn couches(p: &Poids, libre_mo: u64) -> u32 {
        p.couches_en_ram(Some((libre_mo * MO) as usize), None, 0, 0)
    }

    #[test]
    fn experts_en_ram_seulement_s_il_le_faut() {
        let g = gemma4();
        // Bureau et fenêtre ouverts, sans navigateur : tout tient sur la carte.
        assert_eq!(couches(&g, 14_400), 0);
        // Avec un navigateur (~750 Mo) : quelques couches en RAM.
        assert_eq!(couches(&g, 13_420), 4);
        // Pas de carte : jamais.
        assert_eq!(g.couches_en_ram(None, None, 0, COUCHES_FRAIS), 0);
        assert_eq!(g.experts_des_couches(4), (4 * 345 * MO) as usize);

        // L'assistant n'envoie jamais la première couche en RAM ; il en ajoute s'il y en a déjà.
        let avec =
            |libre: u64| g.couches_en_ram(Some((libre * MO) as usize), None, PLACE_ASSISTANT, 0);
        assert_eq!(avec(14_400), 0);
        assert_eq!(avec(13_420), 5);

        // Mode frais : jamais tout sur la carte, et pas plus de couches tant que ça tient.
        let frais = |libre: u64, ram: u64| {
            let mo = |n: u64| Some((n * MO) as usize);
            g.couches_en_ram(mo(libre), mo(ram), PLACE_ASSISTANT, COUCHES_FRAIS)
        };
        assert_eq!(frais(20_000, 8_000), 3);
        assert_eq!(frais(14_400, 8_000), 3);
        assert_eq!(frais(13_420, 8_000), 5);
        assert_eq!(frais(14_400, 1_000), 3);

        // Peu de mémoire vive : le strict nécessaire, pas l'aise.
        let ram = |mo: u64| {
            g.couches_en_ram(Some((13_420 * MO) as usize), Some((mo * MO) as usize), 0, 0)
        };
        assert_eq!(ram(8_000), 4);
        assert_eq!(ram(2_100), 3);

        let q = qwen4();
        assert!(g.table_partagee() && !q.table_partagee());
        assert_eq!(q.experts.len(), 40, "la couche MTP ne compte pas");
        assert_eq!(couches(&q, 24_000), 0);
        let n = couches(&q, 14_500);
        assert!((4..=8).contains(&n), "{n}");
        assert_eq!(couches(&q, 6_000), COUCHES_MAX);
    }

    #[test]
    fn modele_dense_laisse_a_llama_cpp() {
        let mut p = Poids::default();
        p.compter("blk.0.ffn_up.weight", 8_000 * MO, u32::MAX);
        assert_eq!(couches(&p, 4_000), 0);
        assert_eq!(p.couches_en_ram(Some(1 << 33), None, 0, 3), 0);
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
