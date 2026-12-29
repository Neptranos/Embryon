//! Perception d'Embryon : écran, caméra, micro et accessoires.
//!
//! Chaque capteur a un interrupteur et un voyant ([`Capteurs`]). Par défaut seul
//! le micro est allumé (il n'écoute que le mot d'éveil) ; l'écran, la caméra et
//! les accessoires s'allument à la demande de Jérémie. Les images capturées
//! restent en mémoire vive : elles sont envoyées au modèle puis oubliées, seul ce
//! qu'Embryon en retient peut entrer dans sa mémoire (chiffrée).

pub mod accessoires;
pub mod ambiance;
pub mod camera;
pub mod capteurs;
pub mod courtier;
pub mod decouverte;
pub mod ecran;
pub mod image_util;

pub use accessoires::{lister as lister_accessoires, Accessoire, Changement};
pub use capteurs::{Capteur, Capteurs, EtatCapteur};
pub use decouverte::{decouvrir, Appareil};
pub use image_util::{detailler, reduire};
