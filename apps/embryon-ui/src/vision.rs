//! Vision en direct (à la Gemini Live) : tant qu'elle est active, la caméra reste
//! ouverte et l'image la plus récente est jointe à chaque message de Jérémie,
//! tapé ou dit. Rien n'est écrit sur le disque.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use embryon_core::config::PerceptionConfig;
use embryon_perception::camera::FluxCamera;
use embryon_perception::capteurs::Usage;
use embryon_perception::{Capteur, Capteurs};

/// Précisé au modèle avec le message quand l'image vient de la vision en direct.
const NOTE: &str =
    "(Vision en direct : l'image jointe est ce que voit la caméra de Jérémie en ce moment.)";

pub struct VisionDirecte {
    cfg: PerceptionConfig,
    capteurs: Arc<Capteurs>,
    flux: Mutex<Option<(FluxCamera, Usage)>>,
    /// Écran en direct : son image est jointe quand la caméra n'en donne pas.
    ecran: std::sync::OnceLock<Arc<crate::ecran_direct::EcranDirect>>,
}

impl VisionDirecte {
    pub fn new(cfg: PerceptionConfig, capteurs: Arc<Capteurs>) -> Arc<Self> {
        Arc::new(Self {
            cfg,
            capteurs,
            flux: Mutex::new(None),
            ecran: Default::default(),
        })
    }

    pub fn active(&self) -> bool {
        self.flux.lock().unwrap().is_some()
    }

    /// Allume (Jérémie l'a demandé : la caméra est allumée avec) ou coupe.
    pub fn basculer(&self, actif: bool) -> anyhow::Result<()> {
        let mut f = self.flux.lock().unwrap();
        if !actif {
            f.take();
            return Ok(());
        }
        if f.is_some() {
            return Ok(());
        }
        self.capteurs.basculer(Capteur::Camera, true);
        let usage = self.capteurs.utiliser(Capteur::Camera)?;
        let flux = FluxCamera::demarrer(
            self.cfg.camera,
            self.cfg.taille_max_image,
            self.cfg.qualite_jpeg,
            Duration::from_secs(self.cfg.vision_directe_s.max(1)),
        );
        *f = Some((flux, usage));
        Ok(())
    }

    /// Caméra coupée par son interrupteur : la vision en direct s'arrête aussi.
    pub fn suivre_interrupteur(&self) {
        if !self.capteurs.est_allume(Capteur::Camera) {
            self.flux.lock().unwrap().take();
        }
    }

    /// Erreur du flux (caméra absente…), qui arrête la vision en direct.
    pub fn erreur(&self) -> Option<String> {
        let mut f = self.flux.lock().unwrap();
        let e = f.as_ref().and_then(|(flux, _)| flux.erreur());
        if e.is_some() {
            f.take();
        }
        e
    }

    /// Joint l'image en direct à un message sans image. Rend la note qui l'explique.
    pub fn joindre(
        &self,
        message: &str,
        image: Option<Vec<u8>>,
    ) -> (Option<String>, Option<Vec<u8>>) {
        if image.is_some() {
            return (None, image);
        }
        let derniere = self
            .flux
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|(f, _)| f.derniere());
        match derniere {
            Some(img) => (Some(NOTE.to_owned()), Some(img)),
            None => {
                match self.ecran.get().and_then(|e| {
                    e.joindre(embryon_runtime::contexte::parle_de_ce_quil_voit(message))
                }) {
                    Some((note, img)) => (Some(note), img),
                    None => (None, None),
                }
            }
        }
    }

    /// Branche l'écran en direct.
    pub fn brancher_ecran(&self, e: Arc<crate::ecran_direct::EcranDirect>) {
        let _ = self.ecran.set(e);
    }
}
