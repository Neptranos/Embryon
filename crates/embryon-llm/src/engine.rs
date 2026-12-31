//! Chargement des modèles et mesures de vitesse.

use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::OnceLock;
use std::time::Instant;

use anyhow::{bail, Context, Result};
use llama_cpp_2::context::params::{KvCacheType, LlamaContextParams};
use llama_cpp_2::context::LlamaContext;
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::params::LlamaModelParams;
use llama_cpp_2::model::LlamaModel;
use llama_cpp_2::sampling::LlamaSampler;
use llama_cpp_2::token::LlamaToken;
use llama_cpp_2::{list_llama_ggml_backend_devices, LlamaBackendDeviceType};
use serde::Serialize;

use crate::format::Famille;
use crate::placement::{ExpertsRam, Poids};

/// Architecture de Qwen4 dans les fichiers GGUF.
const ARCH_QWEN4: &str = "qwen4exp";

/// Une carte de calcul vue par llama.cpp.
#[derive(Debug, Clone, Serialize)]
pub struct DeviceInfo {
    /// Nom interne, par ex. « Vulkan0 ».
    pub name: String,
    /// Description, par ex. « AMD Radeon RX 6900 XT ».
    pub description: String,
    /// Backend : « Vulkan », « CPU »…
    pub backend: String,
    /// Mémoire totale en octets.
    pub memory_total: usize,
    /// Mémoire libre en octets.
    pub memory_free: usize,
    /// Vrai pour une carte graphique (dédiée ou intégrée).
    pub is_gpu: bool,
}

/// Options de chargement d'un modèle.
#[derive(Debug, Clone)]
pub struct LoadOptions {
    /// Couches envoyées au GPU (999 = toutes).
    pub n_gpu_layers: u32,
    /// Couches dont les experts MoE restent en mémoire vive.
    pub experts_ram: ExpertsRam,
    /// Laisser le fichier sur le disque et n'en garder en mémoire que ce qui sert. Seulement
    /// pour un modèle sans couche sur la carte : Windows peut alors reprendre cette mémoire.
    pub sur_disque: bool,
}

impl Default for LoadOptions {
    fn default() -> Self {
        Self {
            n_gpu_layers: 999,
            experts_ram: ExpertsRam::Aucune,
            sur_disque: false,
        }
    }
}

/// Taille des lots de lecture. 512 tokens prenaient 200 à 300 Mo de plus sur la carte pour la
/// même vitesse d'écriture (mesuré le 25/12). Une image doit tenir dans un seul lot, sinon
/// le modèle 26B la lit en morceaux qui ne se voient pas : d'où 280 (le budget d'une image),
/// arrondi au-dessus.
pub(crate) const LOT: u32 = 288;
/// `EMBRYON_LOT` l'agrandit pour un essai : moins de recopies des experts restés en RAM.
fn lot() -> u32 {
    std::env::var("EMBRYON_LOT")
        .ok()
        .and_then(|v| v.trim().parse::<u32>().ok())
        .map_or(LOT, |n| n.clamp(LOT, 1024))
}
/// Budget d'une image, en tokens (Gemma 4 : 70, 140, 280, 560 ou 1120).
pub(crate) const TOKENS_IMAGE: i32 = 280;

/// Options d'une session (contexte llama.cpp).
#[derive(Debug, Clone)]
pub struct SessionOptions {
    /// Taille du contexte en tokens.
    pub n_ctx: u32,
    /// Taille des lots pour lire le prompt.
    pub n_batch: u32,
    /// Fils CPU (0 = automatique : 4 pour écrire, tous les cœurs physiques pour lire).
    pub n_threads: i32,
    /// Pouvoir lire les probabilités de tous les tokens d'un lot, et non du dernier seul
    /// ([`ChatSession::perte`](crate::ChatSession::perte)) : ~280 Mo de plus sur la carte.
    pub toutes_sorties: bool,
}

impl Default for SessionOptions {
    fn default() -> Self {
        Self {
            n_ctx: 8192,
            n_batch: lot(),
            n_threads: 0,
            toutes_sorties: false,
        }
    }
}

