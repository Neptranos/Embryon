//! Configuration d'Embryon (fichier TOML).
//!
//! Ordre de recherche du fichier :
//! 1. le chemin passé avec `--config` ;
//! 2. la variable d'environnement `EMBRYON_CONFIG` ;
//! 3. `embryon.toml` dans le dossier courant ;
//! 4. `embryon.toml` dans le dossier des données (`EMBRYON_HOME`) ;
//! 5. `%APPDATA%\Embryon\embryon.toml` (Windows).
//!
//! Si aucun fichier n'existe, les valeurs par défaut sont utilisées : elles
//! correspondent aux modèles téléchargés par `scripts/windows/installer.ps1`.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// Témoin du cœur retenu par la comparaison « sans censure » (dans le dossier des modèles).
pub const COEUR_CHOISI: &str = "coeur-choisi.txt";

/// Modèle de base du cœur, au choix : Embryon marche avec l'un comme avec l'autre.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Coeur {
    /// Gemma 4 26B-A4B (Google).
    #[default]
    Gemma4,
    /// Qwen4-35B-A3B (Alibaba).
    Qwen4,
}

impl Coeur {
    /// Fichiers de ce cœur (noms donnés par `scripts/windows/installer.ps1`).
    pub fn modele(self) -> ModelSpec {
        let (file, mmproj, assistant) = match self {
            Self::Gemma4 => (
                "gemma-4-26B-A4B-it-UD-Q3_K_XL.gguf",
                "mmproj-gemma-4-26B-A4B-it-F16.gguf",
                Some("mtp-gemma-4-26B-A4B-it.gguf"),
            ),
            // En deux morceaux : le second (table de n-grammes) est lu sur le disque.
            Self::Qwen4 => (
                "Qwen4-35B-A3B-GSQ-RCO-IQ3_XXS-00001-of-00002.gguf",
                "mmproj-Qwen4-35B-A3B-BF16.gguf",
                None,
            ),
        };
        ModelSpec {
            file: file.into(),
            mmproj: Some(mmproj.into()),
            assistant: assistant.map(Into::into),
            ..ModelSpec::default()
        }
    }

    /// Lit « gemma4 » ou « qwen4 ».
    pub fn lire(s: &str) -> Result<Self> {
        match s.trim().to_lowercase().as_str() {
            "gemma4" => Ok(Self::Gemma4),
            "qwen4" => Ok(Self::Qwen4),
            autre => anyhow::bail!("cœur inconnu : « {autre} » (choix : gemma4, qwen4)"),
        }
    }
}

/// Un modèle GGUF et ses réglages de chargement.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ModelSpec {
    /// Fichier GGUF, relatif à `models_dir` ou absolu.
    pub file: PathBuf,
    /// Nombre de couches envoyées au GPU (999 = toutes).
    pub n_gpu_layers: u32,
    /// Taille du contexte en tokens (0 = la plus grande qui tient sur la carte).
    pub n_ctx: u32,
    /// Réflexion avant de répondre aux demandes difficiles : tokens au plus (0 = jamais).
    pub reflexion: u32,
    /// Elle juge elle-même si une demande mérite de réfléchir, au lieu de se fier à des mots clés.
    /// À l'essai : éteint tant que l'examen n'a pas montré un gain.
    pub reflexion_jugee: bool,
    /// Réflexion visée au plus, en secondes, à la vitesse du moment (0 = seulement `reflexion`).
    pub reflexion_secondes: u32,
    /// Garder tous les poids des experts MoE en RAM plutôt qu'en VRAM.
    pub moe_on_cpu: bool,
    /// Nombre de couches dont les experts restent en RAM ; absent : choisi selon la place
    /// libre sur la carte (un navigateur ouvert, par exemple).
    pub moe_couches_ram: Option<u32>,
    /// Projecteur d'images (`mmproj`) : permet au modèle de lire des images.
    pub mmproj: Option<PathBuf>,
    /// Petit modèle qui devine les tokens du cœur pour écrire plus vite (facultatif : chargé
    /// seulement s'il est là et si la carte garde assez de place).
    pub assistant: Option<PathBuf>,
    /// Laisser toujours les experts de quelques couches en RAM et y garder la place de
    /// l'assistant : la carte chauffe bien moins en écrivant (choix de Jérémie, 30/12). Éteint :
    /// tout sur la carte dès que ça tient, plus rapide et bien plus chaud.
    pub mode_frais: bool,
    /// À l'essai, éteint : quand ses programmes remplissent la carte, leur garder environ 2 Go
    /// d'avance (plus de couches en RAM, assistant rendu) au lieu de réagir quand elle est pleine.
    pub mode_travail: bool,
}

