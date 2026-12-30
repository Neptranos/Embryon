//! Mémoire persistante : base SQLCipher (chiffrée par la clé du coffre) avec
//! recherche plein texte (FTS5) et recherche par le sens (sqlite-vec).
//!
//! Tables :
//! - `conversations`, `messages` : tout ce qui a été dit ;
//! - `souvenirs` : ce qu'Embryon retient (faits, préférences, humeurs, corrections) ;
//! - `souvenirs_fts` : index plein texte des souvenirs ;
//! - `souvenirs_vec` : vecteurs des souvenirs (créée dès que la dimension est connue) ;
//! - `souvenirs_archives` : souvenirs remplacés ou dépassés, plus jamais rappelés ;
//! - `documents`, `morceaux`, `morceaux_fts`, `morceaux_vec` : base documentaire (RAG).

use std::path::Path;
use std::sync::Once;

use anyhow::{bail, Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use crate::vault::Vault;

/// Nom du fichier de base dans le dossier du coffre.
pub const DB_FILE: &str = "memoire.db";

/// Changements de la base depuis la version 1, dans l'ordre : le premier mène à la
/// version 2, et ainsi de suite. **Ne jamais modifier une ligne déjà publiée** : en
/// ajouter une.
const MIGRATIONS: &[&str] = &[
    // 2 : souvenirs regroupés et mis à jour, les anciens gardés à part.
    "ALTER TABLE souvenirs ADD COLUMN consolide INTEGER NOT NULL DEFAULT 0;
     CREATE TABLE souvenirs_archives (
         id INTEGER PRIMARY KEY,
         genre TEXT NOT NULL,
         contenu TEXT NOT NULL,
         importance INTEGER NOT NULL,
         cree TEXT NOT NULL,
         archive TEXT NOT NULL,
         raison TEXT NOT NULL
     );",
    // 3 : dernier jour utile d'un rendez-vous ou d'une échéance.
    "ALTER TABLE souvenirs ADD COLUMN jusqua TEXT;",
];

/// Version du schéma que ce programme sait lire.
const SCHEMA_VERSION: i64 = 1 + MIGRATIONS.len() as i64;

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
    /// Dernier jour utile (AAAA-MM-JJ) : rendez-vous, trajet, échéance.
    pub jusqua: Option<String>,
}

impl MemoryItem {
    /// Le rendez-vous ou l'échéance est derrière nous.
    pub fn passe(&self) -> bool {
        self.jusqua
            .as_deref()
            .and_then(|j| j.parse::<chrono::NaiveDate>().ok())
            .is_some_and(|j| j < chrono::Local::now().date_naive())
    }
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

/// Une conversation passée, dans la liste de l'historique.
#[derive(Debug, Clone, Serialize)]
pub struct ConversationInfo {
    /// Identifiant.
    pub id: i64,
    /// Début (RFC 3339).
    pub debut: String,
    /// Date du dernier message.
    pub fin: String,
    /// Titre : le début du premier message de l'utilisateur.
    pub titre: String,
    /// Nombre de messages.
    pub messages: i64,
}

/// Message retrouvé dans une ancienne conversation.
#[derive(Debug, Clone, PartialEq)]
pub struct MessageTrouve {
    pub conversation: i64,
    pub role: String,
    /// Passage autour du premier mot trouvé.
    pub extrait: String,
    pub date: String,
}

/// Minuscules sans accents. Garde un caractère pour un caractère (sauf « œ » et « æ »).
fn simplifier(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à' | 'â' | 'ä' | 'á' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' | 'í' => 'i',
            'ô' | 'ö' | 'ó' => 'o',
            'ù' | 'û' | 'ü' | 'ú' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            c => c,
        })
        .collect()
}

/// Mots utiles d'une recherche : quatre lettres au moins (ou un chiffre, un sigle), sans
/// la marque du pluriel.
fn mots_cherches(s: &str) -> Vec<String> {
    let mut v: Vec<String> = s
        .split(|c: char| !c.is_alphanumeric())
        .filter(|m| {
            m.chars().count() >= 4
                || m.chars().any(|c| c.is_ascii_digit())
                || (m.len() > 1 && m.chars().all(char::is_uppercase))
        })
        .map(|m| {
            let m = simplifier(m);
            match m.strip_suffix(['s', 'x']) {
                Some(r) if r.chars().count() >= 4 => r.to_owned(),
                _ => m,
            }
        })
        .collect();
    v.sort();
    v.dedup();
    v
}

fn extrait(contenu: &str, mots: &[String], max: usize) -> String {
    let c: Vec<char> = contenu.chars().collect();
    if c.len() <= max {
        return contenu.trim().to_owned();
    }
    let simple = simplifier(contenu);
    let premier = mots
        .iter()
        .filter_map(|m| simple.find(m.as_str()))
        .min()
        .map_or(0, |o| simple[..o].chars().count());
    let debut = premier.saturating_sub(max / 4).min(c.len() - max);
    let fin = (debut + max).min(c.len());
    let texte: String = c[debut..fin].iter().collect();
    format!(
        "{}{}{}",
        if debut > 0 { "…" } else { "" },
        texte.trim(),
        if fin < c.len() { "…" } else { "" }
    )
}