/// Tokens d'un lot dont on lit la suite probable : le dernier, et ceux d'un prédicteur.
const SORTIES: u32 = 4;

/// Numéro de la couche du modèle dont ce nœud est la sortie (« l_out-12 »).
fn fin_de_couche(t: *mut llama_cpp_sys_2::ggml_tensor) -> Option<u32> {
    // SAFETY: llama.cpp donne un nœud valide de son calcul, le temps de cet appel.
    let nom = unsafe { &(*t).name };
    if !nom.iter().zip(b"l_out-").all(|(a, b)| *a as u8 == *b) {
        return None;
    }
    let chiffres = nom[6..].iter().map(|c| *c as u8);
    chiffres
        .take_while(u8::is_ascii_digit)
        .map(|c| u32::from(c - b'0'))
        .reduce(|n, c| n * 10 + c)
}

impl SessionOptions {
    pub(crate) fn to_params(&self) -> LlamaContextParams {
        // ------------------------------------------------------------------
        //  Mémoire du contexte (mesuré sur la RX 6900 XT, 16/12) :
        //  - swa_full(false) : les couches à fenêtre glissante de Gemma 4 ne
        //    gardent que leur fenêtre (1024) au lieu de tout le contexte
        //    (8K : ~1,6 Go économisés). Sans effet sur Embryon, qui ne fait
        //    qu'ajouter à la conversation, la vider ou la sauver en entier.
        //  - cache KV en q8_0 (moitié moins de VRAM, perte négligeable).
        //  - n_outputs_max : sans lui, llama.cpp réserve de quoi noter les 262 144
        //    mots possibles pour CHAQUE token du lot, alors qu'on ne lit que le
        //    dernier (E2B, lots de 288 : 325 Mo de calcul au lieu de 43).
        // ------------------------------------------------------------------
        let mut p = LlamaContextParams::default()
            .with_n_ctx(NonZeroU32::new(self.n_ctx))
            .with_n_batch(self.n_batch)
            .with_n_ubatch(self.n_batch)
            .with_n_outputs_max(if self.toutes_sorties { 0 } else { SORTIES })
            .with_swa_full(false)
            .with_type_k(KvCacheType::Q8_0)
            .with_type_v(KvCacheType::Q8_0)
            .with_n_threads_batch(coeurs_physiques());
        if self.n_threads > 0 {
            p = p
                .with_n_threads(self.n_threads)
                .with_n_threads_batch(self.n_threads);
        }
        // Ne coûte rien tant que la lecture n'est pas dosée (chaleur.rs).
        if crate::chaleur::par_couches() {
            p = p
                .with_eval_callback(|t, avant| crate::chaleur::tranche(|| fin_de_couche(t), avant));
        }
        p
    }
}

/// Résultat d'une mesure de vitesse.
#[derive(Debug, Clone, Serialize)]
pub struct BenchResult {
    /// Fichier du modèle.
    pub model: String,
    /// Taille du modèle en octets.
    pub model_size: u64,
    /// Nombre de paramètres.
    pub n_params: u64,
    /// Temps de chargement en secondes.
    pub load_s: f64,
    /// Tokens de prompt lus.
    pub prompt_tokens: usize,
    /// Vitesse de lecture du prompt (tokens/s).
    pub prompt_tps: f64,
    /// Tokens générés.
    pub gen_tokens: usize,
    /// Vitesse de génération (tokens/s).
    pub gen_tps: f64,
    /// Mémoire GPU libre avant le chargement (octets), si connue.
    pub gpu_free_before: Option<usize>,
    /// Mémoire GPU libre une fois le contexte créé (octets), si connue.
    pub gpu_free_after: Option<usize>,
}