impl Default for ModelSpec {
    fn default() -> Self {
        Self {
            file: PathBuf::new(),
            n_gpu_layers: 999,
            n_ctx: 0,
            reflexion: 2048,
            reflexion_jugee: false,
            reflexion_secondes: 0,
            moe_on_cpu: false,
            moe_couches_ram: None,
            mmproj: None,
            assistant: None,
            mode_frais: true,
            mode_travail: false,
        }
    }
}

/// Réglages de l'entraînement LoRA (outils QVAC Fabric en Vulkan).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TrainingConfig {
    /// Dossier contenant `llama-finetune-lora.exe` (compilé par le script d'installation).
    pub fabric_bin_dir: PathBuf,
    /// Modèle de base pour les experts LoRA entraînés en local.
    pub base_model: PathBuf,
    /// Dossier où ranger les adaptateurs LoRA produits.
    pub adapters_dir: PathBuf,
}

impl Default for TrainingConfig {
    fn default() -> Self {
        let home = default_home();
        Self {
            fabric_bin_dir: home.join("outils").join("qvac-fabric").join("bin"),
            base_model: PathBuf::from("gemma-4-E2B-it-Q8_0.gguf"),
            adapters_dir: home.join("experts"),
        }
    }
}

/// Évolution autonome (phase 5) : experts créés, affinés, fusionnés, retirés la nuit.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct EvolutionConfig {
    /// Évoluer seul pendant les temps morts (fenêtre ouverte, coffre ouvert).
    pub active: bool,
    /// Modèle de base des experts (vide = `[training].base_model`).
    pub base: PathBuf,
    /// Dossier des exercices de code (MBPP, HumanEval…).
    pub exercices_dir: PathBuf,
    /// Heures (locales) entre lesquelles Embryon peut évoluer seul : de `nuit_debut` à `nuit_fin`.
    pub nuit_debut: u32,
    pub nuit_fin: u32,
    /// Minutes sans aucun message avant de commencer.
    pub inactivite_min: u64,
    /// Durée maximale d'une séance (minutes).
    pub duree_max_min: u64,
    /// Exercices de code tentés par séance.
    pub exercices: usize,
    /// Exercices du banc de code (mesure avant / après).
    pub banc_code: usize,
    /// Exemples vérifiés pour créer un expert.
    pub seuil_creation: usize,
    /// Nouveaux exemples pour affiner un expert.
    pub seuil_affinage: usize,
    /// Entraînements par séance.
    pub entrainements_max: usize,
    /// Rang des adaptateurs LoRA.
    pub rang: u32,
    /// Passes sur les données.
    pub epoques: u32,
    /// Contexte d'entraînement.
    pub ctx_entrainement: u32,
    /// Gain minimal au banc pour garder une nouvelle version.
    pub marge: f64,
    /// Couches du modèle de base sur la carte graphique (999 = toutes, 0 = processeur).
    pub n_gpu_layers: u32,
    /// Fonctions réunies dans un fichier « retrouver le bug » (compréhension de code long).
    pub fichier_fonctions: usize,
    /// Veille de nuit : se renseigner sur les sujets nouveaux de la journée (lecture
    /// seule sur le web), fiche rangée dans la base de savoir.
    pub veille: bool,
    /// Nombre maximal de sujets par nuit. 0 = elle décide (programme qu'elle compose selon sa
    /// journée ; seuls le matériel et le temps disponible bornent).
    pub veille_sujets: usize,
    /// Couches d'E4B (second niveau) sur la carte graphique quand il répond à la place
    /// du cœur. 0 = processeur : le cœur occupe déjà la carte (16 Go).
    pub delegation_ngl: u32,
    /// « Sans censure » : autoriser le cœur décensuré retenu par `embryon sans-censure`.
    /// Désactivé : Jérémie a reporté le décensurage à la fin du projet (2026-12-25) ;
    /// plan retenu dans docs/sans-censure/PLAN.md.
    pub sans_censure: bool,
    /// Sources libres : accepter aussi les licences « pas d'usage commercial » (NC).
    pub licences_nc: bool,
    /// … et « pas de modification » (ND).
    pub licences_nd: bool,
    /// Télécharger des DONNÉES libres (texte, exercices ; jamais de programme ni de modèle)
    /// sans carte d'accord. Faux tant que Jérémie n'a pas dit oui.
    pub donnees_sans_accord: bool,
}

