//! Réglages de la voix (section `[voix]` du fichier `embryon.toml`) et
//! emplacement / téléchargement des modèles vocaux.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Réglages de la voix.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct VoiceConfig {
    /// Dossier des modèles vocaux (par défaut : `<modèles>/voix`).
    pub models_dir: PathBuf,
    /// Phrase de réveil.
    pub wake_phrase: String,
    /// Similarité phonétique minimale (0 à 1) pour accepter la phrase de réveil.
    pub wake_threshold: f32,
    /// Voix de l'ancien moteur Supertonic 3 (0-4 voix féminines F1-F5, 5-9 masculines M1-M5).
    /// Par défaut F5 : douce, calme, posée. Pocket TTS n'a qu'une voix, Estelle.
    pub voice: i32,
    /// Vitesse de parole de Supertonic (1 = normale ; un peu moins pour une voix plus calme).
    pub speed: f32,
    /// Étapes de synthèse (plus = meilleure qualité, plus lent).
    pub tts_steps: i32,
    /// Fils de calcul pour la reconnaissance et la synthèse.
    pub threads: i32,
    /// Score minimal (similarité cosinus) pour reconnaître la voix de l'utilisateur.
    pub speaker_threshold: f32,
    /// Secondes sans parole avant de se rendormir.
    pub idle_timeout_s: f32,
    /// Couper la parole d'Embryon quand l'utilisateur parle (« barge-in »).
    pub barge_in: bool,
    /// Score d'empreinte suffisant pour une interruption (voix mêlées : plus bas).
    pub barge_in_threshold: f32,
    /// Durée de parole (secondes) nécessaire pour décider d'une interruption.
    pub barge_in_s: f32,
    /// Transcrire une longue phrase avant sa fin ([`crate::Heard::EnCours`]) : réglé par la
    /// fenêtre (`[fenetre] interventions`).
    #[serde(skip)]
    pub en_cours: bool,
    /// Sensibilité de la détection de parole (0 à 1 ; plus haut = moins sensible).
    pub vad_threshold: f32,
    /// Micro à utiliser (début du nom) ; sinon le micro par défaut de Windows.
    pub input_device: Option<String>,
    /// Sortie audio à utiliser (début du nom) ; sinon la sortie par défaut.
    pub output_device: Option<String>,
    /// Comment Embryon s'exprime à l'oral : « sons » (son langage sonore, sans mots, qu'elle
    /// invente ; choisi par Jérémie le 29/12) ou « parole » (la voix, mise de côté).
    pub expression: String,
    /// Autorise les sons qui surgissent d'un coup ; volume et aigus restent plafonnés. Seul
    /// Jérémie le change, ici.
    pub sons_surprise: bool,
    /// Voix Phonon par défaut : « coralie » (choisie par Jérémie le 2026-12-26) ou « tiphaine ».
    pub voix_phonon: String,
    /// Moteur de la parole : « pocket » (Pocket TTS de Kyutai, voix Estelle), « phonon »
    /// (Phonon 40M de Gradium, si son modèle est installé à la main : son téléchargement demande un
    /// compte, refusé par Jérémie le 29/12) ou « supertonic » (l'ancienne voix, en secours).
    pub moteur: String,
    /// Pocket TTS en poids compressés (int8) : un peu plus rapide, un peu moins fidèle.
    pub pocket_int8: bool,
}

impl Default for VoiceConfig {
    fn default() -> Self {
        let models = std::env::var_os("EMBRYON_MODELES")
            .map(PathBuf::from)
            .unwrap_or_else(|| embryon_core::config::default_home().join("modeles"));
        Self {
            models_dir: models.join("voix"),
            wake_phrase: "Réveille-toi Embryon".into(),
            wake_threshold: 0.75,
            voice: 4,
            speed: 0.95,
            tts_steps: 8,
            threads: 4,
            speaker_threshold: 0.5,
            idle_timeout_s: 180.0,
            barge_in: true,
            barge_in_threshold: 0.4,
            barge_in_s: 0.5,
            en_cours: false,
            vad_threshold: 0.5,
            input_device: None,
            output_device: None,
            expression: "sons".into(),
            sons_surprise: false,
            voix_phonon: "coralie".into(),
            moteur: "pocket".into(),
            pocket_int8: false,
        }
    }
}

impl VoiceConfig {
    /// Vrai si Embryon parle avec des mots (voix réactivée), faux pour son langage sonore.
    pub fn parole(&self) -> bool {
        self.expression == "parole"
    }