/// Note dans le journal la raison donnée par le moteur quand il arrête tout le programme
/// (mémoire de la carte épuisée, par exemple) : le processus meurt juste après.
pub fn noter_arrets() {
    unsafe extern "C" fn noter(message: *const std::os::raw::c_char) {
        if !message.is_null() {
            // SAFETY : ggml donne une chaîne C valide pendant l'appel.
            let m = unsafe { std::ffi::CStr::from_ptr(message) };
            tracing::error!("arrêt du moteur : {}", m.to_string_lossy());
        }
    }
    // SAFETY : fonction statique, valable tout le programme.
    unsafe {
        llama_cpp_sys_2::ggml_set_abort_callback(Some(noter));
    }
}

/// Vitesse mesurée à un remplissage donné du contexte.
#[derive(Debug, Clone, Serialize)]
pub struct Palier {
    /// Tokens déjà dans le contexte au moment d'écrire.
    pub remplissage: usize,
    /// Tokens lus depuis le palier précédent.
    pub lus: usize,
    /// Vitesse de lecture de ces tokens (tokens/s).
    pub lecture_tps: f64,
    /// Vitesse d'écriture à ce remplissage (tokens/s).
    pub ecriture_tps: f64,
    /// Mémoire GPU libre à ce moment (octets), si connue.
    pub gpu_libre: Option<usize>,
}

/// Point d'entrée : initialise llama.cpp une seule fois par processus. Un second moteur
/// (coffre refermé puis rouvert) reprend le même.
pub struct Engine {
    backend: &'static LlamaBackend,
}

impl Engine {
    /// Initialise llama.cpp. `verbose` (seul le premier appel compte) envoie ses journaux
    /// vers `tracing`.
    pub fn new(verbose: bool) -> Result<Self> {
        static BACKEND: OnceLock<std::result::Result<LlamaBackend, String>> = OnceLock::new();
        BACKEND
            .get_or_init(|| {
                LlamaBackend::builder()
                    .with_void_logging(!verbose)
                    .init()
                    .map_err(|e| e.to_string())
            })
            .as_ref()
            .map(|backend| Self { backend })
            .map_err(|e| anyhow::anyhow!("initialisation de llama.cpp : {e}"))
    }

    /// Liste les cartes de calcul disponibles.
    pub fn devices(&self) -> Vec<DeviceInfo> {
        list_llama_ggml_backend_devices(self.backend)
            .into_iter()
            .map(|d| DeviceInfo {
                is_gpu: matches!(
                    d.device_type,
                    LlamaBackendDeviceType::Gpu | LlamaBackendDeviceType::IntegratedGpu
                ),
                name: d.name,
                description: d.description,
                backend: d.backend,
                memory_total: d.memory_total,
                memory_free: d.memory_free,
            })
            .collect()
    }

    /// Mémoire libre sur la première carte graphique : celle que compte Windows, tous
    /// programmes compris, sinon celle qu'annonce Vulkan, moins [`ECART_WINDOWS`].
    pub fn gpu_free_memory(&self) -> Option<usize> {
        self.devices()
            .into_iter()
            .find(|d| d.is_gpu)
            // Carte débordée (un autre programme a pris la place) : ggml calcule « budget moins
            // occupé » sans signe, et le résultat devient gigantesque.
            .map(|d| {
                if d.memory_free > d.memory_total {
                    0
                } else if let Some(o) = embryon_core::carte::occupee() {
                    d.memory_free.min(d.memory_total.saturating_sub(o))
                } else if cfg!(windows) {
                    d.memory_free.saturating_sub(ECART_WINDOWS)
                } else {
                    d.memory_free
                }
            })
    }