impl Default for EvolutionConfig {
    fn default() -> Self {
        Self {
            active: true,
            base: PathBuf::new(),
            exercices_dir: default_home().join("exercices"),
            nuit_debut: 1,
            nuit_fin: 6,
            inactivite_min: 30,
            duree_max_min: 240,
            exercices: 120,
            banc_code: 150,
            seuil_creation: 40,
            seuil_affinage: 20,
            entrainements_max: 3,
            rang: 16,
            epoques: 2,
            ctx_entrainement: 2048,
            marge: 0.01,
            n_gpu_layers: 999,
            fichier_fonctions: 16,
            veille: true,
            veille_sujets: 0,
            delegation_ngl: 0,
            sans_censure: false,
            licences_nc: false,
            licences_nd: false,
            donnees_sans_accord: false,
        }
    }
}

/// Réglages de la mémoire.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct MemoryConfig {
    /// Modèle d'embeddings (recherche par le sens).
    pub embedding_model: PathBuf,
    /// Nombre de souvenirs rappelés à chaque message.
    pub recall: usize,
    /// Distance cosinus maximale pour qu'un souvenir soit jugé pertinent (0 = identique, 2 = opposé).
    pub max_distance: f64,
    /// Couches du modèle d'embeddings sur la carte graphique. 0 = processeur : il est
    /// petit, et la carte est réservée au cœur et à son contexte.
    pub n_gpu_layers: u32,
    /// Dossier existant (autre disque, Proton Drive…) où copier aussi les sauvegardes
    /// chiffrées du coffre, dans un sous-dossier « Embryon ». Absent : pas de copie.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub copie_sauvegardes: Option<PathBuf>,
    /// Une note courte après chaque échange, au lieu d'un gros résumé quand la conversation est
    /// longue. À l'essai : éteint tant qu'elle n'a pas fait au moins aussi bien.
    pub notes_par_echange: bool,
    /// Après tant de secondes de silence, une conversation presque pleine est résumée d'avance, au
    /// lieu de faire attendre au message suivant. 0 = éteint, à l'essai.
    pub reprise_au_calme_s: u64,
}

impl Default for MemoryConfig {
    fn default() -> Self {
        Self {
            embedding_model: PathBuf::from("bge-m3-Q8_0.gguf"),
            recall: 6,
            max_distance: 0.6,
            n_gpu_layers: 0,
            copie_sauvegardes: None,
            notes_par_echange: false,
            reprise_au_calme_s: 0,
        }
    }
}

/// Navigateur d'Embryon (onglet WebView2 intégré, Shields de Brave).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct BrowserConfig {
    /// Profil du navigateur (cookies, cache), à part de tout autre navigateur.
    pub profile_dir: PathBuf,
    /// Listes de filtres des Shields (`*.txt`, téléchargées par les scripts).
    pub filtres_dir: PathBuf,
    /// Sites interdits (domaine, sous-domaines compris).
    pub sites_bloques: Vec<String>,
    /// Adresses du réseau local qu'Embryon peut ouvrir seule (`hôte` ou `hôte:port`).
    /// Vide : ni la box, ni les services du PC.
    pub adresses_locales: Vec<String>,
    /// Adresse de recherche (`{q}` = la requête).
    pub recherche: String,
    /// Longueur maximale d'un morceau de page lu par le modèle (caractères).
    pub max_caracteres: usize,
}

impl Default for BrowserConfig {
    fn default() -> Self {
        Self {
            profile_dir: default_home().join("navigateur").join("profil"),
            filtres_dir: default_home().join("navigateur").join("filtres"),
            sites_bloques: Vec::new(),
            adresses_locales: Vec::new(),
            recherche: "https://search.brave.com/search?q={q}".into(),
            max_caracteres: 3500,
        }
    }
}

/// Perception (écran, caméra, micro, accessoires).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PerceptionConfig {
    /// Plus grand côté des images envoyées au modèle (pixels).
    pub taille_max_image: u32,
    /// Qualité JPEG des captures (1-100).
    pub qualite_jpeg: u8,
    /// Index de la caméra à utiliser.
    pub camera: u32,
    /// Vision en direct : une image de la caméra rafraîchie toutes les N secondes.
    pub vision_directe_s: u64,
}

impl Default for PerceptionConfig {
    fn default() -> Self {
        Self {
            taille_max_image: 1280,
            qualite_jpeg: 80,
            camera: 0,
            vision_directe_s: 2,
        }
    }
}

/// Fenêtre de discussion.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct FenetreConfig {
    /// Verrouiller après ce nombre de minutes sans Jérémie (0 : jamais).
    pub verrou_min: u64,
    /// Fermer la fenêtre la range près de l'horloge au lieu de quitter.
    pub rester_active: bool,
    /// Embryon peut intervenir avant la fin d'un message, si cela rend service.
    pub interventions: bool,
}

