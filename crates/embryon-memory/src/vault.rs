//! Coffre chiffré d'Embryon.
//!
//! Hiérarchie de clés :
//!
//! ```text
//! clé maîtresse (32 octets aléatoires)  ── chiffre la base SQLCipher et, plus tard, les experts
//!   ├─ enveloppée par le mot de passe       (Argon2id → XChaCha20-Poly1305)
//!   ├─ enveloppée par le code de secours    (idem, donné une seule fois à la création)
//!   └─ (phase 4) enveloppée par Windows Hello / TPM, puis par le Keystore Android
//! ```
//!
//! Changer de mot de passe ne ré-chiffre rien : seule l'enveloppe change.
//! L'en-tête `coffre.json` ne contient aucun secret en clair.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use argon2::{Algorithm, Argon2, Params, Version};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

/// Nom du fichier d'en-tête du coffre.
pub const HEADER_FILE: &str = "coffre.json";

const METHOD_PASSWORD: &str = "mot-de-passe";
const METHOD_RECOVERY: &str = "code-de-secours";
/// Alphabet du code de secours (Crockford base32 : sans I, L, O, U pour éviter les confusions).
const RECOVERY_ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Réglages Argon2id.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct KdfParams {
    /// Mémoire en Kio.
    pub m_kib: u32,
    /// Nombre de passes.
    pub t: u32,
    /// Parallélisme.
    pub p: u32,
}

impl Default for KdfParams {
    /// 64 Mio, 3 passes : environ une demi-seconde sur un Ryzen 5 5600X.
    fn default() -> Self {
        Self {
            m_kib: 64 * 1024,
            t: 3,
            p: 1,
        }
    }
}