    /// Modèles absents dont cette façon de s'exprimer a besoin : sans mots, pas de synthèse.
    pub fn manquants(&self) -> Vec<&'static Download> {
        let mut m = self.paths().missing();
        if !self.parole() {
            m.retain(|d| [VAD_FILE, SPEAKER_FILE, STT_DIR].contains(&d.target));
        }
        m
    }

    /// Réglages de sortie de ses sons, fixés par Jérémie.
    pub fn reglages_sons(&self) -> crate::sons::Reglages {
        crate::sons::Reglages {
            surprise: self.sons_surprise,
        }
    }

    /// Lit la section `[voix]` d'un fichier TOML (valeurs par défaut si absent).
    pub fn from_file(path: Option<&Path>) -> Result<Self> {
        let Some(path) = path.filter(|p| p.is_file()) else {
            return Ok(Self::default());
        };
        let text = std::fs::read_to_string(path)?;
        Self::from_toml(&text).with_context(|| format!("section [voix] de {}", path.display()))
    }

    /// Analyse la section `[voix]` d'un texte TOML.
    pub fn from_toml(text: &str) -> Result<Self> {
        #[derive(Deserialize)]
        struct File {
            #[serde(default)]
            voix: Option<VoiceConfig>,
        }
        let f: File = toml_lite(text)?;
        Ok(f.voix.unwrap_or_default())
    }

    /// Chemins des modèles.
    pub fn paths(&self) -> ModelPaths {
        ModelPaths::new(&self.models_dir)
    }
}

fn toml_lite<T: serde::de::DeserializeOwned>(text: &str) -> Result<T> {
    Ok(toml::from_str(text)?)
}

/// Un modèle vocal à télécharger.
#[derive(Debug, Clone, Copy)]
pub struct Download {
    /// Nom affiché.
    pub label: &'static str,
    /// Adresse (versions publiées de sherpa-onnx sur GitHub, ou Hugging Face pour Pocket TTS).
    pub url: &'static str,
    /// Fichier ou dossier attendu dans le dossier des modèles vocaux.
    pub target: &'static str,
    /// Empreinte SHA-256 du fichier téléchargé : autre chose est refusé.
    pub sha256: &'static str,
    /// Taille approximative (Mo), pour information.
    pub size_mb: u32,
}

/// Dossier de Parakeet TDT 0.6B v3 (reconnaissance vocale, 25 langues européennes dont le français).
pub const STT_DIR: &str = "sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8";
/// Dossier de Supertonic 3 (synthèse vocale, 31 langues dont le français ; licence MIT).
pub const TTS_DIR: &str = "sherpa-onnx-supertonic-3-tts-int8-2026-05-11";
/// Dossier de Phonon 40M français (Gradium ; poids CC BY-NC 4.0, usage personnel). Son
/// téléchargement demande un compte Hugging Face qui a accepté les conditions :
/// `scripts/windows/phonon.ps1`, pas `download_missing`.
pub const PHONON_DIR: &str = "phonon-40m-fr";
/// Voix Phonon installées (nom, identifiant du catalogue `gradium/phonon-voices`, Apache 2.0) :
/// la première est la voix de secours si `voix_phonon` est inconnue.
pub const PHONON_VOIX: [(&str, &str); 2] = [
    ("coralie", "ZeSg853xFACESHHI"),
    ("tiphaine", "0fvH6XAKvA748v2v"),
];

/// Dossier de Pocket TTS en français (Kyutai ; poids CC BY 4.0, voix « estelle » CC0).
pub const POCKET_DIR: &str = "pocket-tts-fr";
/// Détecteur de parole Silero VAD.
pub const VAD_FILE: &str = "silero_vad.onnx";
/// Empreinte vocale (WeSpeaker ResNet34, VoxCeleb ; indépendant de la langue).
pub const SPEAKER_FILE: &str = "wespeaker_en_voxceleb_resnet34_LM.onnx";

