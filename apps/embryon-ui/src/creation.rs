//! Création et retouche d'images et de vidéos depuis la fenêtre. Les outils du modèle
//! ne font que mettre le travail en file : l'agent le lance après sa réponse, Gemma
//! déchargée de la carte graphique (choix de Jérémie), puis reprend la conversation.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use embryon_images::{Annule, Fichiers, Suivi, Travail};
use embryon_runtime::outils::{Suite, TravailGpu};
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

/// Numéro de la dernière création demandée, et de la dernière annulée (avec toutes celles
/// d'avant).
static PREVUES: AtomicU64 = AtomicU64::new(0);
static ANNULEES: AtomicU64 = AtomicU64::new(0);

/// Annule la création `numero` ; sans numéro, tout ce qui est en cours ou en file.
pub fn annuler(numero: Option<u64>) {
    let n = numero.unwrap_or_else(|| PREVUES.load(Ordering::SeqCst));
    ANNULEES.fetch_max(n, Ordering::SeqCst);
}

#[tauri::command]
pub fn creation_annuler(numero: u64) {
    annuler(Some(numero));
}

struct Suivie {
    numero: u64,
    app: AppHandle,
}

impl Suivi for Suivie {
    fn annule(&self) -> bool {
        self.numero <= ANNULEES.load(Ordering::SeqCst)
    }

    fn avance(&self, faites: u32, total: u32) {
        let _ = self.app.emit(
            "creation_avance",
            json!({ "numero": self.numero, "faites": faites, "total": total }),
        );
    }
}

/// Prépare le travail à lancer carte graphique libérée.
pub fn travail(
    t: Travail,
    titre: String,
    home: PathBuf,
    app: AppHandle,
    pieces: PiecesPartagees,
) -> TravailGpu {
    let numero = PREVUES.fetch_add(1, Ordering::SeqCst) + 1;
    let suivi = Suivie { numero, app };
    let _ = suivi.app.emit(
        "creation_prevue",
        json!({ "numero": numero, "titre": titre }),
    );
    Box::new(move || {
        let app = &suivi.app;
        let _ = app.emit(
            "creation_debut",
            json!({ "numero": numero, "titre": titre }),
        );
        let debut = std::time::Instant::now();
        let f = Fichiers::dans(&home);
        let tmp = home.join("images").join("tmp");
        let r = if suivi.annule() {
            Err(Annule.into())
        } else {
            embryon_images::executer(&f, &t, &tmp, &suivi)
        };
        match r {
            Ok(r) => {
                let image = r.mime.starts_with("image/");
                if image {
                    pieces.lock().unwrap().image = Some(r.octets.clone());
                }
                let ext = if image { "png" } else { "webm" };
                let fichier = crate::affichage::ranger(&home, &titre, ext, &r.octets)
                    .map_err(|e| tracing::warn!("création non rangée : {e:#}"))
                    .ok();
                let _ = app.emit(
                    "creation",
                    json!({
                        "numero": numero,
                        "titre": titre,
                        "mime": r.mime,
                        "donnees": b64(&r.octets),
                        "secondes": debut.elapsed().as_secs(),
                        "fichier": fichier,
                    }),
                );
                Some(Suite {
                    element: fichier.map(|f| {
                        json!({
                            "id": format!("creation-{}", chrono::Local::now().timestamp_millis()),
                            "genre": "fichier", "titre": titre, "contenu": f, "chemin": f,
                        })
                    }),
                    reagir: image,
                    note: if image {
                        format!(
                            "voici le résultat de ta création « {titre} », déjà montré à Jérémie. \
                             Regarde-le : correspond-il à ce qu'il voulait ? Si oui, dis-le-lui en \
                             une phrase courte. S'il y a un vrai défaut (sujet manquant, mauvais \
                             texte, anatomie ratée), dis-le et corrige-le tout de suite avec \
                             retoucher_image, ou recommence avec creer_image."
                        )
                    } else {
                        format!("ta création « {titre} » est finie et montrée à Jérémie.")
                    },
                    image: image.then_some(r.octets),
                })
            }
            Err(e) => {
                let annulee = e.is::<Annule>();
                let _ = app.emit(
                    "creation_erreur",
                    json!({
                        "numero": numero, "titre": titre, "annulee": annulee,
                        "message": format!("{e:#}"),
                    }),
                );
                Some(Suite {
                    note: if annulee {
                        format!("Jérémie a annulé ta création « {titre} ».")
                    } else {
                        format!("ta création « {titre} » a échoué, Jérémie a vu l'erreur : {e:#}")
                    },
                    ..Suite::default()
                })
            }
        }
    })
}