impl Default for FenetreConfig {
    fn default() -> Self {
        Self {
            verrou_min: 0,
            rester_active: false,
            interventions: true,
        }
    }
}

/// Avatar (phase 6) : la lumière qui flotte sur le bureau.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AvatarConfig {
    /// Afficher l'avatar au démarrage.
    pub actif: bool,
    /// Apparence (« peau ») : dossier `ui/avatar/peaux/<peau>/`.
    pub peau: String,
    /// Côté de la fenêtre de l'avatar (pixels logiques).
    pub taille: u32,
    /// Coin où elle se repose : bas-droite, bas-gauche, haut-droite, haut-gauche.
    pub coin: String,
    /// Allumer l'interrupteur de l'écran au démarrage, pour qu'elle le regarde par
    /// périodes (son voyant le montre ; un clic le coupe).
    pub regarder_ecran: bool,
    /// Curiosité, de 0 (sage) à 1 (très curieuse) : flâneries, coups d'œil, remarques.
    pub curiosite: f32,
    /// Périodes où elle regarde l'écran : durée tirée entre ces bornes (secondes).
    pub regard_eveil_s: [u64; 2],
    /// Périodes de « veille de l'écran » : durée tirée entre ces bornes (secondes).
    pub regard_veille_s: [u64; 2],
    /// Pendant qu'elle regarde : une image toutes les N secondes (gardée en mémoire vive).
    pub capture_s: u64,
    /// Changement de l'écran (0 à 1) qui éveille sa curiosité.
    pub seuil_changement: f32,
    /// Écart minimal entre deux coups d'œil réfléchis par le modèle (secondes).
    pub coup_d_oeil_min_s: u64,
    /// Coups d'œil réfléchis au plus par heure.
    pub coups_d_oeil_par_heure: u32,
    /// Fenêtres qu'elle ne regarde jamais (mots cherchés dans le titre ou le programme, sans
    /// tenir compte des majuscules). Dans toute capture de l'écran, elles sont noircies.
    pub fenetres_privees: Vec<String>,
    /// Ville dont la météo joue sur son humeur (vide = pas de météo, aucune requête).
    /// Lue par le moteur web de la fenêtre de l'avatar sur Open-Meteo, environ une fois
    /// par heure : seul ce nom (puis ses coordonnées) quitte le PC. Sur le téléphone,
    /// la position du moment pourra la remplacer.
    pub ville: String,
}

impl Default for AvatarConfig {
    fn default() -> Self {
        Self {
            actif: true,
            peau: "lumiere".into(),
            taille: 220,
            coin: "bas-droite".into(),
            regarder_ecran: false,
            curiosite: 0.5,
            regard_eveil_s: [60, 240],
            regard_veille_s: [180, 900],
            capture_s: 6,
            seuil_changement: 0.06,
            coup_d_oeil_min_s: 240,
            coups_d_oeil_par_heure: 6,
            fenetres_privees: [
                "mot de passe",
                "password",
                "bitwarden",
                "keepass",
                "1password",
                "banque",
                "bank",
                "inprivate",
                "navigation privée",
                "(privée)",
                "(private)",
                "private browsing",
                "proton pass",
                "incognito",
            ]
            .iter()
            .map(|s| s.to_string())
            .collect(),
            ville: String::new(),
        }
    }
}

/// État d'esprit et curiosité : Embryon choisit elle-même les facteurs qui comptent et se
/// renseigne d'elle-même quand le PC est libre (lecture seule, bornée par le matériel).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct EspritConfig {
    /// État d'esprit choisi par elle (ton, avatar, initiatives).
    pub actif: bool,
    /// Initiatives spontanées sans risque (proposer, chercher, afficher dans la discussion).
    pub initiatives: bool,
    /// Curiosité : se renseigner quand le PC est libre, le soir compris.
    pub curiosite: bool,
    /// Respect des sites visités : écart minimal entre deux requêtes au même site (ms).
    pub politesse_ms: u64,
    /// Bornes du matériel (ce que le PC supporte, pas une limite de curiosité) :
    /// température au-delà de laquelle tout s'arrête (°C)…
    pub temperature_max_c: f32,
    /// …place minimale sur le disque (Mo)…
    pub disque_min_mo: u64,
    /// …et mémoire vive minimale (Mo).
    pub ram_min_mo: u64,
}

impl Default for EspritConfig {
    fn default() -> Self {
        Self {
            actif: true,
            initiatives: true,
            curiosite: true,
            politesse_ms: 2_000,
            temperature_max_c: 85.0,
            disque_min_mo: 5_000,
            ram_min_mo: 1_000,
        }
    }
}

