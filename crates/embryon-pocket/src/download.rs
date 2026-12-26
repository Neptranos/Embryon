//! Remplace `download.rs` de pocket-tts : Embryon télécharge les fichiers du modèle à
//! l'installation, donc ici tout chemin doit être local. Un chemin `hf://` ou `http(s)://`
//! (celui d'une configuration embarquée que l'appelant n'a pas remplacé) est une erreur.

use anyhow::{Result, bail};
use std::path::PathBuf;

pub fn download_if_necessary(file_path: &str) -> Result<PathBuf> {
    if file_path.starts_with("hf://")
        || file_path.starts_with("http://")
        || file_path.starts_with("https://")
    {
        bail!(
            "fichier distant non téléchargé ({file_path}) : Embryon n'utilise que des fichiers locaux"
        )
    }
    Ok(PathBuf::from(file_path))
}
