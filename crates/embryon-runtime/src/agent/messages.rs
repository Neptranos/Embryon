//! Ce que l'interface demande à l'agent, et ce qu'il lui répond.

use embryon_memory::MemoryItem;
use serde::{Deserialize, Serialize};

/// Demandes envoyées à l'agent.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    /// Ouvrir le coffre existant.
    Unlock { password: String },
    /// Créer le coffre (premier lancement).
    Create {
        password: String,
        /// Embryon va naître dans ce coffre (docs/NAISSANCE.md).
        #[serde(default)]
        naissance: bool,
    },
    /// Nouvelle naissance : la vie actuelle est mise de côté, entière, et un coffre neuf
    /// prend sa place avec le même mot de passe.
    NouvelleNaissance {
        password: String,
        /// Une fois le coffre neuf vérifié, effacer les souvenirs de l'ancien pour de bon.
        #[serde(default)]
        oublier: bool,
    },
    /// Mot de passe oublié : code de secours + nouveau mot de passe.
    Recover { code: String, new_password: String },
    /// Message de l'utilisateur, avec éventuellement une image (octets PNG/JPEG…).
    Send {
        text: String,
        #[serde(default, deserialize_with = "crate::octets::lire_option")]
        image: Option<Vec<u8>>,
        /// Numéro choisi par l'appelant, repris par [`Event::Debut`] et [`Event::Answer`].
        #[serde(default)]
        id: u64,
        /// Notes pour cette réponse seulement (humeur, avatar, vision) : ni gardées dans la
        /// conversation, ni apprises.
        #[serde(default)]
        contexte: Option<String>,
    },
    /// Arrêter la réponse en cours (et celles des messages déjà envoyés).
    Stop,
    /// Commencer une nouvelle discussion (les souvenirs restent).
    Reset,
    /// Conversations passées, ou celles qui contiennent ce texte.
    ListConversations {
        #[serde(default)]
        query: Option<String>,
    },
    /// Rouvrir une conversation passée et la continuer.
    OpenConversation { id: i64 },
    /// Effacer une conversation passée (les souvenirs qui en viennent restent).
    DeleteConversation { id: i64 },
    /// Ce qu'Embryon a : documents, tâches de fond, experts, charte.
    ListSavoir,
    /// Retirer un document de la base de savoir.
    DeleteDocument { id: i64 },
    /// Arrêter une tâche de fond.
    AnnulerTache { id: u32 },
    /// Copier le coffre maintenant.
    Sauvegarder,
    /// Lister (ou chercher) les souvenirs.
    ListMemories {
        #[serde(default)]
        query: Option<String>,
    },
    /// Oublier un souvenir.
    Forget { id: i64 },
    /// Retenir un texte.
    Remember { text: String },
    /// Ajouter un document (texte, code, PDF) à la base de savoir.
    AddDocument {
        name: String,
        #[serde(deserialize_with = "crate::octets::lire")]
        bytes: Vec<u8>,
    },
    /// Noter une ligne dans le journal d'activité chiffré (navigation, capteurs…).
    Journal { genre: String, detail: String },
    /// Lire le journal d'activité.
    ListJournal {
        #[serde(default)]
        genre: Option<String>,
    },
    /// Avis de l'utilisateur sur une réponse (👍 / 👎 et correction) : seules les réponses
    /// notées servent à l'évolution autonome.
    Avis {
        question: String,
        reponse: String,
        bon: bool,
        #[serde(default)]
        correction: Option<String>,
    },
    /// Lancer une séance d'évolution tout de suite (sinon : seule, la nuit).
    Evoluer,
    /// Lire une valeur réservée du coffre (empreinte vocale…). Jamais envoyé par l'interface web.
    #[serde(skip_deserializing)]
    Meta { key: String },
    /// Écrire une valeur réservée du coffre (habitudes de Jérémie pour l'humeur…).
    /// Jamais envoyé par l'interface web.
    #[serde(skip_deserializing)]
    SetMeta { key: String, value: String },
    /// Ce qu'elle vient de percevoir (un bruit autour de Jérémie…) : pris en compte par son
    /// état d'esprit, qui choisit d'y réagir ou non. Jamais envoyé par l'interface web.
    #[serde(skip_deserializing)]
    Facteur {
        source: String,
        texte: String,
        valable_min: i64,
        evenement: bool,
    },
    /// Coup d'œil de l'avatar : l'écran (JPEG) et la consigne, lus dans une session à
    /// part (la conversation n'en garde rien). Jamais envoyé par l'interface web.
    #[serde(skip_deserializing)]
    CoupDOeil { image: Vec<u8>, consigne: String },
    /// Il commence à taper ou à parler, trop peu encore pour un [`Request::Brouillon`] : ce n'est
    /// pas le moment de recharger le modèle.
    Present,
    /// Ce que Jérémie a dit ou écrit jusqu'ici d'un message qu'il n'a pas fini : lu
    /// d'avance, et Embryon peut intervenir ([`Event::Intervention`]). Vide : abandonné.
    Brouillon {
        texte: String,
        #[serde(default)]
        voix: bool,
        /// Il hésite encore entre deux mots : lire d'avance, sans se demander s'il faut
        /// intervenir. Cette question coûte un calcul de plus, gardé pour les vraies pauses.
        #[serde(default)]
        lire: bool,
    },
    /// Fermer : relire la conversation, puis arrêter.
    Quit,
}