/// La mémoire d'Embryon, ouverte.
pub struct Memory {
    pub(crate) conn: Connection,
    /// Clé SQLCipher, pour les copies de sauvegarde et les sous-clés des fichiers scellés.
    pub(crate) cle: zeroize::Zeroizing<String>,
    dim: Option<usize>,
    /// Lignes écrites quand la dernière sauvegarde a été faite (`None` : aucune depuis l'ouverture).
    pub(crate) copie_a: std::cell::Cell<Option<i64>>,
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

/// Un avis de l'utilisateur sur une réponse, en attente de tri.
#[derive(Debug, Clone, Serialize)]
pub struct AvisLigne {
    pub id: i64,
    /// Date (RFC 3339).
    pub date: String,
    pub question: String,
    pub reponse: String,
    pub bon: bool,
    pub correction: Option<String>,
}

/// Une ligne du journal d'activité.
#[derive(Debug, Clone, Serialize)]
pub struct JournalLine {
    /// Identifiant.
    pub id: i64,
    /// Date.
    pub date: String,
    /// Genre (`navigation`, `capteur`, `validation`…).
    pub genre: String,
    /// Détail.
    pub detail: String,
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
        let mut mem = Self {
            conn,
            cle: zeroize::Zeroizing::new(key.to_owned()),
            copie_a: std::cell::Cell::new(None),
            dim: None,
        };
        mem.migrate(path.parent())?;
        mem.dim = mem.meta("embedding_dim")?.and_then(|d| d.parse().ok());
        Ok(mem)
    }

