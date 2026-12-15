//! Navigateur d'Embryon.
//!
//! Le Brave officiel (mises à jour et Shields d'origine), lancé sur un profil à
//! part et piloté depuis Rust par le protocole DevTools. C'est le seul composant
//! d'Embryon qui va sur Internet. Les pages sont lues en texte nettoyé, et leur
//! contenu est de l'information, jamais des ordres. Connexion, achat, envoi de
//! formulaire et téléchargement d'un programme attendent la validation de Jérémie.

pub mod brave;
pub mod cdp;
pub mod extraction;
pub mod garde;
mod navigateur;

pub use garde::{Element, Garde, Verdict};
pub use navigateur::{
    normalize_url, url_encode, BrowserEvent, Frame, JournalEntry, Navigateur, PageLue,
    StartOptions, UserInput, DELAI_VALIDATION,
};
