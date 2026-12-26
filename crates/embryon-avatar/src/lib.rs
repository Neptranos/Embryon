//! Avatar d'Embryon (phase 6) : une boule de lumière qui flotte sur le bureau.
//!
//! Cette bibliothèque ne contient que le **comportement**, sans fenêtre ni capture :
//! elle reçoit ce qui se passe (curseur, activité de Jérémie, de l'agent, écran
//! autorisé ou non) et décide où aller, quelle expression prendre, quand jeter un
//! œil à l'écran et quoi montrer. La fenêtre Windows (Tauri) et, plus tard,
//! l'application Android ne font qu'exécuter ces décisions.
//!
//! Elle ne sait **rien lancer** : ni programme, ni clic, ni frappe. Ses seules
//! sorties sont une position, une expression, une bulle de texte et une cible à
//! éclairer.

pub mod apparence;
pub mod apprentissage;
pub mod cerveau;
pub mod ecrans;
pub mod elan;
pub mod geometrie;
pub mod geste;
pub mod hasard;
pub mod humeur;
pub mod pointage;
pub mod regard;

pub use cerveau::{Activite, Cerveau, Entrees, Expression, Place, Sortie};
pub use geometrie::{Rect, Vec2};
pub use pointage::Cible;
pub use regard::{Curiosite, CycleEcran, Vignette};