/// Configuration complète.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    /// Dossier racine des données d'Embryon.
    pub home: PathBuf,
    /// Dossier des modèles GGUF.
    pub models_dir: PathBuf,
    /// Modèle de base du cœur (« gemma4 » ou « qwen4 »). `EMBRYON_COEUR` l'emporte.
    pub coeur: Coeur,
    /// Réglages du cœur MoE (par défaut, ceux de `coeur`).
    pub core: ModelSpec,
    /// Modèle réflexe (Gemma 4 E4B).
    pub reflex: ModelSpec,
    /// Entraînement des experts.
    pub training: TrainingConfig,
    /// Évolution autonome.
    pub evolution: EvolutionConfig,
    /// Mémoire.
    pub memory: MemoryConfig,
    /// Invite système utilisée sans coffre (`--sans-memoire`) ; avec le coffre, c'est la charte.
    pub system_prompt: String,
    /// Navigateur.
    pub navigateur: BrowserConfig,
    /// Perception.
    pub perception: PerceptionConfig,
    /// Avatar (phase 6).
    pub avatar: AvatarConfig,
    /// Fenêtre de discussion.
    pub fenetre: FenetreConfig,
    /// État d'esprit, initiatives et curiosité.
    pub esprit: EspritConfig,
}

impl Default for Config {
    fn default() -> Self {
        let home = default_home();
        Self {
            models_dir: std::env::var_os("EMBRYON_MODELES")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join("modeles")),
            coeur: Coeur::default(),
            core: Coeur::default().modele(),
            reflex: ModelSpec {
                file: PathBuf::from("gemma-4-E4B-it-Q8_0.gguf"),
                mmproj: Some(PathBuf::from("mmproj-gemma-4-E4B-it-F16.gguf")),
                ..ModelSpec::default()
            },
            training: TrainingConfig::default(),
            evolution: EvolutionConfig {
                exercices_dir: home.join("exercices"),
                ..EvolutionConfig::default()
            },
            memory: MemoryConfig::default(),
            system_prompt: crate::DEFAULT_SYSTEM_PROMPT.to_string(),
            navigateur: BrowserConfig {
                profile_dir: home.join("navigateur").join("profil"),
                filtres_dir: home.join("navigateur").join("filtres"),
                ..BrowserConfig::default()
            },
            perception: PerceptionConfig::default(),
            avatar: AvatarConfig::default(),
            fenetre: FenetreConfig::default(),
            esprit: EspritConfig::default(),
            home,
        }
    }
}

/// Dossier « donnees » du mode portable, trouvé depuis le programme (`target/release/…`) : il
/// sert aussi quand Embryon est lancée sans `EMBRYON.cmd` (épinglée à la barre des tâches).
/// Sans lui, elle ouvrirait un coffre vide dans `%LOCALAPPDATA%`.
fn portable(programme: &Path) -> Option<PathBuf> {
    programme
        .ancestors()
        .skip(1)
        .take(3)
        .find(|d| d.join("EMBRYON.cmd").is_file())
        .map(|d| d.join("donnees"))
        .filter(|d| d.is_dir())
}

/// En mode portable, garde aussi les fichiers temporaires dans le dossier d'Embryon. À appeler
/// au tout début du programme, avant tout autre fil. Sans effet si `EMBRYON.cmd` l'a déjà fait.
pub fn preparer_portable() {
    if std::env::var_os("EMBRYON_HOME").is_some() {
        return;
    }
    let Some(d) = std::env::current_exe().ok().and_then(|e| portable(&e)) else {
        return;
    };
    let tmp = d.join("tmp");
    let outils = d.join("outils");
    if std::fs::create_dir_all(&tmp).is_ok() {
        std::env::set_var("TEMP", &tmp);
        std::env::set_var("TMP", &tmp);
    }
    let cargo = outils.join("cargo");
    if cargo.join("bin").join("rustc.exe").is_file() {
        std::env::set_var("CARGO_HOME", &cargo);
        std::env::set_var("RUSTUP_HOME", outils.join("rustup"));
    }
    let avant = std::env::var_os("PATH").unwrap_or_default();
    let chemins = [outils.join("ffmpeg").join("bin"), cargo.join("bin")]
        .into_iter()
        .chain(std::env::split_paths(&avant));
    if let Ok(p) = std::env::join_paths(chemins) {
        std::env::set_var("PATH", p);
    }
    std::env::set_var("EMBRYON_DONNEES", &d);
    std::env::set_var("EMBRYON_HOME", &d);
}