    /// Charge un modèle GGUF.
    pub fn load(&self, path: &Path, opts: &LoadOptions) -> Result<Model<'_>> {
        if !path.is_file() {
            bail!(
                "modèle introuvable : {}\n→ lance scripts\\windows\\installer.ps1 pour le télécharger, \
                 ou corrige le chemin dans embryon.toml",
                path.display()
            );
        }
        let started = Instant::now();
        let couches = match opts.experts_ram {
            ExpertsRam::Couches(n) => n,
            ExpertsRam::Auto if opts.n_gpu_layers > 0 => Poids::lire(path).map_or(0, |p| {
                p.couches_en_ram(self.gpu_free_memory(), ram_libre(), 0, 0)
            }),
            _ => 0,
        };
        // Pas de fichier projeté en mémoire (mmap) : sous Windows, llama.cpp ne sait pas rendre
        // les pages déjà copiées sur la carte, et ~11 Go de RAM restaient occupés sur 16
        // (mesuré le 25/12 : 350 Mo disponibles, en 16K comme en 32K).
        let mut params = LlamaModelParams::default()
            .with_n_gpu_layers(opts.n_gpu_layers)
            .with_use_mmap(opts.sur_disque && opts.n_gpu_layers == 0);
        if opts.n_gpu_layers == 0 {
            // Même sans aucune couche sur la carte, llama.cpp y réserve de quoi calculer et
            // prend sa RAM au pilote Vulkan : autant de place en moins pour le cœur.
            params = params.with_devices(self.backend, &[])?;
        } else {
            // Vers la carte, la lecture ordinaire envoie le modèle par morceaux de 1 Mio, et le
            // pilote ne rend les ordres d'envoi qu'à la fin : ~13 000 pour 13 Go, et ~720 Mo pris
            // en trop pendant le chargement (30/12). Par morceaux de 64 Mio, il en faut ~20 fois
            // moins. Le fichier ne passe plus non plus par le cache de Windows.
            params = params.with_direct_io();
        }
        let mut params = pin!(params);
        // À garder en vie jusqu'au chargement : llama.cpp n'en retient que l'adresse.
        let choisies = couches_choisies(couches, std::env::var("EMBRYON_COUCHES_LISTE").ok());
        let motif = motif_couches(&choisies);
        if opts.experts_ram == ExpertsRam::Toutes {
            params.as_mut().add_cpu_moe_override();
        } else if let Some(m) = &motif {
            tracing::info!("experts de {couches} couches en RAM : {choisies:?}");
            params.as_mut().add_cpu_buft_override(m);
        }
        // Gemma lit et écrit avec la même table de mots. llama.cpp la garde deux fois : sur la carte pour
        // écrire, en mémoire vive pour lire (748 Mo). Celle de la carte sert aux deux.
        let en_double = opts.n_gpu_layers >= 99
            && std::env::var_os("EMBRYON_MOTS_EN_RAM").is_none()
            && Poids::lire(path).is_some_and(|p| p.table_partagee());
        if en_double
            && params
                .as_mut()
                .add_gpu_buft_override(c"^token_embd\\.weight$")
        {
            tracing::info!("table des mots : une seule copie, sur la carte");
        }
        let model = LlamaModel::load_from_file(self.backend, path, &params)
            .with_context(|| format!("chargement de {}", path.display()))?;
        Ok(Model {
            engine: self,
            model,
            path: path.to_path_buf(),
            load_s: started.elapsed().as_secs_f64(),
        })
    }
}

/// Cœurs physiques du processeur : au-delà, les calculs se gênent. Sans ce réglage, llama.cpp
/// n'en prend que 4.
pub(crate) fn coeurs_physiques() -> i32 {
    static N: OnceLock<i32> = OnceLock::new();
    *N.get_or_init(|| sysinfo::System::physical_core_count().map_or(4, |n| n.clamp(1, 16) as i32))
}

/// Mémoire vive disponible, en octets (cache de fichiers récupérable compris).
pub fn ram_libre() -> Option<usize> {
    let mut s = sysinfo::System::new();
    s.refresh_memory();
    Some(s.available_memory() as usize).filter(|&m| m > 0)
}

/// Le pilote annonce plus de place que Windows n'en voit : 1 102 Mo contre 876 le 30/12.
const ECART_WINDOWS: usize = 600 << 20;