/// Modèles vocaux nécessaires (≈ 850 Mo au total).
pub const DOWNLOADS: &[Download] = &[
    Download {
        label: "détection de parole (Silero VAD)",
        url: concat!(
            "https://github.com/k2-fsa/sherpa-onnx/releases/download",
            "/asr-models/silero_vad.onnx"
        ),
        target: VAD_FILE,
        sha256: "9e2449e1087496d8d4caba907f23e0bd3f78d91fa552479bb9c23ac09cbb1fd6",
        size_mb: 1,
    },
    Download {
        label: "empreinte vocale (WeSpeaker ResNet34)",
        url: concat!(
            "https://github.com/k2-fsa/sherpa-onnx/releases/download",
            "/speaker-recongition-models/wespeaker_en_voxceleb_resnet34_LM.onnx"
        ),
        target: SPEAKER_FILE,
        sha256: "ce2c5db3fb2c438f1d58de35577c951bc27ea0d41ef74968de4a480a1a59e39b",
        size_mb: 27,
    },
    Download {
        label: "voix d'Embryon (Supertonic 3)",
        url: concat!(
            "https://github.com/k2-fsa/sherpa-onnx/releases/download",
            "/tts-models/sherpa-onnx-supertonic-3-tts-int8-2026-05-11.tar.bz2"
        ),
        target: TTS_DIR,
        sha256: "82fa96f91c4ef8abaae3a14a3f4153facf88bed821d1f7331cec2700f432c427",
        size_mb: 129,
    },
    Download {
        label: "reconnaissance vocale (Parakeet TDT 0.6B v3)",
        url: concat!(
            "https://github.com/k2-fsa/sherpa-onnx/releases/download",
            "/asr-models/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8.tar.bz2"
        ),
        target: STT_DIR,
        sha256: "45894326b0394a80b928be7f80dad937e94275acd0ebbd8de356c95f4d539f9d",
        size_mb: 460,
    },
    Download {
        label: "voix d'Embryon (Pocket TTS, modèle français)",
        url: concat!(
            "https://huggingface.co/kyutai/pocket-tts-without-voice-cloning/resolve",
            "/1e08e6a23401048648a9fdcfde2f89348215c2a7/languages/french/model.safetensors"
        ),
        target: "pocket-tts-fr/model.safetensors",
        sha256: "56366cfed6c25bfcd3bf4c61e66e06efaf52e78a5d06e1dcade1c588495bc699",
        size_mb: 219,
    },
    Download {
        label: "voix d'Embryon (Pocket TTS, vocabulaire)",
        url: concat!(
            "https://huggingface.co/kyutai/pocket-tts-without-voice-cloning/resolve",
            "/8843db76457a91db32077edf8dfcd1c0e3e755fd/languages/french/tokenizer.json"
        ),
        target: "pocket-tts-fr/tokenizer.json",
        sha256: "6211acffe9cb95172f71f0051f18e26ea305b2b32ea00b331ee976551c70887f",
        size_mb: 1,
    },
    Download {
        label: "voix d'Embryon (Pocket TTS, voix Estelle)",
        url: concat!(
            "https://huggingface.co/kyutai/pocket-tts-without-voice-cloning/resolve",
            "/0fc18535ef60b43603130f82832a2b6dbbe6b04b/languages/french/embeddings/estelle.safetensors"
        ),
        target: "pocket-tts-fr/estelle.safetensors",
        sha256: "d9efd55657f74ba9483caec23f9fd1d155e121b058feef86af3760d54ea8aa15",
        size_mb: 8,
    },
];

/// Chemins complets des modèles vocaux.
#[derive(Debug, Clone)]
pub struct ModelPaths {
    pub dir: PathBuf,
}

impl ModelPaths {
    pub fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_path_buf(),
        }
    }
    pub fn vad(&self) -> PathBuf {
        self.dir.join(VAD_FILE)
    }
    pub fn speaker(&self) -> PathBuf {
        self.dir.join(SPEAKER_FILE)
    }
    pub fn stt(&self, file: &str) -> PathBuf {
        self.dir.join(STT_DIR).join(file)
    }
    pub fn tts(&self, file: &str) -> PathBuf {
        self.dir.join(TTS_DIR).join(file)
    }
    pub fn phonon_voix(&self, id: &str) -> PathBuf {
        self.dir
            .join(PHONON_DIR)
            .join("voices")
            .join(format!("{id}.safetensors"))
    }
    pub fn pocket(&self, file: &str) -> PathBuf {
        self.dir.join(POCKET_DIR).join(file)
    }

    /// Modèles absents.
    pub fn missing(&self) -> Vec<&'static Download> {
        DOWNLOADS
            .iter()
            .filter(|d| !self.dir.join(d.target).exists())
            .collect()
    }

    /// Télécharge les modèles absents avec `curl` et `tar` (inclus dans Windows 10 et 11).
    pub fn download_missing(&self, log: &dyn Fn(&str)) -> Result<()> {
        std::fs::create_dir_all(&self.dir)
            .with_context(|| format!("création de {}", self.dir.display()))?;
        for d in self.missing() {
            log(&format!(
                "Téléchargement : {} (~{} Mo)…",
                d.label, d.size_mb
            ));
            let file = d.url.rsplit('/').next().unwrap_or(d.target);
            let dest = self.dir.join(format!("{file}.part"));
            run(Command::new(system_tool("curl"))
                .args([
                    "-L",
                    "--fail",
                    "--retry",
                    "4",
                    "--retry-delay",
                    "3",
                    "-sS",
                    "-o",
                ])
                .arg(&dest)
                .arg(d.url))
            .with_context(|| format!("téléchargement de {}", d.url))?;
            verifier(&dest, d.sha256)?;
            if file.ends_with(".tar.bz2") {
                run(Command::new("tar")
                    .arg("-xjf")
                    .arg(&dest)
                    .arg("-C")
                    .arg(&self.dir))
                .with_context(|| format!("décompression de {file}"))?;
                std::fs::remove_file(&dest).ok();
            } else {
                let target = self.dir.join(d.target);
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::rename(&dest, target)?;
            }
            if !self.dir.join(d.target).exists() {
                bail!("{} introuvable après téléchargement", d.target);
            }
        }
        Ok(())
    }
}