/// Efface ce qu'Embryon a laissé dans le dossier temporaire en s'arrêtant de force : des images
/// et des sons tirés de médias joints, en clair. Un jour de délai : un autre essai peut tourner.
pub fn effacer_restes(tmp: &Path) -> usize {
    let vieux = |e: &std::fs::DirEntry| {
        e.metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|a| a > std::time::Duration::from_secs(86_400))
    };
    std::fs::read_dir(tmp)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("embryon-") && vieux(e))
        .filter(|e| {
            // Un lien n'est pas suivi : seul un vrai dossier est vidé.
            match e.file_type() {
                Ok(t) if t.is_dir() => std::fs::remove_dir_all(e.path()).is_ok(),
                Ok(t) if t.is_file() => std::fs::remove_file(e.path()).is_ok(),
                _ => false,
            }
        })
        .count()
}

/// Dossier racine par défaut : `%LOCALAPPDATA%\Embryon` sous Windows,
/// `~/.local/share/Embryon` sous Linux. Surchargé par `EMBRYON_HOME`.
/// Les scripts Windows (`scripts/windows/commun.ps1`) utilisent le même chemin.
pub fn default_home() -> PathBuf {
    if let Some(p) = std::env::var_os("EMBRYON_HOME") {
        return PathBuf::from(p);
    }
    if let Some(d) = std::env::current_exe().ok().and_then(|e| portable(&e)) {
        return d;
    }
    directories::BaseDirs::new()
        .map(|d| d.data_local_dir().join("Embryon"))
        .unwrap_or_else(|| PathBuf::from("embryon-data"))
}

/// Fichier de configuration utilisateur : `%APPDATA%\Embryon\embryon.toml`.
pub fn user_config_file() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|d| d.config_dir().join("Embryon").join("embryon.toml"))
}

impl Config {
    /// Charge la configuration selon l'ordre de recherche documenté plus haut.
    pub fn load(explicit: Option<&Path>) -> Result<(Self, Option<PathBuf>)> {
        let candidates: Vec<PathBuf> = explicit
            .map(Path::to_path_buf)
            .into_iter()
            .chain(std::env::var_os("EMBRYON_CONFIG").map(PathBuf::from))
            .chain(std::iter::once(PathBuf::from("embryon.toml")))
            // À côté des données (mode portable : tout reste dans le dossier d'Embryon).
            .chain(std::iter::once(Self::default().home.join("embryon.toml")))
            .chain(user_config_file())
            .collect();

        if let Some(path) = explicit {
            if !path.exists() {
                anyhow::bail!("fichier de configuration introuvable : {}", path.display());
            }
        }

        for path in candidates {
            if path.is_file() {
                let mut cfg = Self::from_file(&path)?;
                cfg.appliquer_coeur_choisi();
                return Ok((cfg, Some(path)));
            }
        }
        let mut cfg = Self::from_toml("")?;
        cfg.appliquer_coeur_choisi();
        Ok((cfg, None))
    }