/// Taille du contexte selon la mémoire libre de la carte **une fois le modèle chargé**.
/// Mesuré sur la RX 6900 XT le 30/12 : ouvrir 32K prend 696 Mo, le premier calcul 252 de plus et
/// la première minute de conversation une centaine. Il doit rester 800 Mo : une carte pleine fait
/// tomber le pilote. Le placement des couches ([`crate::placement`]) vise cette place avant
/// le chargement ; les paliers ne servent que s'il n'a pas pu la faire. Le contexte passe avant l'assistant
/// d'écriture : se souvenir de la discussion compte plus que la vitesse. L'agent rend ou
/// reprend de la place ensuite, selon ce qui est libre. Passer de 32K à 24K ne rend
/// que 90 Mo (mesuré le 30/12) : 32K dès que possible.
/// `None` (pas de carte) : la taille sûre.
pub fn taille_auto(libre: Option<usize>) -> u32 {
    const MO: usize = 1 << 20;
    match libre {
        Some(l) if l >= 1_850 * MO => 32_768,
        Some(l) if l >= 1_760 * MO => 24_576,
        Some(l) if l >= 1_670 * MO => 16_384,
        _ => 8_192,
    }
}

/// Les `n` premières couches, ou, pour comparer, `n` couches de `liste` (« 0,10,20 ») : réparties
/// dans le modèle, leur recopie laisserait la carte souffler plusieurs fois par lot (à mesurer).
fn couches_choisies(n: u32, liste: Option<String>) -> Vec<u32> {
    let voulues: Option<std::collections::BTreeSet<u32>> =
        liste.and_then(|l| l.split(',').map(|c| c.trim().parse().ok()).collect());
    match voulues {
        Some(v) if v.len() == n as usize => v.into_iter().collect(),
        _ => (0..n).collect(),
    }
}

fn motif_couches(couches: &[u32]) -> Option<std::ffi::CString> {
    if couches.is_empty() {
        return None;
    }
    let v: Vec<String> = couches.iter().map(u32::to_string).collect();
    std::ffi::CString::new(format!(
        r"blk\.({})\.ffn_(up|down|gate|gate_up)_(ch|)exps",
        v.join("|")
    ))
    .ok()
}

/// Un modèle chargé en mémoire.
pub struct Model<'e> {
    engine: &'e Engine,
    pub(crate) model: LlamaModel,
    path: PathBuf,
    load_s: f64,
}

impl<'e> Model<'e> {
    /// Chemin du fichier GGUF.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Temps de chargement en secondes.
    pub fn load_seconds(&self) -> f64 {
        self.load_s
    }

    /// Architecture déclarée dans le GGUF (par ex. « gemma4 »).
    pub fn architecture(&self) -> String {
        self.model
            .meta_val_str("general.architecture")
            .unwrap_or_else(|_| "inconnue".into())
    }

    /// Famille du modèle : dit comment lui parler.
    pub fn famille(&self) -> Famille {
        let jinja = self.model.meta_val_str("tokenizer.chat_template").ok();
        Famille::reconnaitre(&self.architecture(), jinja.as_deref())
    }

    /// Tokens lus d'un coup : 256 au plus pour Qwen4 (réglage mesuré, moins de mémoire
    /// de calcul sur la carte).
    pub(crate) fn taille_lot(&self, opts: &SessionOptions) -> u32 {
        if self.architecture() == ARCH_QWEN4 {
            opts.n_batch.min(256)
        } else {
            opts.n_batch
        }
    }

    /// Taille en octets et nombre de paramètres.
    pub fn size_and_params(&self) -> (u64, u64) {
        (self.model.size(), self.model.n_params())
    }

    /// Taille de contexte à utiliser : celle demandée, ou (0) la plus grande qui tient
    /// sans risque sur la carte graphique.
    pub fn taille_contexte(&self, demandee: u32) -> u32 {
        if demandee > 0 {
            return demandee;
        }
        let libre = self.engine.gpu_free_memory();
        let n = taille_auto(libre).min(self.model.n_ctx_train().max(512));
        tracing::info!("contexte : {n} tokens (mémoire libre : {libre:?})");
        n
    }

    /// Plus grand contexte pour lequel le modèle est fait.
    pub fn contexte_entraine(&self) -> u32 {
        self.model.n_ctx_train()
    }

    /// Mémoire libre sur la carte graphique.
    pub fn memoire_libre(&self) -> Option<usize> {
        self.engine.gpu_free_memory()
    }

