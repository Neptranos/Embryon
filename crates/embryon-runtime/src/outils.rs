//! Boîte à outils de l'agent : ce qu'Embryon peut faire en plus de parler
//! (regarder l'écran, naviguer…). L'implémentation vit dans l'application qui
//! possède les capteurs et le navigateur ; l'agent ne connaît que ce contrat.

use embryon_llm::{ToolCall, ToolSpec};
use serde_json::{json, Value};

/// Résultat d'un outil.
#[derive(Debug, Clone, Default)]
pub struct ToolOutput {
    /// Réponse donnée au modèle (objet JSON).
    pub response: Value,
    /// Images jointes (JPEG/PNG), par exemple une capture d'écran.
    pub images: Vec<Vec<u8>>,
    /// Réussi ?
    pub ok: bool,
    /// Résumé d'une ligne pour l'interface.
    pub resume: String,
}

impl ToolOutput {
    /// Réussite.
    pub fn ok(resume: impl Into<String>, response: Value) -> Self {
        Self {
            response,
            images: Vec::new(),
            ok: true,
            resume: resume.into(),
        }
    }

    /// Réussite avec une image.
    pub fn with_image(mut self, jpeg: Vec<u8>) -> Self {
        self.images.push(jpeg);
        self
    }

    /// Échec : le modèle reçoit l'erreur et peut l'expliquer.
    pub fn erreur(message: impl Into<String>) -> Self {
        let message = message.into();
        Self {
            response: json!({"erreur": message}),
            images: Vec::new(),
            ok: false,
            resume: message,
        }
    }
}

/// Ce que l'application met à disposition de l'agent.
pub trait ToolBox: Send {
    /// Outils déclarés au modèle.
    fn specs(&self) -> Vec<ToolSpec>;
    /// Consignes ajoutées à l'invite système (prudence, mode d'emploi).
    fn consignes(&self) -> String;
    /// Exécute un appel (peut attendre une validation de Jérémie).
    fn call(&mut self, call: &ToolCall) -> ToolOutput;
}

/// Nombre maximal d'appels d'outils pour une seule réponse.
pub const MAX_ETAPES: usize = 12;