    /// Lit un fichier TOML ; les clés absentes prennent leur valeur par défaut.
    pub fn from_file(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("lecture de {}", path.display()))?;
        Self::from_toml(&text).with_context(|| format!("analyse de {}", path.display()))
    }

    /// Analyse un texte TOML. Les valeurs fournies sont fusionnées sur les
    /// valeurs par défaut, table par table : `[core] n_ctx = 4096` garde le
    /// fichier de modèle par défaut du cœur.
    pub fn from_toml(text: &str) -> Result<Self> {
        let mut user: toml::Table = toml::from_str(text)?;
        if let Some(c) = std::env::var_os("EMBRYON_COEUR") {
            user.insert("coeur".into(), c.to_string_lossy().into_owned().into());
        }
        let coeur = match user.get("coeur") {
            Some(v) => Coeur::lire(v.as_str().context("« coeur » attend un texte")?)?,
            None => Coeur::default(),
        };
        let mut merged = toml::Table::try_from(Self {
            coeur,
            core: coeur.modele(),
            ..Self::default()
        })?;
        merge(&mut merged, user);
        Ok(merged.try_into()?)
    }

    /// Chemin complet d'un fichier de modèle.
    pub fn model_path(&self, file: &Path) -> PathBuf {
        if file.is_absolute() {
            file.to_path_buf()
        } else {
            self.models_dir.join(file)
        }
    }

    /// Dossier du coffre chiffré (mémoire, charte, experts personnels).
    pub fn vault_dir(&self) -> PathBuf {
        self.home.join("coffre")
    }

    /// « Sans censure » : si la comparaison a retenu la version décensurée du cœur
    /// (`modeles/coeur-choisi.txt`), elle remplace le cœur par défaut. Un cœur choisi à
    /// la main dans embryon.toml reste prioritaire.
    pub fn appliquer_coeur_choisi(&mut self) {
        if !self.evolution.sans_censure || self.core.file != Coeur::Gemma4.modele().file {
            return;
        }
        let Ok(nom) = std::fs::read_to_string(self.models_dir.join(COEUR_CHOISI)) else {
            return;
        };
        let nom = nom.trim();
        if !nom.is_empty() && !nom.contains(['/', '\\']) && self.models_dir.join(nom).is_file() {
            self.core.file = PathBuf::from(nom);
        }
    }

    /// Modèle de base des experts.
    ///
    /// Choix de Jérémie (2026-12-16) : le cœur si la carte sait l'entraîner (un essai
    /// `embryon lora-test` réussi sur le cœur laisse le témoin [`Self::temoin_lora_coeur`]),
    /// sinon le modèle réflexe (E4B). `[evolution] base` force un autre choix.
    pub fn evolution_base(&self) -> PathBuf {
        if !self.evolution.base.as_os_str().is_empty() {
            return self.model_path(&self.evolution.base);
        }
        let coeur = self.model_path(&self.core.file);
        if coeur.is_file() && self.coeur_entrainable() {
            return coeur;
        }
        let reflexe = self.model_path(&self.reflex.file);
        if reflexe.is_file() {
            return reflexe;
        }
        self.model_path(&self.training.base_model)
    }

    /// Fichier témoin : un expert LoRA a pu être entraîné et vérifié sur le cœur.
    /// Modèles de base sur lesquels Embryon entraîne des experts, dans l'ordre :
    /// le cœur s'il sait s'entraîner (premier niveau), puis E4B (second niveau, présent
    /// dans tous les cas, décision de Jérémie du 2026-12-16). `[evolution] base` force
    /// un seul modèle.
    pub fn evolution_bases(&self) -> Vec<PathBuf> {
        if !self.evolution.base.as_os_str().is_empty() {
            return vec![self.model_path(&self.evolution.base)];
        }
        let mut v = Vec::new();
        let coeur = self.model_path(&self.core.file);
        if coeur.is_file() && self.coeur_entrainable() {
            v.push(coeur);
        }
        let reflexe = self.model_path(&self.reflex.file);
        if reflexe.is_file() {
            v.push(reflexe);
        }
        if v.is_empty() {
            v.push(self.model_path(&self.training.base_model));
        }
        v
    }

    /// Le modèle du second niveau (E4B).
    pub fn second_niveau(&self) -> PathBuf {
        self.model_path(&self.reflex.file)
    }

    /// Dossier des experts d'un modèle de base : le second niveau (E4B) a son propre
    /// registre, à côté de celui du cœur.
    pub fn dossier_experts(&self, base: &Path) -> PathBuf {
        if base == self.second_niveau() {
            self.training.adapters_dir.join("second-niveau")
        } else if self.coeur == Coeur::Qwen4 {
            // Un expert ne marche que sur son modèle : ceux de Gemma 4 restent intacts.
            self.training.adapters_dir.join("qwen4")
        } else {
            self.training.adapters_dir.clone()
        }
    }

    /// Un essai d'entraînement a réussi sur le cœur **actuel** : la réussite de Gemma 4 ne
    /// dit rien de Qwen4. Les témoins d'avant ce choix, sans nom de modèle, valent pour Gemma 4.
    pub fn coeur_entrainable(&self) -> bool {
        let Ok(t) = std::fs::read_to_string(self.temoin_lora_coeur()) else {
            return false;
        };
        let nom = self.core.file.to_string_lossy();
        if t.contains("modèle : ") {
            t.lines().any(|l| l == format!("modèle : {nom}"))
        } else {
            self.core.file == Coeur::Gemma4.modele().file
        }
    }

    /// Fichier témoin d'un essai d'entraînement réussi sur le cœur.
    pub fn temoin_lora_coeur(&self) -> PathBuf {
        self.training.adapters_dir.join("coeur-entrainable.txt")
    }

    /// Chemin complet de l'exécutable d'entraînement LoRA.
    pub fn finetune_exe(&self) -> PathBuf {
        let name = if cfg!(windows) {
            "llama-finetune-lora.exe"
        } else {
            "llama-finetune-lora"
        };
        self.training.fabric_bin_dir.join(name)
    }
}