    /// Met la base au format actuel. Une base existante est d'abord sauvegardée, puis
    /// changée d'un bloc : en cas d'échec, elle reste exactement comme avant.
    fn migrate(&mut self, coffre: Option<&Path>) -> Result<()> {
        let existante = self
            .conn
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'meta'",
                [],
                |_| Ok(()),
            )
            .optional()?
            .is_some();
        let version: i64 = if existante {
            self.meta("schema")?
                .and_then(|v| v.parse().ok())
                .unwrap_or(1)
        } else {
            1
        };
        if version > SCHEMA_VERSION {
            bail!(
                "ce coffre a été ouvert par une version plus récente d'Embryon (format {version}, \
                 celle-ci lit jusqu'au format {SCHEMA_VERSION}) : mets Embryon à jour"
            );
        }
        if existante && version == SCHEMA_VERSION {
            return Ok(());
        }
        if let (true, Some(coffre)) = (existante, coffre) {
            let copie = self
                .sauvegarder_avant_format(coffre)
                .context("sauvegarde avant la mise à jour du coffre (rien n'a été changé)")?;
            tracing::info!(
                "coffre sauvegardé dans {} avant sa mise à jour",
                copie.display()
            );
        }
        let tx = self.conn.transaction()?;
        Self::creer_v1(&tx)?;
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version as usize - 1) {
            tx.execute_batch(sql)
                .with_context(|| format!("passage du coffre au format {}", i + 2))?;
        }
        tx.execute(
            "INSERT INTO meta(cle, valeur) VALUES ('schema', ?1)
             ON CONFLICT(cle) DO UPDATE SET valeur = excluded.valeur",
            [SCHEMA_VERSION.to_string()],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Tables de la version 1.
    fn creer_v1(conn: &Connection) -> Result<()> {
        conn.execute_batch(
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
             END;
             CREATE TABLE IF NOT EXISTS documents (
                 id INTEGER PRIMARY KEY,
                 chemin TEXT NOT NULL UNIQUE,
                 titre TEXT NOT NULL,
                 ajoute TEXT NOT NULL,
                 empreinte TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS morceaux (
                 id INTEGER PRIMARY KEY,
                 document INTEGER NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
                 ordre INTEGER NOT NULL,
                 texte TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS morceaux_doc ON morceaux(document, ordre);
             CREATE VIRTUAL TABLE IF NOT EXISTS morceaux_fts USING fts5(
                 texte, content='morceaux', content_rowid='id', tokenize='unicode61 remove_diacritics 2'
             );
             CREATE TRIGGER IF NOT EXISTS morceaux_ai AFTER INSERT ON morceaux BEGIN
                 INSERT INTO morceaux_fts(rowid, texte) VALUES (new.id, new.texte);
             END;
             CREATE TRIGGER IF NOT EXISTS morceaux_ad AFTER DELETE ON morceaux BEGIN
                 INSERT INTO morceaux_fts(morceaux_fts, rowid, texte) VALUES ('delete', old.id, old.texte);
             END;
             CREATE TABLE IF NOT EXISTS journal (
                 id INTEGER PRIMARY KEY,
                 date TEXT NOT NULL,
                 genre TEXT NOT NULL,
                 detail TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS journal_genre ON journal(genre, id);
             CREATE TABLE IF NOT EXISTS avis (
                 id INTEGER PRIMARY KEY,
                 date TEXT NOT NULL,
                 question TEXT NOT NULL,
                 reponse TEXT NOT NULL,
                 bon INTEGER NOT NULL,
                 correction TEXT,
                 traite INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS exemples (
                 id INTEGER PRIMARY KEY,
                 domaine TEXT NOT NULL,
                 contenu TEXT NOT NULL,
                 date TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS exemples_domaine ON exemples(domaine, id);
             CREATE TABLE IF NOT EXISTS experiences (
                 id INTEGER PRIMARY KEY,
                 date TEXT NOT NULL,
                 question TEXT NOT NULL,
                 reponse TEXT NOT NULL,
                 suite TEXT NOT NULL,
                 signal INTEGER NOT NULL,
                 traite INTEGER NOT NULL DEFAULT 0
             );",
        )?;
        Ok(())
    }

    /// Note l'avis de l'utilisateur sur une réponse (👍 / 👎, correction éventuelle).
    pub fn add_avis(
        &self,
        question: &str,
        reponse: &str,
        bon: bool,
        correction: Option<&str>,
    ) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO avis (date, question, reponse, bon, correction) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![now(), question, reponse, bon as i64, correction],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Avis pas encore triés par l'évolution de la nuit.
    pub fn avis_a_trier(&self) -> Result<Vec<AvisLigne>> {
        let mut st = self.conn.prepare(
            "SELECT id, date, question, reponse, bon, correction FROM avis WHERE traite = 0 ORDER BY id",
        )?;
        let v = st
            .query_map([], |r| {
                Ok(AvisLigne {
                    id: r.get(0)?,
                    date: r.get(1)?,
                    question: r.get(2)?,
                    reponse: r.get(3)?,
                    bon: r.get::<_, i64>(4)? != 0,
                    correction: r.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }

    /// Marque des avis comme triés.
    pub fn avis_tries(&self, ids: &[i64]) -> Result<()> {
        for id in ids {
            self.conn
                .execute("UPDATE avis SET traite = 1 WHERE id = ?1", params![id])?;
        }
        Ok(())
    }

    /// Messages d'identifiant supérieur à `apres` : (id, conversation, rôle, texte), dans l'ordre.
    pub fn messages_depuis(&self, apres: i64) -> Result<Vec<(i64, i64, String, String)>> {
        let mut st = self.conn.prepare(
            "SELECT id, conversation, role, contenu FROM messages WHERE id > ?1 ORDER BY id",
        )?;
        let v = st
            .query_map([apres], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }

    /// Vrai si l'utilisateur a déjà noté cette réponse (👍 / 👎).
    pub fn avis_existe(&self, question: &str, reponse: &str) -> Result<bool> {
        Ok(self
            .conn
            .query_row(
                "SELECT 1 FROM avis WHERE question = ?1 AND reponse = ?2 LIMIT 1",
                params![question, reponse],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    /// Note un échange au fil de la journée (expérience compactée) : la question, la
    /// réponse, ce que l'utilisateur a dit ensuite, et le signal lu dans ses mots
    /// (+1, 0, -1). Le tri de la nuit ne relit que ces lignes.
    pub fn add_experience(
        &self,
        question: &str,
        reponse: &str,
        suite: &str,
        signal: i64,
    ) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO experiences (date, question, reponse, suite, signal) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![now(), question, reponse, suite, signal],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Expériences pas encore triées : (id, date, question, réponse, suite, signal).
    #[allow(clippy::type_complexity)]
    pub fn experiences_a_trier(&self) -> Result<Vec<(i64, String, String, String, String, i64)>> {
        let mut st = self.conn.prepare(
            "SELECT id, date, question, reponse, suite, signal FROM experiences WHERE traite = 0 ORDER BY id",
        )?;
        let v = st
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }

    /// Marque des expériences comme triées.
    pub fn experiences_triees(&self, ids: &[i64]) -> Result<()> {
        for id in ids {
            self.conn.execute(
                "UPDATE experiences SET traite = 1 WHERE id = ?1",
                params![id],
            )?;
        }
        Ok(())
    }

    /// Range un exemple d'entraînement vérifié (JSON) tiré des conversations.
    pub fn add_exemple(&self, domaine: &str, contenu: &str, date: &str) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO exemples (domaine, contenu, date) VALUES (?1, ?2, ?3)",
            params![domaine, contenu, date],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Exemples rangés (tous, ou d'un domaine) : (domaine, JSON).
    pub fn exemples(&self, domaine: Option<&str>) -> Result<Vec<(String, String)>> {
        let mut st = self.conn.prepare(
            "SELECT domaine, contenu FROM exemples WHERE ?1 IS NULL OR domaine = ?1 ORDER BY id",
        )?;
        let v = st
            .query_map(params![domaine], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }

    /// Change le domaine d'exemples (fusion de deux experts).
    pub fn renommer_domaine(&self, ancien: &str, nouveau: &str) -> Result<usize> {
        Ok(self.conn.execute(
            "UPDATE exemples SET domaine = ?2 WHERE domaine = ?1",
            params![ancien, nouveau],
        )?)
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
        self.conn.execute_batch(
            "DROP TABLE IF EXISTS souvenirs_vec; DROP TABLE IF EXISTS morceaux_vec;",
        )?;
        self.conn.execute_batch(&format!(
            "CREATE VIRTUAL TABLE souvenirs_vec USING vec0(embedding float[{dim}] distance_metric=cosine);
             CREATE VIRTUAL TABLE morceaux_vec USING vec0(embedding float[{dim}] distance_metric=cosine);"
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
            "SELECT id, genre, contenu, importance, cree, jusqua FROM souvenirs
             WHERE id NOT IN (SELECT rowid FROM souvenirs_vec) ORDER BY id",
        )?;
        let rows = stmt.query_map([], row_to_memory)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    // ----------------------------------------------------------------- journal

    /// Ajoute une ligne au journal d'activité (navigation, capteurs, actions validées).
    /// `genre` : `navigation`, `capteur`, `validation`…
    pub fn journal_add(&self, genre: &str, detail: &str) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO journal(date, genre, detail) VALUES (?1, ?2, ?3)",
            params![now(), genre, detail],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Dernières lignes du journal (les plus récentes d'abord), d'un genre ou de tous.
    pub fn journal(&self, genre: Option<&str>, limit: i64) -> Result<Vec<JournalLine>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, date, genre, detail FROM journal
             WHERE ?1 IS NULL OR genre = ?1 ORDER BY id DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![genre, limit], |r| {
            Ok(JournalLine {
                id: r.get(0)?,
                date: r.get(1)?,
                genre: r.get(2)?,
                detail: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    // ----------------------------------------------------------------- conversations

    /// Commence une conversation.
    pub fn new_conversation(&self) -> Result<i64> {
        self.conn
            .execute("INSERT INTO conversations(debut) VALUES (?1)", [now()])?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Conversations, la plus récente d'abord ; `recherche` ne garde que celles où ce texte
    /// a été écrit.
    pub fn conversations(&self, recherche: &str, limite: i64) -> Result<Vec<ConversationInfo>> {
        let motif = recherche
            .trim()
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        let mut st = self.conn.prepare(
            "SELECT c.id, c.debut, max(m.date), count(m.id),
                    coalesce(c.titre, (SELECT u.contenu FROM messages u
                        WHERE u.conversation = c.id AND u.role = 'user' ORDER BY u.id LIMIT 1), '')
             FROM conversations c JOIN messages m ON m.conversation = c.id
             WHERE ?1 = '' OR EXISTS (SELECT 1 FROM messages x
                 WHERE x.conversation = c.id AND x.contenu LIKE '%' || ?1 || '%' ESCAPE '\\')
             GROUP BY c.id ORDER BY max(m.id) DESC LIMIT ?2",
        )?;
        let v = st
            .query_map(params![motif, limite], |r| {
                let titre: String = r.get(4)?;
                let ligne = titre.split_whitespace().collect::<Vec<_>>().join(" ");
                let mut court: String = ligne.chars().take(80).collect();
                if court.len() < ligne.len() {
                    court.push('…');
                }
                Ok(ConversationInfo {
                    id: r.get(0)?,
                    debut: r.get(1)?,
                    fin: r.get(2)?,
                    messages: r.get(3)?,
                    titre: court,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }

    /// Efface une conversation et ses messages. Les souvenirs qui en viennent restent.
    pub fn delete_conversation(&self, id: i64) -> Result<bool> {
        self.conn
            .execute("DELETE FROM meta WHERE cle = ?1", [format!("relue:{id}")])?;
        self.conn.execute(
            "DELETE FROM meta WHERE cle = ?1",
            [format!("affichage:{id}")],
        )?;
        Ok(self
            .conn
            .execute("DELETE FROM conversations WHERE id = ?1", [id])?
            > 0)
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

    /// Messages qui parlent de ces mots, dans toutes les conversations : ceux qui en
    /// contiennent le plus d'abord, puis les plus récents. Sans accents ni casse, et un
    /// début de mot suffit (« ampli » trouve « amplificateur »).
    pub fn chercher_messages(&self, mots: &str, limite: usize) -> Result<Vec<MessageTrouve>> {
        let voulus = mots_cherches(mots);
        if voulus.is_empty() {
            return Ok(Vec::new());
        }
        let mut st = self
            .conn
            .prepare("SELECT conversation, role, contenu, date FROM messages ORDER BY id DESC")?;
        let mut lignes = st.query([])?;
        let mut v: Vec<(usize, MessageTrouve)> = Vec::new();
        while let Some(l) = lignes.next()? {
            let contenu: String = l.get(2)?;
            let simple = simplifier(&contenu);
            let n = voulus
                .iter()
                .filter(|m| {
                    simple
                        .split(|c: char| !c.is_alphanumeric())
                        .any(|x| x.starts_with(m.as_str()))
                })
                .count();
            if n > 0 {
                v.push((
                    n,
                    MessageTrouve {
                        conversation: l.get(0)?,
                        role: l.get(1)?,
                        extrait: extrait(&contenu, &voulus, 400),
                        date: l.get(3)?,
                    },
                ));
            }
        }
        // Tri stable : à nombre de mots égal, le plus récent reste devant.
        v.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
        let mut par_conversation = std::collections::HashMap::new();
        Ok(v.into_iter()
            .map(|(_, m)| m)
            .filter(|m| {
                let n = par_conversation.entry(m.conversation).or_insert(0);
                *n += 1;
                *n <= 3
            })
            .take(limite)
            .collect())
    }

    /// Conversations sans souvenirs extraits (à relire pendant la nuit).
    pub fn conversations_to_review(&self) -> Result<Vec<i64>> {
        let mut stmt = self.conn.prepare(
            "SELECT c.id FROM conversations c
             WHERE EXISTS (SELECT 1 FROM messages m WHERE m.conversation = c.id)
               AND NOT EXISTS (
                   SELECT 1 FROM meta WHERE cle = 'relue:' || c.id
                   AND (valeur NOT LIKE 'm:%' OR CAST(substr(valeur, 3) AS INTEGER) >=
                        (SELECT MAX(m.id) FROM messages m WHERE m.conversation = c.id)))
             ORDER BY c.id",
        )?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Marque une conversation comme relue jusqu'à ce message : ce qui s'y ajoute ensuite
    /// sera relu à son tour.
    pub fn mark_reviewed(&self, conversation: i64, message: i64) -> Result<()> {
        self.set_meta(&format!("relue:{conversation}"), &format!("m:{message}"))
    }

    /// Dernier message relu d'une conversation (0 : aucun).
    pub fn reviewed_until(&self, conversation: i64) -> Result<i64> {
        Ok(match self.meta(&format!("relue:{conversation}"))? {
            None => 0,
            // Ancien format (une date) : toute la conversation avait été relue.
            Some(v) => v
                .strip_prefix("m:")
                .map(|n| n.parse().unwrap_or(0))
                .unwrap_or(i64::MAX),
        })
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
            "SELECT id, genre, contenu, importance, cree, jusqua FROM souvenirs ORDER BY id DESC LIMIT ?1",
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
            "SELECT s.id, s.genre, s.contenu, s.importance, s.cree, s.jusqua, v.distance
             FROM (SELECT rowid, distance FROM souvenirs_vec
                   WHERE embedding MATCH ?1 AND k = ?2) v
             JOIN souvenirs s ON s.id = v.rowid
             ORDER BY v.distance",
        )?;
        let rows = stmt.query_map(params![f32_bytes(embedding), k as i64], |r| {
            Ok((row_to_memory(r)?, r.get::<_, f64>(6)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Recherche plein texte (mots-clés, sans accents ni casse).
    pub fn search_text(&self, query: &str, k: usize) -> Result<Vec<MemoryItem>> {
        let Some(q) = fts_query(query) else {
            return Ok(Vec::new());
        };
        let mut stmt = self.conn.prepare(
            "SELECT s.id, s.genre, s.contenu, s.importance, s.cree, s.jusqua
             FROM souvenirs_fts f JOIN souvenirs s ON s.id = f.rowid
             WHERE souvenirs_fts MATCH ?1 ORDER BY rank LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![q, k as i64], row_to_memory)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Un souvenir, s'il existe encore.
    pub fn souvenir(&self, id: i64) -> Result<Option<MemoryItem>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, genre, contenu, importance, cree, jusqua FROM souvenirs WHERE id = ?1",
                [id],
                row_to_memory,
            )
            .optional()?)
    }

    /// Note que ces souvenirs viennent de servir.
    pub(crate) fn touch(&self, ids: impl Iterator<Item = i64>) -> Result<()> {
        let date = now();
        // Une seule écriture sur le disque pour tous.
        let tx = self.conn.unchecked_transaction()?;
        for id in ids {
            tx.execute(
                "UPDATE souvenirs SET utilise = ?1 WHERE id = ?2",
                params![date, id],
            )?;
        }
        Ok(tx.commit()?)
    }
}

/// Un document de la base documentaire.
#[derive(Debug, Clone, Serialize)]
pub struct DocumentInfo {
    /// Identifiant.
    pub id: i64,
    /// Chemin d'origine.
    pub path: String,
    /// Titre.
    pub title: String,
    /// Nombre de morceaux.
    pub chunks: i64,
    /// Date d'ajout.
    pub added_at: String,
}

/// Un extrait de document retrouvé.
#[derive(Debug, Clone, Serialize)]
pub struct ChunkHit {
    /// Identifiant du morceau.
    pub id: i64,
    /// Titre du document.
    pub title: String,
    /// Texte du morceau.
    pub text: String,
    /// Distance cosinus (0 = identique) ; `None` pour un résultat plein texte.
    pub distance: Option<f64>,
}

impl Memory {
    /// Empreinte enregistrée pour un chemin (pour sauter les documents inchangés).
    pub fn document_fingerprint(&self, path: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT empreinte FROM documents WHERE chemin = ?1",
                [path],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Ajoute (ou remplace) un document découpé en morceaux, avec leurs vecteurs si fournis.
    pub fn add_document(
        &mut self,
        path: &str,
        title: &str,
        fingerprint: &str,
        chunks: &[(String, Option<Vec<f32>>)],
    ) -> Result<i64> {
        let dim = self.dim;
        let tx = self.conn.transaction()?;
        if let Some(old) = tx
            .query_row("SELECT id FROM documents WHERE chemin = ?1", [path], |r| {
                r.get::<_, i64>(0)
            })
            .optional()?
        {
            if dim.is_some() {
                tx.execute(
                    "DELETE FROM morceaux_vec WHERE rowid IN (SELECT id FROM morceaux WHERE document = ?1)",
                    [old],
                )?;
            }
            tx.execute("DELETE FROM morceaux WHERE document = ?1", [old])?;
            tx.execute("DELETE FROM documents WHERE id = ?1", [old])?;
        }
        tx.execute(
            "INSERT INTO documents(chemin, titre, ajoute, empreinte) VALUES (?1, ?2, ?3, ?4)",
            params![path, title, now(), fingerprint],
        )?;
        let doc = tx.last_insert_rowid();
        for (i, (text, emb)) in chunks.iter().enumerate() {
            tx.execute(
                "INSERT INTO morceaux(document, ordre, texte) VALUES (?1, ?2, ?3)",
                params![doc, i as i64, text],
            )?;
            let id = tx.last_insert_rowid();
            if let (Some(e), Some(d)) = (emb, dim) {
                if e.len() != d {
                    bail!("vecteur de dimension {} au lieu de {d}", e.len());
                }
                tx.execute(
                    "INSERT INTO morceaux_vec(rowid, embedding) VALUES (?1, ?2)",
                    params![id, f32_bytes(e)],
                )?;
            }
        }
        tx.commit()?;
        Ok(doc)
    }

    /// Liste des documents.
    pub fn list_documents(&self) -> Result<Vec<DocumentInfo>> {
        let mut stmt = self.conn.prepare(
            "SELECT d.id, d.chemin, d.titre, d.ajoute,
                    (SELECT count(*) FROM morceaux m WHERE m.document = d.id)
             FROM documents d ORDER BY d.id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(DocumentInfo {
                id: r.get(0)?,
                path: r.get(1)?,
                title: r.get(2)?,
                added_at: r.get(3)?,
                chunks: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Retire un document.
    pub fn delete_document(&self, id: i64) -> Result<bool> {
        if self.dim.is_some() {
            self.conn.execute(
                "DELETE FROM morceaux_vec WHERE rowid IN (SELECT id FROM morceaux WHERE document = ?1)",
                [id],
            )?;
        }
        self.conn
            .execute("DELETE FROM morceaux WHERE document = ?1", [id])?;
        Ok(self
            .conn
            .execute("DELETE FROM documents WHERE id = ?1", [id])?
            > 0)
    }

    /// Un extrait, avec le titre de son document.
    pub(crate) fn extrait(&self, id: i64) -> Result<Option<ChunkHit>> {
        Ok(self
            .conn
            .query_row(
                "SELECT m.id, d.titre, m.texte FROM morceaux m
                 JOIN documents d ON d.id = m.document WHERE m.id = ?1",
                [id],
                |r| {
                    Ok(ChunkHit {
                        id: r.get(0)?,
                        title: r.get(1)?,
                        text: r.get(2)?,
                        distance: None,
                    })
                },
            )
            .optional()?)
    }

    /// Morceaux sans vecteur (après un changement de modèle d'embeddings), précédés du
    /// titre de leur document comme à l'ajout.
    pub fn chunks_without_embedding(&self) -> Result<Vec<(i64, String)>> {
        let sql = if self.dim.is_some() {
            "SELECT m.id, d.titre || char(10) || m.texte FROM morceaux m JOIN documents d ON d.id = m.document
             WHERE m.id NOT IN (SELECT rowid FROM morceaux_vec) ORDER BY m.id"
        } else {
            "SELECT m.id, d.titre || char(10) || m.texte FROM morceaux m JOIN documents d ON d.id = m.document
             ORDER BY m.id"
        };
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Enregistre le vecteur d'un morceau.
    pub fn set_chunk_embedding(&self, id: i64, embedding: &[f32]) -> Result<()> {
        if self.dim != Some(embedding.len()) {
            bail!("dimension de vecteur inattendue");
        }
        self.conn
            .execute("DELETE FROM morceaux_vec WHERE rowid = ?1", [id])?;
        self.conn.execute(
            "INSERT INTO morceaux_vec(rowid, embedding) VALUES (?1, ?2)",
            params![id, f32_bytes(embedding)],
        )?;
        Ok(())
    }

    /// Recherche d'extraits par le sens.
    pub fn search_chunks_by_embedding(&self, embedding: &[f32], k: usize) -> Result<Vec<ChunkHit>> {
        if self.dim.is_none() {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT m.id, d.titre, m.texte, v.distance
             FROM (SELECT rowid, distance FROM morceaux_vec WHERE embedding MATCH ?1 AND k = ?2) v
             JOIN morceaux m ON m.id = v.rowid JOIN documents d ON d.id = m.document
             ORDER BY v.distance",
        )?;
        let rows = stmt.query_map(params![f32_bytes(embedding), k as i64], |r| {
            Ok(ChunkHit {
                id: r.get(0)?,
                title: r.get(1)?,
                text: r.get(2)?,
                distance: Some(r.get(3)?),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Recherche d'extraits par mots-clés.
    pub fn search_chunks_text(&self, query: &str, k: usize) -> Result<Vec<ChunkHit>> {
        let Some(q) = fts_query(query) else {
            return Ok(Vec::new());
        };
        let mut stmt = self.conn.prepare(
            "SELECT m.id, d.titre, m.texte
             FROM morceaux_fts f JOIN morceaux m ON m.id = f.rowid JOIN documents d ON d.id = m.document
             WHERE morceaux_fts MATCH ?1 ORDER BY rank LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![q, k as i64], |r| {
            Ok(ChunkHit {
                id: r.get(0)?,
                title: r.get(1)?,
                text: r.get(2)?,
                distance: None,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }
}

/// Transforme une phrase en requête FTS5 sûre (mots de 3 lettres ou plus, reliés par OR).
fn fts_query(query: &str) -> Option<String> {
    let terms: Vec<String> = query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3)
        .map(|w| format!("\"{w}\""))
        .collect();
    if terms.is_empty() {
        None
    } else {
        Some(terms.join(" OR "))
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
        jusqua: r.get(5)?,
    })
}

fn f32_bytes(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::{KdfParams, Vault};

    #[test]
    fn retrouver_une_ancienne_discussion() {
        let (_dir, vault) = setup();
        let m = Memory::open(&vault).unwrap();
        let a = m.new_conversation().unwrap();
        m.add_message(a, "user", "Mon amplificateur à lampes ronfle.")
            .unwrap();
        let long = format!(
            "{}Vérifie la masse de l'ampli.{}",
            "é ".repeat(600),
            " z".repeat(600)
        );
        m.add_message(a, "assistant", &long).unwrap();
        let b = m.new_conversation().unwrap();
        m.add_message(b, "user", "Il fait beau.").unwrap();
        let v = m.chercher_messages("Amplis, lampes", 8).unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!((v[0].conversation, v[0].role.as_str()), (a, "user"));
        assert!(v[1].extrait.contains("la masse de l'ampli"));
        assert!(v[1].extrait.chars().count() <= 402);
        assert!(m.chercher_messages("le de un", 8).unwrap().is_empty());
        assert!(m.chercher_messages("tondeuse", 8).unwrap().is_empty());
    }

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
    fn ancienne_base_sauvegardee_puis_mise_a_jour() {
        let racine = tempfile::tempdir().unwrap();
        let coffre = racine.path().join("coffre");
        let (v, _) =
            Vault::create(&coffre, "mot de passe", KdfParams::insecure_for_tests()).unwrap();
        {
            // Une base de la version 1, avec un souvenir.
            register_sqlite_vec();
            let c = Connection::open(coffre.join(DB_FILE)).unwrap();
            c.pragma_update(None, "key", v.sqlcipher_key().as_str())
                .unwrap();
            Memory::creer_v1(&c).unwrap();
            c.execute_batch(
                "INSERT INTO meta VALUES ('schema', '1');
                 INSERT INTO souvenirs(genre, contenu, cree) VALUES ('fait', 'Il aime le thé', '2026-12-16');",
            )
            .unwrap();
        }
        let m = Memory::open(&v).unwrap();
        assert_eq!(m.a_consolider(9).unwrap().len(), 1);
        assert_eq!(
            m.meta("schema").unwrap().unwrap(),
            SCHEMA_VERSION.to_string()
        );
        let copies = crate::sauvegarde::lister(&crate::sauvegarde::dossier(&coffre));
        assert_eq!(copies.len(), 1);
        drop(m);
        // Déjà à jour : pas de nouvelle copie. Trop récente : refusée sans y toucher.
        let m = Memory::open(&v).unwrap();
        assert_eq!(
            crate::sauvegarde::lister(&crate::sauvegarde::dossier(&coffre)).len(),
            1
        );
        m.set_meta("schema", "99").unwrap();
        drop(m);
        assert!(Memory::open(&v).is_err());
    }

    /// Le programme est tué au milieu du passage au nouveau format : au lancement suivant, rien
    /// ne manque, et l'ancien coffre complet est dans les sauvegardes.
    #[test]
    fn mise_a_jour_tuee_en_route_ne_perd_rien() {
        const ICI: &str = "EMBRYON_ESSAI_MISE_A_JOUR";
        const N: i64 = 3_000;
        register_sqlite_vec();
        let ouvrir = |coffre: &Path| {
            let v = Vault::open(coffre, "mot de passe").unwrap();
            let c = Connection::open(coffre.join(DB_FILE)).unwrap();
            c.pragma_update(None, "key", v.sqlcipher_key().as_str())
                .unwrap();
            c
        };
        if let Some(coffre) = std::env::var_os(ICI) {
            // Le programme qui va mourir : tout est écrit, rien n'est validé.
            let c = ouvrir(Path::new(&coffre));
            c.pragma_update(None, "cache_size", 5).unwrap();
            c.execute_batch("BEGIN").unwrap();
            for sql in &MIGRATIONS[1..] {
                c.execute_batch(sql).unwrap();
            }
            c.execute_batch(
                "UPDATE souvenirs SET jusqua = '2027-01-01', contenu = 'abîmé';
                 UPDATE meta SET valeur = '3' WHERE cle = 'schema';",
            )
            .unwrap();
            std::process::abort();
        }
        let racine = tempfile::tempdir().unwrap();
        let coffre = racine.path().join("coffre");
        let (v, _) =
            Vault::create(&coffre, "mot de passe", KdfParams::insecure_for_tests()).unwrap();
        {
            // Un coffre au format 2, celui de la version précédente d'Embryon.
            let c = ouvrir(&coffre);
            c.pragma_update(None, "journal_mode", "WAL").unwrap();
            Memory::creer_v1(&c).unwrap();
            c.execute_batch(MIGRATIONS[0]).unwrap();
            c.execute_batch(&format!(
                "INSERT INTO meta VALUES ('schema', '2');
                 WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {N})
                 INSERT INTO souvenirs(genre, contenu, cree)
                 SELECT 'fait', 'Souvenir ' || i || hex(randomblob(200)), '2026-12-16' FROM n;"
            ))
            .unwrap();
        }
        let r = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["mise_a_jour_tuee_en_route_ne_perd_rien", "--nocapture"])
            .env(ICI, &coffre)
            .output()
            .unwrap();
        assert!(!r.status.success(), "il devait être tué");
        let wal = coffre.join(format!("{DB_FILE}-wal"));
        assert!(
            wal.metadata().unwrap().len() > 100_000,
            "rien n'était écrit"
        );

        let intacts = "SELECT count(*) FROM souvenirs WHERE contenu LIKE 'Souvenir %'";
        let m = Memory::open(&v).unwrap();
        assert_eq!(
            m.meta("schema").unwrap().unwrap(),
            SCHEMA_VERSION.to_string()
        );
        let n: i64 = m.conn.query_row(intacts, [], |r| r.get(0)).unwrap();
        assert_eq!(n, N);
        drop(m);
        // La copie d'avant : au format 2, lisible par l'ancienne version, et complète.
        let copies = crate::sauvegarde::lister(&crate::sauvegarde::dossier(&coffre));
        assert_eq!(copies.len(), 1);
        let c = ouvrir(&copies[0]);
        let n: i64 = c.query_row(intacts, [], |r| r.get(0)).unwrap();
        let schema: String = c
            .query_row("SELECT valeur FROM meta WHERE cle = 'schema'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!((n, schema.as_str()), (N, "2"));
    }

    #[test]
    fn journal_is_kept() {
        let (_dir, v) = setup();
        let m = Memory::open(&v).unwrap();
        m.journal_add("navigation", "https://fr.wikipedia.org/")
            .unwrap();
        m.journal_add("capteur", "écran").unwrap();
        assert_eq!(m.journal(None, 10).unwrap().len(), 2);
        let nav = m.journal(Some("navigation"), 10).unwrap();
        assert_eq!(nav.len(), 1);
        assert_eq!(nav[0].detail, "https://fr.wikipedia.org/");
    }

    #[test]
    fn avis_et_exemples() {
        let (_dir, v) = setup();
        let m = Memory::open(&v).unwrap();
        m.add_avis("q1", "r1", true, None).unwrap();
        let id2 = m.add_avis("q2", "r2", false, Some("r2 juste")).unwrap();
        let a = m.avis_a_trier().unwrap();
        assert_eq!(a.len(), 2);
        assert_eq!(a[1].correction.as_deref(), Some("r2 juste"));
        assert!(!a[1].bon);
        m.avis_tries(&[a[0].id]).unwrap();
        assert_eq!(m.avis_a_trier().unwrap()[0].id, id2);
        m.add_exemple("cuisine", "{}", "2026-12-16").unwrap();
        m.add_exemple("jardin", "{}", "2026-12-16").unwrap();
        assert_eq!(m.exemples(None).unwrap().len(), 2);
        assert_eq!(m.renommer_domaine("jardin", "cuisine").unwrap(), 1);
        assert!(m.avis_existe("q1", "r1").unwrap());
        m.add_experience("q", "r", "merci", 1).unwrap();
        let x = m.experiences_a_trier().unwrap();
        assert_eq!((x.len(), x[0].5), (1, 1));
        m.experiences_triees(&[x[0].0]).unwrap();
        assert!(m.experiences_a_trier().unwrap().is_empty());
        assert!(!m.avis_existe("q1", "autre").unwrap());
        let c = m.new_conversation().unwrap();
        let id = m.add_message(c, "user", "bonjour").unwrap();
        m.add_message(c, "assistant", "salut").unwrap();
        let v = m.messages_depuis(id).unwrap();
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].2, "assistant");
        assert_eq!(m.exemples(Some("cuisine")).unwrap().len(), 2);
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
        let c2 = m.new_conversation().unwrap();
        m.add_message(c2, "user", &format!("100% bois {}", "x ".repeat(60)))
            .unwrap();
        m.new_conversation().unwrap(); // vide : pas dans la liste
        let l = m.conversations("", 10).unwrap();
        assert_eq!(l.iter().map(|x| x.id).collect::<Vec<_>>(), [c2, c]);
        assert_eq!((l[1].titre.as_str(), l[1].messages), ("Bonjour", 2));
        assert!(l[0].titre.ends_with('…'));
        assert_eq!(m.conversations("0% b", 10).unwrap().len(), 1);
        assert!(m.conversations("%x%", 10).unwrap().is_empty());
        assert!(m.delete_conversation(c2).unwrap());
        assert!(m.messages(c2).unwrap().is_empty());
        assert_eq!(m.conversations_to_review().unwrap(), vec![c]);
        let dernier = m.messages_depuis(0).unwrap().last().unwrap().0;
        m.mark_reviewed(c, dernier).unwrap();
        assert!(m.conversations_to_review().unwrap().is_empty());
        assert_eq!(m.reviewed_until(c).unwrap(), dernier);
        // La conversation continue : la suite est à relire.
        m.add_message(c, "user", "Autre chose").unwrap();
        assert_eq!(m.conversations_to_review().unwrap(), vec![c]);
        // Ancien format : tout était relu.
        m.set_meta(&format!("relue:{c}"), "2026-12-16 22:00:00")
            .unwrap();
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
    fn documents_add_replace_search_delete() {
        let (_d, v) = setup();
        let mut m = Memory::open(&v).unwrap();
        m.set_embedding_dim(2, "t").unwrap();
        let chunks = vec![
            (
                "La tarte Tatin se cuit à 180 °C.".to_string(),
                Some(vec![1.0, 0.0]),
            ),
            (
                "Le moteur Vulkan tourne sur Radeon.".to_string(),
                Some(vec![0.0, 1.0]),
            ),
        ];
        let _id = m
            .add_document("/docs/a.md", "Notes", "h1", &chunks)
            .unwrap();
        assert_eq!(m.list_documents().unwrap()[0].chunks, 2);
        assert_eq!(
            m.document_fingerprint("/docs/a.md").unwrap().as_deref(),
            Some("h1")
        );
        let hit = &m.search_chunks_by_embedding(&[0.1, 0.9], 1).unwrap()[0];
        assert!(hit.text.contains("Vulkan") && hit.title == "Notes");
        assert!(m.search_chunks_text("tatin", 3).unwrap()[0]
            .text
            .contains("Tatin"));
        // Remplacement : l'ancien contenu disparaît.
        let id2 = m
            .add_document(
                "/docs/a.md",
                "Notes",
                "h2",
                &[("Nouveau texte".to_string(), Some(vec![1.0, 0.0]))],
            )
            .unwrap();

        assert!(m.search_chunks_text("tatin", 3).unwrap().is_empty());
        assert!(m.delete_document(id2).unwrap());
        assert!(m.list_documents().unwrap().is_empty());
        assert!(m
            .search_chunks_by_embedding(&[1.0, 0.0], 3)
            .unwrap()
            .is_empty());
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
