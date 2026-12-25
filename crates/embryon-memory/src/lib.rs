//! Coffre chiffré et mémoire persistante d'Embryon.
//!
//! - [`Vault`] : clé maîtresse enveloppée par le mot de passe et un code de secours.
//! - [`Memory`] : base SQLCipher chiffrée par cette clé (conversations, souvenirs),
//!   avec recherche plein texte et recherche par le sens (sqlite-vec).
//! - [`sauvegarde`] : copies datées du coffre, vérifiées, et leur restauration.
//! - [`Sceau`] : fichiers personnels chiffrés hors de la base (experts appris).

mod rappel;
pub mod sauvegarde;
mod sceau;
mod store;
mod vault;

pub use sceau::{est_scelle, FichierOuvert, Sceau, EXTENSION_SCELLEE};

pub use store::{
    AvisLigne, ChunkHit, ConversationInfo, DocumentInfo, JournalLine, Memory, MemoryItem,
    MemoryKind, MessageTrouve, StoredMessage, DB_FILE,
};
pub use vault::{KdfParams, UnlockError, Vault, HEADER_FILE};
