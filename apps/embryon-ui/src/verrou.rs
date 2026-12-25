//! Verrou de la fenêtre : après une absence (réglage `fenetre.verrou_min`) ou à la
//! demande, l'écran se ferme et la page n'obtient plus rien tant que le mot de passe
//! (ou l'empreinte digitale, si un lecteur est branché) n'est pas donné.
//!
//! Le coffre, lui, reste ouvert : l'apprentissage de la nuit et les tâches de fond
//! continuent. Le verrou protège d'une personne qui passe devant l'écran, pas d'un
//! programme malveillant déjà installé sur le PC.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager};

use crate::hello::Porte;

/// Commandes de la page encore permises fenêtre verrouillée.
const PERMISES: &[&str] = &[
    "verrou_ouvrir",
    "verrou_etat",
    "quitter",
    "navigateur_placer",
    "avatar_visible",
];

pub struct Verrou {
    ferme: AtomicBool,
    /// Le coffre a été ouvert : avant cela, l'écran d'entrée protège déjà tout.
    ouvert_une_fois: AtomicBool,
    derniere: Mutex<Instant>,
    /// Essais ratés de suite : chaque essai de plus attend plus longtemps.
    rates: Mutex<u32>,
    coffre: PathBuf,
    delai: Option<Duration>,
    app: AppHandle,
}

impl Verrou {
    pub fn new(coffre: PathBuf, minutes: u64, app: AppHandle) -> Arc<Self> {
        let v = Arc::new(Self {
            ferme: AtomicBool::new(false),
            ouvert_une_fois: AtomicBool::new(false),
            derniere: Mutex::new(Instant::now()),
            rates: Mutex::new(0),
            coffre,
            delai: (minutes > 0).then(|| Duration::from_secs(minutes * 60)),
            app,
        });
        if let Some(delai) = v.delai {
            let faible = Arc::downgrade(&v);
            let _ = std::thread::Builder::new()
                .name("embryon-verrou".into())
                .spawn(move || loop {
                    std::thread::sleep(Duration::from_secs(5));
                    let Some(v) = faible.upgrade() else { return };
                    if v.derniere.lock().unwrap().elapsed() >= delai {
                        v.fermer();
                    }
                });
        }
        v
    }

    /// Le coffre vient d'être ouvert.
    pub fn coffre_ouvert(&self) {
        self.ouvert_une_fois.store(true, Ordering::SeqCst);
        self.activite();
    }

    /// Jérémie est là (frappe, clic, message dit).
    pub fn activite(&self) {
        *self.derniere.lock().unwrap() = Instant::now();
    }

    pub fn est_ferme(&self) -> bool {
        self.ferme.load(Ordering::SeqCst)
    }

    /// La page peut-elle appeler cette commande maintenant ?
    pub fn permet(&self, commande: &str) -> bool {
        !self.est_ferme() || PERMISES.contains(&commande)
    }

    pub fn fermer(&self) {
        if self.ouvert_une_fois.load(Ordering::SeqCst) && !self.ferme.swap(true, Ordering::SeqCst) {
            let _ = self.app.emit_to("main", "verrou", true);
        }
    }

    fn rouvrir(&self) {
        *self.rates.lock().unwrap() = 0;
        self.activite();
        self.ferme.store(false, Ordering::SeqCst);
        let _ = self.app.emit_to("main", "verrou", false);
    }
}

#[tauri::command]
pub fn verrou_activite(v: tauri::State<'_, Arc<Verrou>>) {
    v.activite();
}

#[tauri::command]
pub fn verrou_fermer(v: tauri::State<'_, Arc<Verrou>>) {
    v.fermer();
}

/// (verrouillée, lecteur d'empreinte présent) : la page le demande en s'affichant.
#[tauri::command]
pub fn verrou_etat(
    v: tauri::State<'_, Arc<Verrou>>,
    porte: tauri::State<'_, Arc<Porte>>,
) -> (bool, bool) {
    (v.est_ferme(), porte.lecteur())
}

/// Rouvre avec le mot de passe, ou avec l'empreinte digitale si `mdp` est absent.
#[tauri::command]
pub async fn verrou_ouvrir(app: AppHandle, mdp: Option<String>) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let v = app.state::<Arc<Verrou>>().inner().clone();
        // Un seul essai à la fois : le délai ne se contourne pas en parallèle.
        let ok = {
            let mut rates = v.rates.lock().unwrap();
            if *rates >= 3 {
                std::thread::sleep(Duration::from_secs(u64::from((*rates - 2).min(6)) * 5));
            }
            let ok = match mdp {
                Some(m) => match embryon_memory::Vault::open(&v.coffre, &m) {
                    Ok(_) => true,
                    Err(embryon_memory::UnlockError::WrongSecret) => false,
                    Err(e) => return Err(e.to_string()),
                },
                None => {
                    let p = app.state::<Arc<Porte>>().inner().clone();
                    p.lecteur() && p.verifier("Embryon : confirme que c'est bien toi")
                }
            };
            if !ok {
                *rates += 1;
            }
            ok
        };
        if ok {
            v.rouvrir();
        }
        Ok(ok)
    })
    .await
    .map_err(|e| e.to_string())?
}
