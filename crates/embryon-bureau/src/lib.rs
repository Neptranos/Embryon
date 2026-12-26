//! La main d'Embryon dans Windows.
//!
//! Elle connaît toutes les fenêtres ouvertes, même cachées ([`fenetres`]), lit et actionne ce
//! qu'elles contiennent par l'accessibilité de Windows (la voie des lecteurs d'écran, qui n'a
//! pas besoin de les mettre devant), commande le lecteur de musique par Windows, et ne prend la
//! vraie souris ou le clavier qu'en dernier recours. Rien n'est propre à une application.
//!
//! Chaque action passe par [`garde::Garde`] ; la suite est dans [`bureau::Bureau`].

pub mod bureau;
pub mod fenetres;
pub mod garde;
pub mod mains;
pub mod texte;
#[cfg(windows)]
pub mod win;

pub use bureau::{Bureau, Demande, Fait};
pub use fenetres::Fenetre;
pub use garde::Garde;