/// Refuse (et efface) un fichier qui n'est pas exactement celui attendu.
fn verifier(fichier: &Path, attendue: &str) -> Result<()> {
    let mut calcul = Sha256::new();
    std::io::copy(&mut std::fs::File::open(fichier)?, &mut calcul)?;
    if format!("{:x}", calcul.finalize()) != attendue {
        std::fs::remove_file(fichier).ok();
        bail!(
            "{} ne correspond pas au fichier attendu (abîmé ou modifié) : effacé",
            fichier.display()
        );
    }
    Ok(())
}

/// Sous Windows, les `curl.exe` et `tar.exe` du système (System32) : un autre
/// `tar` dans le PATH (celui de Git, par exemple) ne sait pas toujours lire le bzip2.
fn system_tool(name: &str) -> PathBuf {
    if cfg!(windows) {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let p = PathBuf::from(root)
            .join("System32")
            .join(format!("{name}.exe"));
        if p.exists() {
            return p;
        }
    }
    PathBuf::from(name)
}

fn run(cmd: &mut Command) -> Result<()> {
    let st = cmd
        .status()
        .with_context(|| format!("lancement de {cmd:?}"))?;
    if !st.success() {
        bail!("{cmd:?} a échoué ({st})");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fichier_modifie_refuse() {
        let f = std::env::temp_dir().join(format!("embryon-empreinte-{}", std::process::id()));
        std::fs::write(&f, b"abc").unwrap();
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(verifier(&f, abc).is_ok());
        std::fs::write(&f, b"abd").unwrap();
        assert!(verifier(&f, abc).is_err());
        assert!(!f.exists());
        assert!(DOWNLOADS.iter().all(|d| d.sha256.len() == 64));
    }

    #[test]
    fn section_voix() {
        let c =
            VoiceConfig::from_toml("[core]\nn_ctx = 4\n[voix]\nvoice = 0\nspeed = 1.1\n").unwrap();
        assert_eq!(c.voice, 0);
        assert_eq!(c.speed, 1.1);
        assert_eq!(c.wake_phrase, "Réveille-toi Embryon");
        let d = VoiceConfig::from_toml("[core]\nn_ctx = 4\n").unwrap();
        assert_eq!(d, VoiceConfig::default());
    }

    #[test]
    fn adresses_coherentes() {
        for d in DOWNLOADS {
            let file = d.url.rsplit('/').next().unwrap();
            if let Some(rest) = d.target.strip_prefix("pocket-tts-fr/") {
                // Hugging Face, à une version figée (40 caractères hexadécimaux).
                assert!(d.url.starts_with(
                    "https://huggingface.co/kyutai/pocket-tts-without-voice-cloning/resolve/"
                ));
                let rev = d.url.split('/').nth(6).unwrap();
                assert!(
                    rev.len() == 40 && rev.chars().all(|c| c.is_ascii_hexdigit()),
                    "{rev}"
                );
                assert_eq!(file, rest);
                continue;
            }
            assert!(d
                .url
                .starts_with("https://github.com/k2-fsa/sherpa-onnx/releases/download/"));
            assert!(file.starts_with(d.target), "{file} / {}", d.target);
        }
    }
}
