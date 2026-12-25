//! Création et retouche d'images et de vidéos depuis la fenêtre. Les outils du modèle
//! ne font que mettre le travail en file : l'agent le lance après sa réponse, Gemma
//! déchargée de la carte graphique (choix de Jérémie), puis reprend la conversation.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use embryon_images::{Fichiers, Travail};
use embryon_runtime::outils::TravailGpu;
use serde_json::json;
use tauri::{AppHandle, Emitter};

/// Dernières pièces utilisables pour une retouche : image jointe par Jérémie ou
/// dernière image créée ; vidéo jointe par Jérémie.
#[derive(Default)]
pub struct Pieces {
    pub image: Option<Vec<u8>>,
    pub video: Option<(Vec<u8>, String)>,
}

pub type PiecesPartagees = Arc<Mutex<Pieces>>;

fn b64(o: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(o)
}

/// Prépare le travail à lancer carte graphique libérée.
pub fn travail(
    t: Travail,
    titre: String,
    home: PathBuf,
    app: AppHandle,
    pieces: PiecesPartagees,
) -> TravailGpu {
    let _ = app.emit("creation_prevue", json!({ "titre": titre }));
    Box::new(move || {
        let _ = app.emit("creation_debut", json!({ "titre": titre }));
        let debut = std::time::Instant::now();
        let f = Fichiers::dans(&home);
        match embryon_images::executer(&f, &t, &home.join("images").join("tmp")) {
            Ok(r) => {
                if r.mime.starts_with("image/") {
                    pieces.lock().unwrap().image = Some(r.octets.clone());
                }
                let _ = app.emit(
                    "creation",
                    json!({
                        "titre": titre,
                        "mime": r.mime,
                        "donnees": b64(&r.octets),
                        "secondes": debut.elapsed().as_secs(),
                    }),
                );
            }
            Err(e) => {
                let _ = app.emit(
                    "creation_erreur",
                    json!({ "titre": titre, "message": format!("{e:#}") }),
                );
            }
        }
    })
}