impl KdfParams {
    /// Réglages minimes, réservés aux tests.
    pub fn insecure_for_tests() -> Self {
        Self {
            m_kib: 8,
            t: 1,
            p: 1,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct WrappedKey {
    method: String,
    kdf: KdfParams,
    salt: String,
    nonce: String,
    ciphertext: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Header {
    version: u32,
    created_at: String,
    keys: Vec<WrappedKey>,
}

/// Erreurs de déverrouillage.
#[derive(Debug, thiserror::Error)]
pub enum UnlockError {
    /// Mot de passe ou code de secours incorrect.
    #[error("mot de passe ou code de secours incorrect")]
    WrongSecret,
    /// Aucun coffre à cet endroit.
    #[error("aucun coffre dans {0}")]
    NotFound(PathBuf),
    /// Autre problème (fichier illisible…).
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

/// Un coffre déverrouillé : détient la clé maîtresse en mémoire (effacée à la fermeture).
pub struct Vault {
    dir: PathBuf,
    master: Zeroizing<[u8; 32]>,
    header: Header,
}

impl std::fmt::Debug for Vault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Vault")
            .field("dir", &self.dir)
            .finish_non_exhaustive()
    }
}

impl Vault {
    /// Vrai si un coffre existe dans ce dossier.
    pub fn exists(dir: &Path) -> bool {
        dir.join(HEADER_FILE).is_file()
    }

    /// Crée un coffre. Renvoie le coffre ouvert et le **code de secours**, à
    /// montrer une seule fois à l'utilisateur.
    pub fn create(dir: &Path, password: &str, kdf: KdfParams) -> Result<(Self, String)> {
        if Self::exists(dir) {
            bail!("un coffre existe déjà dans {}", dir.display());
        }
        check_password(password)?;
        std::fs::create_dir_all(dir).with_context(|| format!("création de {}", dir.display()))?;

        let mut master = Zeroizing::new([0u8; 32]);
        getrandom::fill(master.as_mut()).map_err(|e| anyhow::anyhow!("aléa système : {e}"))?;
        let recovery = new_recovery_code()?;

        let header = Header {
            version: 1,
            created_at: chrono::Local::now().to_rfc3339(),
            keys: vec![
                wrap(METHOD_PASSWORD, password.as_bytes(), &master, kdf)?,
                wrap(
                    METHOD_RECOVERY,
                    normalize_recovery(&recovery).as_bytes(),
                    &master,
                    kdf,
                )?,
            ],
        };
        let vault = Self {
            dir: dir.to_path_buf(),
            master,
            header,
        };
        vault.save_header()?;
        Ok((vault, recovery))
    }

    /// Ouvre le coffre avec le mot de passe.
    pub fn open(dir: &Path, password: &str) -> Result<Self, UnlockError> {
        Self::open_with(dir, METHOD_PASSWORD, password.as_bytes())
    }

    /// Ouvre le coffre avec le code de secours (mot de passe oublié).
    pub fn open_with_recovery(dir: &Path, code: &str) -> Result<Self, UnlockError> {
        Self::open_with(dir, METHOD_RECOVERY, normalize_recovery(code).as_bytes())
    }

    fn open_with(dir: &Path, method: &str, secret: &[u8]) -> Result<Self, UnlockError> {
        let path = dir.join(HEADER_FILE);
        if !path.is_file() {
            return Err(UnlockError::NotFound(dir.to_path_buf()));
        }
        let text = std::fs::read_to_string(&path).context("lecture de l'en-tête du coffre")?;
        let header: Header = serde_json::from_str(&text).context("en-tête du coffre illisible")?;
        let entry = header
            .keys
            .iter()
            .find(|k| k.method == method)
            .ok_or_else(|| anyhow::anyhow!("le coffre n'a pas de clé « {method} »"))?;
        let master = unwrap(entry, secret)?;
        Ok(Self {
            dir: dir.to_path_buf(),
            master,
            header,
        })
    }

    /// Change le mot de passe (la clé maîtresse et les données ne changent pas).
    pub fn change_password(&mut self, new_password: &str, kdf: KdfParams) -> Result<()> {
        check_password(new_password)?;
        let wrapped = wrap(METHOD_PASSWORD, new_password.as_bytes(), &self.master, kdf)?;
        self.header.keys.retain(|k| k.method != METHOD_PASSWORD);
        self.header.keys.push(wrapped);
        self.save_header()
    }

    /// Clé SQLCipher au format `x'…'` (clé brute, sans dérivation supplémentaire).
    pub(crate) fn sqlcipher_key(&self) -> Zeroizing<String> {
        Zeroizing::new(format!("x'{}'", hex::encode(self.master.as_ref())))
    }

    /// Dossier du coffre.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn save_header(&self) -> Result<()> {
        let path = self.dir.join(HEADER_FILE);
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(&self.header)?)?;
        std::fs::rename(&tmp, &path)?;
        Ok(())
    }
}

fn check_password(password: &str) -> Result<()> {
    if password.chars().count() < 8 {
        bail!("le mot de passe doit faire au moins 8 caractères");
    }
    Ok(())
}

fn kek(secret: &[u8], salt: &[u8], kdf: KdfParams) -> Result<Zeroizing<[u8; 32]>> {
    let params = Params::new(kdf.m_kib, kdf.t, kdf.p, Some(32))
        .map_err(|e| anyhow::anyhow!("réglages Argon2 invalides : {e}"))?;
    let mut out = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(secret, salt, out.as_mut())
        .map_err(|e| anyhow::anyhow!("Argon2 : {e}"))?;
    Ok(out)
}

fn wrap(method: &str, secret: &[u8], master: &[u8; 32], kdf: KdfParams) -> Result<WrappedKey> {
    let mut salt = [0u8; 16];
    let mut nonce = [0u8; 24];
    getrandom::fill(&mut salt).map_err(|e| anyhow::anyhow!("aléa système : {e}"))?;
    getrandom::fill(&mut nonce).map_err(|e| anyhow::anyhow!("aléa système : {e}"))?;
    let key = kek(secret, &salt, kdf)?;
    let cipher = XChaCha20Poly1305::new(key.as_ref().into());
    let ciphertext = cipher
        .encrypt(
            XNonce::from_slice(&nonce),
            Payload {
                msg: master,
                aad: method.as_bytes(),
            },
        )
        .map_err(|_| anyhow::anyhow!("chiffrement de la clé impossible"))?;
    Ok(WrappedKey {
        method: method.to_owned(),
        kdf,
        salt: B64.encode(salt),
        nonce: B64.encode(nonce),
        ciphertext: B64.encode(ciphertext),
    })
}

fn unwrap(w: &WrappedKey, secret: &[u8]) -> Result<Zeroizing<[u8; 32]>, UnlockError> {
    let salt = B64.decode(&w.salt).context("sel invalide")?;
    let nonce = B64.decode(&w.nonce).context("nonce invalide")?;
    let ct = B64.decode(&w.ciphertext).context("clé chiffrée invalide")?;
    if nonce.len() != 24 {
        return Err(anyhow::anyhow!("nonce de taille invalide").into());
    }
    let key = kek(secret, &salt, w.kdf)?;
    let cipher = XChaCha20Poly1305::new(key.as_ref().into());
    let mut plain = cipher
        .decrypt(
            XNonce::from_slice(&nonce),
            Payload {
                msg: &ct,
                aad: w.method.as_bytes(),
            },
        )
        .map_err(|_| UnlockError::WrongSecret)?;
    if plain.len() != 32 {
        plain.zeroize();
        return Err(anyhow::anyhow!("clé maîtresse de taille invalide").into());
    }
    let mut master = Zeroizing::new([0u8; 32]);
    master.copy_from_slice(&plain);
    plain.zeroize();
    Ok(master)
}

/// Code de secours : 25 caractères (125 bits), en 5 groupes : `K7Q2M-…`.
fn new_recovery_code() -> Result<String> {
    let mut bytes = [0u8; 25];
    getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("aléa système : {e}"))?;
    let chars: Vec<char> = bytes
        .iter()
        .map(|b| RECOVERY_ALPHABET[(*b & 31) as usize] as char)
        .collect();
    Ok(chars
        .chunks(5)
        .map(|c| c.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join("-"))
}

/// Ignore tirets, espaces et casse ; corrige O→0 et I/L→1 (Crockford).
fn normalize_recovery(code: &str) -> String {
    code.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            other => other,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kdf() -> KdfParams {
        KdfParams::insecure_for_tests()
    }

    #[test]
    fn create_open_wrong_password_and_recovery() {
        let dir = tempfile::tempdir().unwrap();
        let (v, code) = Vault::create(dir.path(), "correct horse", kdf()).unwrap();
        let key = v.sqlcipher_key();
        assert_eq!(code.len(), 29);

        let v2 = Vault::open(dir.path(), "correct horse").unwrap();
        assert_eq!(*v2.sqlcipher_key(), *key);

        assert!(matches!(
            Vault::open(dir.path(), "mauvais mdp"),
            Err(UnlockError::WrongSecret)
        ));

        let v3 =
            Vault::open_with_recovery(dir.path(), &code.to_lowercase().replace('-', " ")).unwrap();
        assert_eq!(*v3.sqlcipher_key(), *key);
    }

    #[test]
    fn change_password_keeps_master_key() {
        let dir = tempfile::tempdir().unwrap();
        let (mut v, _) = Vault::create(dir.path(), "premier-mdp", kdf()).unwrap();
        let key = v.sqlcipher_key();
        v.change_password("second-mdp", kdf()).unwrap();
        assert!(Vault::open(dir.path(), "premier-mdp").is_err());
        assert_eq!(
            *Vault::open(dir.path(), "second-mdp")
                .unwrap()
                .sqlcipher_key(),
            *key
        );
    }

    #[test]
    fn short_password_refused_and_no_double_create() {
        let dir = tempfile::tempdir().unwrap();
        assert!(Vault::create(dir.path(), "court", kdf()).is_err());
        Vault::create(dir.path(), "assez long", kdf()).unwrap();
        assert!(Vault::create(dir.path(), "assez long", kdf()).is_err());
    }

    #[test]
    fn header_has_no_plaintext_key() {
        let dir = tempfile::tempdir().unwrap();
        let (v, _) = Vault::create(dir.path(), "correct horse", kdf()).unwrap();
        let header = std::fs::read_to_string(dir.path().join(HEADER_FILE)).unwrap();
        let hex_key = v.sqlcipher_key();
        assert!(!header.contains(&hex_key[2..66]));
    }
}
