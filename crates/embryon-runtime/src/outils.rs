//! Boîte à outils de l'agent : ce qu'Embryon peut faire en plus de parler
//! (regarder l'écran, naviguer…). L'implémentation vit dans l'application qui
//! possède les capteurs et le navigateur ; l'agent ne connaît que ce contrat.

pub use embryon_esprit::conscience::{Sante, PREVENIR_MS};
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
    /// Consignes propres à un groupe d'outils (voir [`crate::contexte::GROUPES`]), ajoutées
    /// seulement quand il est chargé.
    fn consignes_groupe(&self, _groupe: &str) -> String {
        String::new()
    }
    /// Ce qui entoure Embryon en plus de ses outils (capteurs, avatar, PC), pour sa naissance.
    fn environnement(&self) -> Vec<embryon_naissance::Chose> {
        Vec::new()
    }
    /// Exécute un appel (peut attendre une validation de Jérémie).
    fn call(&mut self, call: &ToolCall) -> ToolOutput;
    /// Un nouveau message de Jérémie commence.
    fn debut_reponse(&mut self) {}
    /// Ce que Jérémie vient d'écrire, après [`Self::debut_reponse`].
    fn message_recu(&mut self, _texte: &str) {}
    /// Une image ou un extrait de document accompagnent le message.
    fn contenu_joint(&mut self) {}
    /// Une autre discussion commence : ce qui a été lu avant n'est plus sous les yeux du modèle.
    fn nouvelle_discussion(&mut self) {}
    /// Cette réponse a-t-elle lu un contenu venu de l'extérieur (page web…), où des
    /// consignes piégées peuvent se cacher ?
    fn contenu_externe(&self) -> bool {
        false
    }
    /// Ce que la discussion a lu, pour juger aussi les outils de l'agent.
    fn barriere(&mut self) -> Option<&mut crate::barriere::Barriere> {
        None
    }
    /// Travaux qui ont besoin de toute la carte graphique (création d'image, de
    /// vidéo), demandés pendant la réponse. L'agent les lance après sa réponse,
    /// modèle déchargé, puis recharge le modèle et reprend la conversation telle quelle.
    fn travaux_gpu(&mut self) -> Vec<TravailGpu> {
        Vec::new()
    }

    /// Applications ouvertes, sans les fenêtres privées ni les siennes (rien si l'interrupteur
    /// « Applications » est coupé).
    fn applications_ouvertes(&self) -> Vec<String> {
        Vec::new()
    }

    /// Ce que Jérémie a coupé (écran, caméra…).
    fn coupes(&self) -> Vec<String> {
        Vec::new()
    }

    /// État des parties d'elle que l'application connaît : organe, santé, détail.
    fn etats(&self) -> Vec<(&'static str, Sante, String)> {
        Vec::new()
    }

    /// Demande l'accord de Jérémie (carte dans la fenêtre). Sans fenêtre : refusé.
    fn accord(&self, _categorie: &str, _titre: &str, _detail: &str) -> bool {
        false
    }
}

/// Travail exécuté carte graphique libérée.
pub type TravailGpu = Box<dyn FnOnce() -> Option<Suite> + Send>;

/// Ce qu'Embryon doit savoir d'un travail terminé.
#[derive(Debug, Clone, Default)]
pub struct Suite {
    /// Ce qui s'est passé, écrit pour elle.
    pub note: String,
    /// Le résultat, à regarder.
    pub image: Option<Vec<u8>>,
    /// Réagir tout de suite (vérifier l'image, expliquer un échec) ; sinon elle le saura au
    /// prochain message.
    pub reagir: bool,
    /// Élément à garder dans la discussion (même forme que l'outil `afficher`).
    pub element: Option<Value>,
}

/// Nombre maximal d'appels d'outils pour une seule réponse.
pub const MAX_ETAPES: usize = 12;
