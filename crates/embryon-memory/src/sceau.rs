//! Fichiers personnels gardés hors de la base (experts appris de tes conversations) :
//! chiffrés sur le disque par une sous-clé du coffre, en clair seulement le temps
//! qu'un programme les lise.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hkdf::Hkdf;
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::store::Memory;

/// Extension ajoutée à un fichier scellé (`cuisine-v1.gguf.scelle`).
pub const EXTENSION_SCELLEE: &str = "scelle";

/// Début d'un fichier scellé (et numéro de format).
const ENTETE: &[u8; 8] = b"EMBSCEL1";
const NONCE: usize = 24;

/// Clé des fichiers scellés, tirée de la clé maîtresse du coffre.
pub struct Sceau(Zeroizing<[u8; 32]>);

/// Vrai si ce fichier est scellé (d'après son nom).
pub fn est_scelle(chemin: &Path) -> bool {
    chemin.extension().is_some_and(|e| e == EXTENSION_SCELLEE)
}

/// Copie en clair d'un fichier scellé, effacée dès qu'on n'en a plus besoin.
#[derive(Debug)]
pub struct FichierOuvert(PathBuf);

impl FichierOuvert {
    /// Chemin de la copie en clair.
    pub fn chemin(&self) -> &Path {
        &self.0
    }
}

impl Drop for FichierOuvert {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_file(&self.0) {
            tracing::warn!("copie en clair non effacée ({}) : {e}", self.0.display());
        }
    }
}

impl Memory {
    /// Clé des fichiers personnels gardés hors de la base.
    pub fn sceau(&self) -> Result<Sceau> {
        let hexa = self.cle.trim_start_matches("x'").trim_end_matches('\'');
        let maitresse = Zeroizing::new(hex::decode(hexa).context("clé du coffre illisible")?);
        let mut k = Zeroizing::new([0u8; 32]);
        Hkdf::<Sha256>::new(None, &maitresse)
            .expand(b"embryon/fichiers-scelles/v1", k.as_mut())
            .map_err(|e| anyhow::anyhow!("sous-clé du coffre : {e}"))?;
        Ok(Sceau(k))
    }
}

impl Sceau {
    /// Chiffre des octets.
    pub fn chiffrer(&self, clair: &[u8]) -> Result<Vec<u8>> {
        let mut nonce = [0u8; NONCE];
        getrandom::fill(&mut nonce).map_err(|e| anyhow::anyhow!("aléa système : {e}"))?;
        let c = XChaCha20Poly1305::new(self.0.as_ref().into())
            .encrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: clair,
                    aad: ENTETE,
                },
            )
            .map_err(|_| anyhow::anyhow!("chiffrement impossible"))?;
        let mut v = Vec::with_capacity(ENTETE.len() + NONCE + c.len());
        v.extend_from_slice(ENTETE);
        v.extend_from_slice(&nonce);
        v.extend_from_slice(&c);
        Ok(v)
    }

    /// Déchiffre des octets (échoue s'ils ont été modifiés, ou avec un autre coffre).
    pub fn dechiffrer(&self, scelle: &[u8]) -> Result<Vec<u8>> {
        let Some(reste) = scelle.strip_prefix(ENTETE) else {
            bail!("ce n'est pas un fichier scellé par Embryon");
        };
        if reste.len() < NONCE {
            bail!("fichier scellé tronqué");
        }
        let (nonce, c) = reste.split_at(NONCE);
        XChaCha20Poly1305::new(self.0.as_ref().into())
            .decrypt(
                XNonce::from_slice(nonce),
                Payload {
                    msg: c,
                    aad: ENTETE,
                },
            )
            .map_err(|_| anyhow::anyhow!("fichier scellé abîmé, ou scellé par un autre coffre"))
    }

    /// Scelle un fichier : écrit `<nom>.scelle`, le relit, puis efface l'original.
    pub fn sceller_fichier(&self, clair: &Path) -> Result<PathBuf> {
        let octets =
            std::fs::read(clair).with_context(|| format!("lecture de {}", clair.display()))?;
        let mut nom = clair.as_os_str().to_owned();
        nom.push(".");
        nom.push(EXTENSION_SCELLEE);
        let sortie = PathBuf::from(nom);
        let tmp = sortie.with_extension("part");
        std::fs::write(&tmp, self.chiffrer(&octets)?)
            .with_context(|| format!("écriture de {}", tmp.display()))?;
        if self.dechiffrer(&std::fs::read(&tmp)?)? != octets {
            let _ = std::fs::remove_file(&tmp);
            bail!("{} : relecture différente, original gardé", clair.display());
        }
        std::fs::rename(&tmp, &sortie)?;
        std::fs::remove_file(clair)
            .with_context(|| format!("effacement de {}", clair.display()))?;
        Ok(sortie)
    }

    /// Ouvre un fichier scellé : copie en clair à côté, effacée avec la valeur rendue.
    pub fn ouvrir_fichier(&self, scelle: &Path) -> Result<FichierOuvert> {
        let octets = std::fs::read(scelle)
            .with_context(|| format!("lecture de {}", scelle.display()))
            .and_then(|o| self.dechiffrer(&o))
            .with_context(|| format!("ouverture de {}", scelle.display()))?;
        let mut alea = [0u8; 8];
        getrandom::fill(&mut alea).map_err(|e| anyhow::anyhow!("aléa système : {e}"))?;
        let clair = scelle.with_extension(format!("ouvert-{}", hex::encode(alea)));
        // Créé avant l'écriture : effacé même si elle échoue.
        let garde = FichierOuvert(clair);
        std::fs::write(garde.chemin(), octets)
            .with_context(|| format!("écriture de {}", garde.chemin().display()))?;
        Ok(garde)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::{KdfParams, Vault};

    fn memoire() -> (tempfile::TempDir, Memory) {
        let d = tempfile::tempdir().unwrap();
        let (v, _) =
            Vault::create(d.path(), "mot de passe", KdfParams::insecure_for_tests()).unwrap();
        let m = Memory::open(&v).unwrap();
        (d, m)
    }

    #[test]
    fn aller_retour_sans_laisser_de_clair() {
        let (d, m) = memoire();
        let s = m.sceau().unwrap();
        let f = d.path().join("cuisine-v1.gguf");
        std::fs::write(&f, b"poids personnels").unwrap();
        let scelle = s.sceller_fichier(&f).unwrap();
        assert!(est_scelle(&scelle) && !est_scelle(&f) && !f.exists());
        let brut = std::fs::read(&scelle).unwrap();
        assert!(!brut.windows(5).any(|w| w == b"poids"));

        let ouvert = m.sceau().unwrap().ouvrir_fichier(&scelle).unwrap();
        let copie = ouvert.chemin().to_path_buf();
        assert_eq!(std::fs::read(&copie).unwrap(), b"poids personnels");
        drop(ouvert);
        assert!(!copie.exists() && scelle.exists());
    }

    #[test]
    fn autre_coffre_ou_fichier_abime_refuse() {
        let (_d, m) = memoire();
        let (_d2, m2) = memoire();
        let mut c = m.sceau().unwrap().chiffrer(b"abc").unwrap();
        assert!(m2.sceau().unwrap().dechiffrer(&c).is_err());
        *c.last_mut().unwrap() ^= 1;
        assert!(m.sceau().unwrap().dechiffrer(&c).is_err());
        assert!(m.sceau().unwrap().dechiffrer(b"EMBSCEL1abc").is_err());
    }
}
