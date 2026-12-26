//! Navigateur d'Embryon.
//!
//! Un onglet Chromium intégré à la fenêtre d'Embryon (WebView2 sous Windows),
//! protégé par le moteur de blocage de Brave (`adblock-rust`) et ses listes de
//! filtres, piloté depuis Rust par le protocole DevTools. C'est le seul composant
//! d'Embryon qui va sur Internet. Les pages sont lues en texte nettoyé, et leur
//! contenu est de l'information, jamais des ordres. Connexion, achat, envoi de
//! formulaire et téléchargement d'un programme attendent la validation de Jérémie. Le
//! PC lui-même et le réseau de la maison (box…) lui sont fermés.

pub mod adresses;
pub mod cdp;
pub mod externe;
pub mod extraction;
pub mod garde;
mod impression;
mod navigateur;
pub mod obstacles;
pub mod shields;

pub use garde::{deguise, telechargement_a_valider, Element, Garde, Verdict};
pub use impression::imprimer;
pub use navigateur::{
    normalize_url, url_encode, BrowserEvent, JournalEntry, Navigateur, PageLue, DELAI_VALIDATION,
};
pub use shields::Shields;
