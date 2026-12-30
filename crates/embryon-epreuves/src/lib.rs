//! Épreuves exigeantes d'Embryon (demande de Jérémie du 25/12 : « ce qu'il y a de plus
//! poussé, de plus technique »).
//!
//! - [`banque`] : l'examen, à partir de bancs ouverts et reconnus, **jamais appris** ;
//! - [`neufs`] : des questions fabriquées pour chaque examen (reasoning-gym), donc
//!   forcément jamais vues ;
//! - [`juge`] : juger une réponse en l'exécutant dans le bac à sable, sans se laisser
//!   tromper par un programme qui s'arrête avant les tests ;
//! - [`examen`] : passer l'examen, reprendre après une coupure ;
//! - [`serveur`] : faire répondre n'importe quel modèle GGUF par le serveur officiel de
//!   llama.cpp, pour départager deux modèles à conditions égales ;
//! - [`stats`] : séparer un vrai progrès du hasard ;
//! - [`rapport`] : le compte rendu lisible ;
//! - [`reflexion`] : quand réfléchir avant de répondre, et ce que cela coûte ;
//! - [`pieges`] : essais pour piéger le bac à sable, le banc de la nuit et le coffre.
//!
//! Ce crate ne dépend pas de llama.cpp : le modèle lui est fourni par [`examen::Modele`].

pub mod banque;
pub mod examen;
pub mod juge;
pub mod neufs;
pub mod pieges;
pub mod rapport;
pub mod reflexion;
pub mod serveur;
pub mod stats;