/// Un expert appris, pour l'affichage.
#[derive(Debug, Clone, Serialize)]
pub struct ExpertInfo {
    pub id: String,
    pub domaine: String,
    pub versions: usize,
    pub utilisations: u64,
}

/// Événements émis par l'agent.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// État initial : un coffre existe-t-il ?
    Status { vault_exists: bool },
    /// Coffre ouvert. `recovery_code` n'est présent qu'à la création.
    Unlocked {
        recovery_code: Option<String>,
        memories: i64,
    },
    /// Étape en cours (chargement…).
    Progress { message: String },
    /// Prêt à discuter.
    Ready {
        model: String,
        vision: bool,
        embeddings: bool,
    },
    /// Où en est sa naissance (rien pour un coffre d'avant).
    Naissance { phase: embryon_naissance::Phase },
    /// Embryon commence à répondre au message de ce numéro. Suivi de [`Event::Answer`] ou
    /// d'[`Event::Echec`].
    Debut { id: u64 },
    /// Embryon va parler d'elle-même, à la suite d'un travail terminé : même déroulé que
    /// [`Event::Debut`], sans message de Jérémie.
    Suite { id: u64 },
    /// Embryon réfléchit avant de répondre (sa réflexion n'est pas montrée).
    Reflexion,
    /// La carte est trop chaude et le calcul ralentit, ou sa température ne se lit plus.
    Chaleur { etat: embryon_llm::chaleur::Etat },
    /// Morceau de réponse.
    Token { text: String },
    /// Réponse terminée.
    Answer {
        text: String,
        /// Tokens du nouveau message. Bien plus : toute la conversation a été relue.
        prompt_tokens: usize,
        prompt_tps: f64,
        gen_tps: f64,
        ctx_used: usize,
        ctx_max: u32,
        memories_used: usize,
        extracts_used: usize,
        /// Message de l'utilisateur auquel répond cette réponse (pour l'avis 👍 / 👎).
        question: String,
        /// Expert (adaptateur LoRA) choisi par l'aiguilleur, s'il y en a un.
        expert: Option<String>,
        /// Numéro du message.
        id: u64,
        /// Arrêtée par l'utilisateur : le texte est incomplet.
        interrompue: bool,
    },
    /// Pas de réponse au message de ce numéro.
    Echec { id: u64, message: String },
    /// Liste de souvenirs.
    Memories { items: Vec<MemoryItem> },
    /// Conversations passées, la plus récente d'abord.
    Conversations {
        items: Vec<embryon_memory::ConversationInfo>,
        /// Celle qui est ouverte.
        courante: i64,
    },
    /// Une conversation rouverte, avec ses messages.
    Conversation {
        id: i64,
        messages: Vec<embryon_memory::StoredMessage>,
        /// Éléments posés dans la discussion, à leur place.
        elements: Vec<crate::contexte::Pose>,
    },
    /// Réponse à [`Request::ListSavoir`].
    Savoir {
        documents: Vec<embryon_memory::DocumentInfo>,
        taches: Vec<embryon_evolution::taches::Tache>,
        experts: Vec<ExpertInfo>,
        charte: String,
    },
    /// Embryon utilise un outil.
    ToolCall {
        name: String,
        args: serde_json::Value,
    },
    /// Outil terminé.
    ToolDone {
        name: String,
        ok: bool,
        resume: String,
    },
    /// Journal d'activité.
    Journal {
        items: Vec<embryon_memory::JournalLine>,
    },
    /// Valeur réservée du coffre (réponse à `Request::Meta`, à ne pas transmettre à l'interface web).
    Meta { key: String, value: Option<String> },
    /// Réponse à un coup d'œil de l'avatar (à ne pas transmettre à la page telle quelle).
    CoupDOeil { reponse: String },
    /// Son humeur de fond, pour l'avatar : valence (-1 à 1) et énergie (0 à 1). `None` : rien
    /// de choisi.
    Humeur { fond: Option<(f32, f32)> },
    /// Embryon intervient avant la fin d'un message ; `voix` : à dire, il parle encore.
    Intervention { texte: String, voix: bool },
    /// Information à afficher.
    Info { message: String },
    /// Erreur (l'agent continue).
    Error { message: String },
    /// Agent arrêté ; souvenirs retenus de la conversation.
    Closed { retained: Vec<String> },
}