    pub(crate) fn backend(&self) -> &LlamaBackend {
        self.engine.backend
    }

    pub(crate) fn new_context(&self, opts: &SessionOptions) -> Result<LlamaContext<'_>> {
        let opts = SessionOptions {
            n_batch: self.taille_lot(opts),
            ..opts.clone()
        };
        self.model
            .new_context(self.engine.backend, opts.to_params())
            .context("création du contexte (VRAM insuffisante ? baisse n_ctx)")
    }

    // ------------------------------------------------------------------------
    //  COURBE : vitesse selon le remplissage du contexte, en un seul chargement
    // ------------------------------------------------------------------------
    /// Remplit le contexte palier par palier et mesure la vitesse à chacun.
    /// `gen_tokens` tokens sont écrits à chaque palier et restent dans le contexte.
    pub fn courbe(
        &self,
        opts: &SessionOptions,
        paliers: &[usize],
        gen_tokens: usize,
        mut a_chaque: impl FnMut(&Palier),
    ) -> Result<Vec<Palier>> {
        let mut ctx = self.new_context(opts)?;
        let n_batch = opts.n_batch as usize;
        let max = paliers.iter().copied().max().unwrap_or(0);
        if max + gen_tokens + 1 > opts.n_ctx as usize {
            bail!(
                "palier de {max} tokens trop grand pour un contexte de {}",
                opts.n_ctx
            );
        }
        let text = "Embryon apprend chaque nuit à partir de ce qu'il a vécu dans la journée. \
                    Il range ses souvenirs, repère ses lacunes et prépare de nouveaux experts. "
            .repeat(max / 20 + 2);
        let tokens = self.model.vocab().tokenize(text.as_bytes(), true, false);

        let mut batch = LlamaBatch::new(n_batch, 1);
        let mut sampler = LlamaSampler::greedy();
        let mut pos = 0usize;
        let mut res = Vec::new();
        for &palier in paliers {
            if palier <= pos || palier > tokens.len() {
                continue;
            }
            // 1) Lecture jusqu'au palier, par lots.
            let debut = pos;
            let t0 = Instant::now();
            for lot in tokens[debut..palier].chunks(n_batch) {
                batch.clear();
                for (i, &tok) in lot.iter().enumerate() {
                    batch.add(tok, (pos + i) as i32, &[0], i + 1 == lot.len())?;
                }
                ctx.decode(&mut batch).context("décodage du prompt")?;
                pos += lot.len();
            }
            ctx.synchronize();
            let lecture_s = t0.elapsed().as_secs_f64();
            // 2) Écriture, token par token.
            let mut idx = batch.n_tokens() - 1;
            let t1 = Instant::now();
            for _ in 0..gen_tokens {
                let tok = sampler.sample(&ctx, idx);
                batch.clear();
                batch.add(tok, pos as i32, &[0], true)?;
                ctx.decode(&mut batch)
                    .context("décodage pendant la génération")?;
                pos += 1;
                idx = 0;
            }
            ctx.synchronize();
            let p = Palier {
                remplissage: palier,
                lus: palier - debut,
                lecture_tps: (palier - debut) as f64 / lecture_s.max(1e-9),
                ecriture_tps: gen_tokens as f64 / t1.elapsed().as_secs_f64().max(1e-9),
                gpu_libre: self.engine.gpu_free_memory(),
            };
            a_chaque(&p);
            res.push(p);
        }
        Ok(res)
    }

    /// Mesure la vitesse de lecture du prompt et de génération.
    pub fn bench(
        &self,
        opts: &SessionOptions,
        prompt_tokens: usize,
        gen_tokens: usize,
        gpu_free_before: Option<usize>,
    ) -> Result<BenchResult> {
        let mut ctx = self.new_context(opts)?;
        let gpu_free_after = self.engine.gpu_free_memory();
        let n_batch = self.taille_lot(opts) as usize;
        if prompt_tokens + gen_tokens + 1 > opts.n_ctx as usize {
            bail!(
                "prompt + génération dépassent le contexte ({} tokens)",
                opts.n_ctx
            );
        }

        // Prompt de test : un paragraphe français répété jusqu'à la longueur voulue.
        let text = "Embryon apprend chaque nuit à partir de ce qu'il a vécu dans la journée. \
                    Il range ses souvenirs, repère ses lacunes et prépare de nouveaux experts. "
            .repeat(prompt_tokens / 20 + 2);
        let mut tokens = self.model.vocab().tokenize(text.as_bytes(), true, false);
        tokens.truncate(prompt_tokens.max(1));

        // 1) Lecture du prompt, par lots.
        let mut batch = LlamaBatch::new(n_batch, 1);
        let t0 = Instant::now();
        for (chunk_idx, chunk) in tokens.chunks(n_batch).enumerate() {
            batch.clear();
            let last = chunk.len() - 1;
            for (i, &tok) in chunk.iter().enumerate() {
                let pos = (chunk_idx * n_batch + i) as i32;
                batch.add(tok, pos, &[0], i == last)?;
            }
            ctx.decode(&mut batch).context("décodage du prompt")?;
        }
        // Le calcul Vulkan est asynchrone : sans cette attente, le dernier lot n'est pas
        // compté dans la lecture (512 tokens « lus » à 4 294 t/s) et il fausse l'écriture.
        ctx.synchronize();
        let prompt_s = t0.elapsed().as_secs_f64();

        // 2) Génération, token par token (gloutonne, sans arrêt sur fin de texte
        //    pour toujours mesurer le même nombre de tokens).
        let mut sampler = LlamaSampler::greedy();
        let mut last_idx = batch.n_tokens() - 1;
        let t1 = Instant::now();
        for pos in (tokens.len() as i32..).take(gen_tokens) {
            let tok: LlamaToken = sampler.sample(&ctx, last_idx);
            sampler.accept(tok);
            batch.clear();
            batch.add(tok, pos, &[0], true)?;
            ctx.decode(&mut batch)
                .context("décodage pendant la génération")?;
            last_idx = 0;
        }
        ctx.synchronize();
        let gen_s = t1.elapsed().as_secs_f64();

        let (model_size, n_params) = self.size_and_params();
        Ok(BenchResult {
            model: self
                .path
                .file_name()
                .map(|f| f.to_string_lossy().into_owned())
                .unwrap_or_default(),
            model_size,
            n_params,
            load_s: self.load_s,
            prompt_tokens: tokens.len(),
            prompt_tps: tokens.len() as f64 / prompt_s.max(1e-9),
            gen_tokens,
            gen_tps: gen_tokens as f64 / gen_s.max(1e-9),
            gpu_free_before,
            gpu_free_after,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{couches_choisies, motif_couches, taille_auto};

    #[test]
    fn motif_des_couches() {
        assert_eq!(
            motif_couches(&couches_choisies(3, None))
                .unwrap()
                .to_str()
                .unwrap(),
            r"blk\.(0|1|2)\.ffn_(up|down|gate|gate_up)_(ch|)exps"
        );
        let l = |n, t: &str| couches_choisies(n, Some(t.into()));
        assert_eq!(l(3, "20, 0,10"), [0, 10, 20]);
        // Pas le bon nombre, ou illisible : les premières.
        assert_eq!(l(2, "0,10,20"), [0, 1]);
        assert_eq!(l(2, "a,b"), [0, 1]);
    }

    #[test]
    fn taille_du_contexte() {
        assert_eq!(taille_auto(None), 8192);
        assert_eq!(taille_auto(Some(1 << 30)), 8192);
        assert_eq!(taille_auto(Some(1_700 << 20)), 16_384);
        assert_eq!(taille_auto(Some(6 << 30)), 32_768);
        // Ouvrir 32K et s'en servir prend environ 1 050 Mo : il doit rester 800 Mo réels.
        assert_eq!(taille_auto(Some(1_900 << 20)), 32_768);
        assert_eq!(taille_auto(Some(1_800 << 20)), 24_576);
    }
}
