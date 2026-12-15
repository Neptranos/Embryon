//! Mémoire persistante : base SQLCipher (chiffrée par la clé du coffre) avec
//! recherche plein texte (FTS5) et recherche par le sens (sqlite-vec).
//!
//! Tables :
//! - `conversations`, `messages` : tout ce qui a été dit ;
//! - `souvenirs` : ce qu'Embryon retient (faits, préférences, humeurs, corrections) ;
//! - `souvenirs_fts` : index plein texte des souvenirs ;
//! - `souvenirs_vec` : vecteurs des souvenirs (créée dès que la dimension est connue).

use std::path::Path;
use std::sync::Once;

use anyhow::{bail, Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use crate::vault::Vault;

/// Nom du fichier de base dans le dossier du coffre.
pub const DB_FILE: &str = "memoire.db";

const SCHEMA_VERSION: i64 = 1;

/// Genre de souvenir.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum MemoryKind {
    /// Un fait (« Jérémie a un PC avec une RX 6900 XT »).
    Fait,
    /// Une préférence (« préfère les réponses courtes »).
    Preference,
    /// Une humeur ou un état (« fatigué ce soir »).
    Humeur,
    /// Une correction apportée à Embryon.
    Correction,
}

impl MemoryKind {
    /// Nom stocké en base.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fait => "fait",
            Self::Preference => "preference",
            Self::Humeur => "humeur",
            Self::Correction => "correction",
        }
    }

    /// Lit un nom (tolère accents et majuscules).
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "fait" => Some(Self::Fait),
            "preference" | "préférence" => Some(Self::Preference),
            "humeur" => Some(Self::Humeur),
            "correction" => Some(Self::Correction),
            _ => None,
        }
    }
}

/// Un souvenir.
#[derive(Debug, Clone, Serialize)]
pub struct MemoryItem {
    /// Identifiant.
    pub id: i64,
    /// Genre.
    pub kind: MemoryKind,
    /// Texte.
    pub content: String,
    /// Importance de 1 à 5.
    pub importance: i64,
    /// Date de création (RFC 3339).
    pub created_at: String,
}

/// Un message de conversation stocké.
#[derive(Debug, Clone, Serialize)]
pub struct StoredMessage {
    /// « user », « assistant » ou « system ».
    pub role: String,
    /// Texte.
    pub content: String,
    /// Date (RFC 3339).
    pub created_at: String,
}

/// La mémoire d'Embryon, ouverte.
pub struct Memory {
    conn: Connection,
    dim: Option<usize>,
}

fn register_sqlite_vec() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        // sqlite-vec s'enregistre pour toutes les connexions ouvertes ensuite.
        #[allow(clippy::missing_transmute_annotations)]
        rusqlite::ffi::sqlite3_auto_extension(Some(std::mem::transmute(
            sqlite_vec::sqlite3_vec_init as *const (),
        )));
    });
}

fn now() -> String {
    chrono::Local::now().to_rfc3339()
}

impl Memory {
    /// Ouvre (ou crée) la mémoire du coffre.
    pub fn open(vault: &Vault) -> Result<Self> {
        Self::open_path(&vault.dir().join(DB_FILE), &vault.sqlcipher_key())
    }