fn merge(base: &mut toml::Table, over: toml::Table) {
    for (key, value) in over {
        match (base.get_mut(&key), value) {
            (Some(toml::Value::Table(b)), toml::Value::Table(o)) => merge(b, o),
            (_, v) => {
                base.insert(key, v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_mode_portable_se_trouve_depuis_le_programme() {
        let d = std::env::temp_dir().join(format!("embryon-portable-{}", std::process::id()));
        let exe = d.join("target").join("release").join("embryon-fenetre.exe");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        assert_eq!(portable(&exe), None);
        std::fs::write(d.join("EMBRYON.cmd"), "").unwrap();
        assert_eq!(
            portable(&exe),
            None,
            "sans dossier donnees : rien ne change"
        );
        std::fs::create_dir(d.join("donnees")).unwrap();
        assert_eq!(portable(&exe), Some(d.join("donnees")));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn partial_toml_keeps_defaults() {
        let cfg = Config::from_toml(
            r#"
            models_dir = "D:/modeles"
            [core]
            n_ctx = 4096
            "#,
        )
        .unwrap();
        assert_eq!(cfg.models_dir, PathBuf::from("D:/modeles"));
        assert_eq!(cfg.core.n_ctx, 4096);
        assert_eq!(cfg.core.n_gpu_layers, 999);
        assert_eq!(cfg.core.file, Config::default().core.file);
        assert_eq!(cfg.reflex, Config::default().reflex);
    }

    #[test]
    fn choix_du_coeur() {
        assert_eq!(
            Config::from_toml("").unwrap().core,
            Coeur::Gemma4.modele(),
            "Gemma 4 par défaut"
        );
        let cfg = Config::from_toml("coeur = \"qwen4\"\n[core]\nn_ctx = 16384").unwrap();
        assert_eq!(cfg.coeur, Coeur::Qwen4);
        assert_eq!(cfg.core.file, Coeur::Qwen4.modele().file);
        assert_eq!(cfg.core.n_ctx, 16384);
        assert_eq!(
            cfg.dossier_experts(Path::new("x")),
            cfg.training.adapters_dir.join("qwen4")
        );
        assert!(Config::from_toml("coeur = \"autre\"").is_err());
    }

    #[test]
    fn relative_model_path_is_under_models_dir() {
        let cfg = Config {
            models_dir: PathBuf::from("m"),
            ..Config::default()
        };
        assert_eq!(
            cfg.model_path(Path::new("a.gguf")),
            PathBuf::from("m").join("a.gguf")
        );
    }

    #[test]
    fn example_config_parses() {
        let text = include_str!("../../../config/embryon.example.toml");
        Config::from_toml(text).unwrap();
    }

    #[test]
    fn niveaux_des_experts() {
        let d = std::env::temp_dir().join(format!("embryon-niveaux-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("experts")).unwrap();
        let mut cfg = Config {
            models_dir: d.clone(),
            ..Default::default()
        };
        cfg.training.adapters_dir = d.join("experts");
        let coeur = cfg.model_path(&cfg.core.file);
        let e4b = cfg.second_niveau();
        std::fs::write(&coeur, b"x").unwrap();
        std::fs::write(&e4b, b"x").unwrap();
        // Cœur pas (encore) entraînable : E4B seul.
        assert_eq!(cfg.evolution_bases(), vec![e4b.clone()]);
        std::fs::write(cfg.temoin_lora_coeur(), b"ok").unwrap();
        // Cœur entraînable : les deux niveaux, le second toujours présent.
        assert_eq!(cfg.evolution_bases(), vec![coeur.clone(), e4b.clone()]);
        assert_eq!(cfg.dossier_experts(&coeur), d.join("experts"));
        // La réussite d'un autre modèle ne compte pas.
        std::fs::write(cfg.temoin_lora_coeur(), "modèle : autre.gguf\n").unwrap();
        assert_eq!(cfg.evolution_bases(), vec![e4b.clone()]);
        assert_eq!(
            cfg.dossier_experts(&e4b),
            d.join("experts").join("second-niveau")
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn restes_effaces_sans_toucher_au_reste() {
        let d = std::env::temp_dir().join(format!("test-restes-{}", std::process::id()));
        let vieux = std::time::SystemTime::now() - std::time::Duration::from_secs(200_000);
        for n in ["embryon-media-1", "embryon-media-2", "autre"] {
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join(n), "x").unwrap();
        }
        for n in ["embryon-media-1", "autre"] {
            let f = std::fs::File::options()
                .write(true)
                .open(d.join(n))
                .unwrap();
            f.set_modified(vieux).unwrap();
        }
        assert_eq!(effacer_restes(&d), 1);
        assert!(d.join("embryon-media-2").exists() && d.join("autre").exists());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
