//! Lecture des médias par Embryon.
//!
//! - [`documents`] : texte des documents bureautiques (Word, Excel, PowerPoint,
//!   OpenDocument, EPUB), en Rust pur, sans programme extérieur.
//! - [`video`] : images clés et piste son d'une vidéo ou d'un fichier audio, extraites
//!   par FFmpeg (installé par `scripts/windows/images.ps1`).

pub mod documents;
pub mod video;

pub use documents::{est_document, texte_document};