    fn open_path(path: &Path, key: &str) -> Result<Self> {
        register_sqlite_vec();
        let conn =
            Connection::open(path).with_context(|| format!("ouverture de {}", path.display()))?;
        conn.pragma_update(None, "key", key)?;
        // Première lecture : échoue si la clé est mauvaise.
        conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
            r.get::<_, i64>(0)
        })
        .context("mémoire illisible : clé incorrecte ou fichier abîmé")?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let mut mem = Self { conn, dim: None };
        mem.migrate()?;
        mem.dim = mem.meta("embedding_dim")?.and_then(|d| d.parse().ok());
        Ok(mem)
    }

    fn migrate(&self) -> Result<()> {
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS meta (cle TEXT PRIMARY KEY, valeur TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS conversations (
                 id INTEGER PRIMARY KEY,
                 debut TEXT NOT NULL,
                 titre TEXT
             );
             CREATE TABLE IF NOT EXISTS messages (
                 id INTEGER PRIMARY KEY,
                 conversation INTEGER NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
                 role TEXT NOT NULL,
                 contenu TEXT NOT NULL,
                 date TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS messages_conv ON messages(conversation, id);
             CREATE TABLE IF NOT EXISTS souvenirs (
                 id INTEGER PRIMARY KEY,
                 genre TEXT NOT NULL,
                 contenu TEXT NOT NULL,
                 importance INTEGER NOT NULL DEFAULT 3,
                 source INTEGER REFERENCES conversations(id) ON DELETE SET NULL,
                 cree TEXT NOT NULL,
                 utilise TEXT
             );
             CREATE VIRTUAL TABLE IF NOT EXISTS souvenirs_fts USING fts5(
                 contenu, content='souvenirs', content_rowid='id', tokenize='unicode61 remove_diacritics 2'
             );
             CREATE TRIGGER IF NOT EXISTS souvenirs_ai AFTER INSERT ON souvenirs BEGIN
                 INSERT INTO souvenirs_fts(rowid, contenu) VALUES (new.id, new.contenu);
             END;
             CREATE TRIGGER IF NOT EXISTS souvenirs_ad AFTER DELETE ON souvenirs BEGIN
                 INSERT INTO souvenirs_fts(souvenirs_fts, rowid, contenu) VALUES ('delete', old.id, old.contenu);
             END;
             CREATE TRIGGER IF NOT EXISTS souvenirs_au AFTER UPDATE OF contenu ON souvenirs BEGIN
                 INSERT INTO souvenirs_fts(souvenirs_fts, rowid, contenu) VALUES ('delete', old.id, old.contenu);
                 INSERT INTO souvenirs_fts(rowid, contenu) VALUES (new.id, new.contenu);
             END;",
        )?;
        self.set_meta("schema", &SCHEMA_VERSION.to_string())?;
        Ok(())
    }

    /// Lit une valeur de la table `meta`.
    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT valeur FROM meta WHERE cle = ?1", [key], |r| {
                r.get(0)
            })
            .optional()?)
    }

    /// Écrit une valeur dans la table `meta`.
    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO meta(cle, valeur) VALUES (?1, ?2)
             ON CONFLICT(cle) DO UPDATE SET valeur = excluded.valeur",
            params![key, value],
        )?;
        Ok(())
    }

    /// Fixe la dimension des vecteurs (celle du modèle d'embeddings) et crée l'index.
    /// Changer de modèle d'embeddings vide l'index (les souvenirs restent).
    pub fn set_embedding_dim(&mut self, dim: usize, model_name: &str) -> Result<()> {
        if self.dim == Some(dim) && self.meta("embedding_model")?.as_deref() == Some(model_name) {
            return Ok(());
        }
        self.conn
            .execute_batch("DROP TABLE IF EXISTS souvenirs_vec;")?;
        self.conn.execute_batch(&format!(
            "CREATE VIRTUAL TABLE souvenirs_vec USING vec0(embedding float[{dim}] distance_metric=cosine);"
        ))?;
        self.set_meta("embedding_dim", &dim.to_string())?;
        self.set_meta("embedding_model", model_name)?;
        self.dim = Some(dim);
        Ok(())
    }

    /// Souvenirs qui n'ont pas encore de vecteur (après un changement de modèle).
    pub fn memories_without_embedding(&self) -> Result<Vec<MemoryItem>> {
        if self.dim.is_none() {
            return self.list_memories(i64::MAX);
        }
        let mut stmt = self.conn.prepare(
            "SELECT id, genre, contenu, importance, cree FROM souvenirs
             WHERE id NOT IN (SELECT rowid FROM souvenirs_vec) ORDER BY id",
        )?;
        let rows = stmt.query_map([], row_to_memory)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    // ----------------------------------------------------------------- conversations

    /// Commence une conversation.
    pub fn new_conversation(&self) -> Result<i64> {
        self.conn
            .execute("INSERT INTO conversations(debut) VALUES (?1)", [now()])?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Enregistre un message.
    pub fn add_message(&self, conversation: i64, role: &str, content: &str) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO messages(conversation, role, contenu, date) VALUES (?1, ?2, ?3, ?4)",
            params![conversation, role, content, now()],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Messages d'une conversation, dans l'ordre.
    pub fn messages(&self, conversation: i64) -> Result<Vec<StoredMessage>> {
        let mut stmt = self.conn.prepare(
            "SELECT role, contenu, date FROM messages WHERE conversation = ?1 ORDER BY id",
        )?;
        let rows = stmt.query_map([conversation], |r| {
            Ok(StoredMessage {
                role: r.get(0)?,
                content: r.get(1)?,
                created_at: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Conversations sans souvenirs extraits (à relire pendant la nuit).
    pub fn conversations_to_review(&self) -> Result<Vec<i64>> {
        let mut stmt = self.conn.prepare(
            "SELECT c.id FROM conversations c
             WHERE EXISTS (SELECT 1 FROM messages m WHERE m.conversation = c.id)
               AND NOT EXISTS (SELECT 1 FROM meta WHERE cle = 'relue:' || c.id)
             ORDER BY c.id",
        )?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Marque une conversation comme relue.
    pub fn mark_reviewed(&self, conversation: i64) -> Result<()> {
        self.set_meta(&format!("relue:{conversation}"), &now())
    }

    // ----------------------------------------------------------------- souvenirs

    /// Ajoute un souvenir, avec son vecteur si disponible.
    pub fn add_memory(
        &self,
        kind: MemoryKind,
        content: &str,
        importance: i64,
        source: Option<i64>,
        embedding: Option<&[f32]>,
    ) -> Result<i64> {
        let content = content.trim();
        if content.is_empty() {
            bail!("souvenir vide");
        }
        self.conn.execute(
            "INSERT INTO souvenirs(genre, contenu, importance, source, cree) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![kind.as_str(), content, importance.clamp(1, 5), source, now()],
        )?;
        let id = self.conn.last_insert_rowid();
        if let Some(e) = embedding {
            self.set_memory_embedding(id, e)?;
        }
        Ok(id)
    }

    /// Enregistre (ou remplace) le vecteur d'un souvenir.
    pub fn set_memory_embedding(&self, id: i64, embedding: &[f32]) -> Result<()> {
        let Some(dim) = self.dim else {
            bail!("dimension des vecteurs inconnue : appelle set_embedding_dim d'abord");
        };
        if embedding.len() != dim {
            bail!("vecteur de dimension {} au lieu de {dim}", embedding.len());
        }
        self.conn
            .execute("DELETE FROM souvenirs_vec WHERE rowid = ?1", [id])?;
        self.conn.execute(
            "INSERT INTO souvenirs_vec(rowid, embedding) VALUES (?1, ?2)",
            params![id, f32_bytes(embedding)],
        )?;
        Ok(())
    }

    /// Supprime un souvenir.
    pub fn delete_memory(&self, id: i64) -> Result<bool> {
        if self.dim.is_some() {
            self.conn
                .execute("DELETE FROM souvenirs_vec WHERE rowid = ?1", [id])?;
        }
        Ok(self
            .conn
            .execute("DELETE FROM souvenirs WHERE id = ?1", [id])?
            > 0)
    }

    /// Derniers souvenirs.
    pub fn list_memories(&self, limit: i64) -> Result<Vec<MemoryItem>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, genre, contenu, importance, cree FROM souvenirs ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit], row_to_memory)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Nombre de souvenirs.
    pub fn count_memories(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT count(*) FROM souvenirs", [], |r| r.get(0))?)
    }

    /// Recherche par le sens : les `k` souvenirs les plus proches du vecteur.
    /// Renvoie (souvenir, distance cosinus).
    pub fn search_by_embedding(
        &self,
        embedding: &[f32],
        k: usize,
    ) -> Result<Vec<(MemoryItem, f64)>> {
        if self.dim.is_none() {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT s.id, s.genre, s.contenu, s.importance, s.cree, v.distance
             FROM (SELECT rowid, distance FROM souvenirs_vec
                   WHERE embedding MATCH ?1 AND k = ?2) v
             JOIN souvenirs s ON s.id = v.rowid
             ORDER BY v.distance",
        )?;
        let rows = stmt.query_map(params![f32_bytes(embedding), k as i64], |r| {
            Ok((row_to_memory(r)?, r.get::<_, f64>(5)?))
        })?;
        let out = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        self.touch(out.iter().map(|(m, _)| m.id))?;
        Ok(out)
    }

    /// Recherche plein texte (mots-clés, sans accents ni casse).
    pub fn search_text(&self, query: &str, k: usize) -> Result<Vec<MemoryItem>> {
        let terms: Vec<String> = query
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.chars().count() >= 3)
            .map(|w| format!("\"{w}\""))
            .collect();
        if terms.is_empty() {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT s.id, s.genre, s.contenu, s.importance, s.cree
             FROM souvenirs_fts f JOIN souvenirs s ON s.id = f.rowid
             WHERE souvenirs_fts MATCH ?1 ORDER BY rank LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![terms.join(" OR "), k as i64], row_to_memory)?;
        let out = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        self.touch(out.iter().map(|m| m.id))?;
        Ok(out)
    }

    fn touch(&self, ids: impl Iterator<Item = i64>) -> Result<()> {
        let date = now();
        for id in ids {
            self.conn.execute(
                "UPDATE souvenirs SET utilise = ?1 WHERE id = ?2",
                params![date, id],
            )?;
        }
        Ok(())
    }
}

fn row_to_memory(r: &rusqlite::Row<'_>) -> rusqlite::Result<MemoryItem> {
    let kind: String = r.get(1)?;
    Ok(MemoryItem {
        id: r.get(0)?,
        kind: MemoryKind::parse(&kind).unwrap_or(MemoryKind::Fait),
        content: r.get(2)?,
        importance: r.get(3)?,
        created_at: r.get(4)?,
    })
}

fn f32_bytes(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::{KdfParams, Vault};

    fn setup() -> (tempfile::TempDir, Vault) {
        let dir = tempfile::tempdir().unwrap();
        let (v, _) = Vault::create(
            dir.path(),
            "mot de passe test",
            KdfParams::insecure_for_tests(),
        )
        .unwrap();
        (dir, v)
    }

    #[test]
    fn data_is_encrypted_on_disk_and_wrong_key_fails() {
        let (dir, v) = setup();
        {
            let m = Memory::open(&v).unwrap();
            m.add_memory(MemoryKind::Fait, "Le chat s'appelle Pixel", 3, None, None)
                .unwrap();
        }
        let raw = std::fs::read(dir.path().join(DB_FILE)).unwrap();
        assert!(!raw.windows(5).any(|w| w == b"Pixel"));
        assert!(!raw.starts_with(b"SQLite format 3"));
        assert!(Memory::open_path(
            &dir.path().join(DB_FILE),
            &format!("x'{}'", "00".repeat(32))
        )
        .is_err());

        let v2 = Vault::open(dir.path(), "mot de passe test").unwrap();
        let m = Memory::open(&v2).unwrap();
        assert_eq!(m.count_memories().unwrap(), 1);
    }

    #[test]
    fn conversations_and_review_queue() {
        let (_d, v) = setup();
        let m = Memory::open(&v).unwrap();
        let c = m.new_conversation().unwrap();
        m.add_message(c, "user", "Bonjour").unwrap();
        m.add_message(c, "assistant", "Salut !").unwrap();
        assert_eq!(m.messages(c).unwrap().len(), 2);
        assert_eq!(m.conversations_to_review().unwrap(), vec![c]);
        m.mark_reviewed(c).unwrap();
        assert!(m.conversations_to_review().unwrap().is_empty());
    }

    #[test]
    fn vector_and_text_search() {
        let (_d, v) = setup();
        let mut m = Memory::open(&v).unwrap();
        m.set_embedding_dim(3, "test").unwrap();
        let a = m
            .add_memory(
                MemoryKind::Preference,
                "Aime le café très serré",
                4,
                None,
                Some(&[1.0, 0.0, 0.0]),
            )
            .unwrap();
        let b = m
            .add_memory(
                MemoryKind::Fait,
                "Possède une Radeon RX 6900 XT",
                3,
                None,
                Some(&[0.0, 1.0, 0.0]),
            )
            .unwrap();
        let hits = m.search_by_embedding(&[0.9, 0.1, 0.0], 1).unwrap();
        assert_eq!(hits[0].0.id, a);
        let hits = m.search_text("radeon", 5).unwrap();
        assert_eq!(hits[0].id, b);
        // Recherche insensible aux accents.
        assert_eq!(m.search_text("CAFE", 5).unwrap()[0].id, a);
        assert!(m.delete_memory(a).unwrap());
        assert!(m.search_text("cafe", 5).unwrap().is_empty());
        assert_eq!(m.search_by_embedding(&[1.0, 0.0, 0.0], 5).unwrap().len(), 1);
    }

    #[test]
    fn changing_embedding_model_resets_index() {
        let (_d, v) = setup();
        let mut m = Memory::open(&v).unwrap();
        m.set_embedding_dim(2, "a").unwrap();
        m.add_memory(MemoryKind::Fait, "x un", 3, None, Some(&[1.0, 0.0]))
            .unwrap();
        assert!(m.memories_without_embedding().unwrap().is_empty());
        m.set_embedding_dim(4, "b").unwrap();
        assert_eq!(m.memories_without_embedding().unwrap().len(), 1);
    }
}
