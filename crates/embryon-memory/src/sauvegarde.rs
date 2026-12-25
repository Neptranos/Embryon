//! Sauvegardes du coffre : une copie datée et chiffrée par jour d'utilisation.
//!
//! Chaque sauvegarde est un dossier `AAAA-MM-JJ_HH-MM-SS/` qui contient les deux fichiers
//! du coffre : la base (toujours chiffrée par la même clé) et l'en-tête, qui s'ouvre avec
//! le mot de passe du jour de la copie ou avec le code de secours. Elle n'est gardée
//! qu'après avoir été relue en entier.
//!
//! Une copie rangée sur le même disque protège d'un fichier abîmé, d'une fausse
//! manœuvre ou d'une mise à jour ratée, **pas** d'une panne de ce disque.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use rusqlite::backup::Backup;
use rusqlite::Connection;

use crate::store::{Memory, DB_FILE};
use crate::vault::{Vault, HEADER_FILE};

/// Format du nom d'une sauvegarde.
const NOM: &str = "%Y-%m-%d_%H-%M-%S";
/// Une sauvegarde est due quand la dernière a plus de ce nombre d'heures.
const HEURES: i64 = 20;
/// Sauvegardes récentes toutes gardées ; au-delà, une par mois.
const RECENTES: usize = 7;
const MOIS: usize = 6;

/// Dossier des sauvegardes d'un coffre : à côté de lui, pour survivre à son effacement.
pub fn dossier(coffre: &Path) -> PathBuf {
    match coffre.parent() {
        Some(p) => p.join("sauvegardes"),
        None => coffre.join("sauvegardes"),
    }
}

fn date(p: &Path) -> Option<chrono::NaiveDateTime> {
    chrono::NaiveDateTime::parse_from_str(p.file_name()?.to_str()?, NOM).ok()
}

/// Sauvegardes présentes, de la plus ancienne à la plus récente.
pub fn lister(sauvegardes: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(sauvegardes)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| date(p).is_some() && p.join(DB_FILE).is_file() && p.join(HEADER_FILE).is_file())
        .collect();
    v.sort();
    v
}

/// Relit toute une base chiffrée : bonne clé, pages authentiques, structure saine.
fn verifier_base(base: &Path, cle: &str) -> Result<()> {
    let c = Connection::open(base)?;
    c.pragma_update(None, "key", cle)?;
    // Chaque page porte un code d'authentification : une ligne rendue = une page abîmée.
    let abimees = c
        .prepare("PRAGMA cipher_integrity_check")?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()
        .context("base illisible")?;
    if let Some(a) = abimees.first() {
        bail!("base abîmée : {a}");
    }
    let etat: String = c
        .query_row("PRAGMA quick_check", [], |r| r.get(0))
        .context("base illisible")?;
    if etat != "ok" {
        bail!("base abîmée : {etat}");
    }
    c.query_row("SELECT count(*) FROM messages", [], |r| r.get::<_, i64>(0))
        .context("base incomplète")?;
    Ok(())
}

/// Choisit les sauvegardes à effacer : garde les `RECENTES` dernières et la dernière de
/// chacun des `MOIS` mois précédents.
fn superflues(toutes: &[PathBuf]) -> Vec<PathBuf> {
    let n = toutes.len().saturating_sub(RECENTES);
    let (anciennes, _) = toutes.split_at(n);
    let mois = |p: &PathBuf| date(p).map(|d| d.format("%Y-%m").to_string());
    let mut gardes: Vec<Option<String>> = Vec::new();
    let mut trop = Vec::new();
    for p in anciennes.iter().rev() {
        let m = mois(p);
        if gardes.contains(&m) || gardes.len() >= MOIS {
            trop.push(p.clone());
        } else {
            gardes.push(m);
        }
    }
    trop
}

impl Memory {
    /// Sauvegarde le coffre si la dernière copie a plus de 20 heures. `None` : rien à
    /// faire. À appeler après le déverrouillage puis de temps en temps ; sans danger
    /// pendant que la mémoire sert.
    pub fn sauvegarder_si_due(&self, coffre: &Path) -> Result<Option<PathBuf>> {
        let recente = lister(&dossier(coffre))
            .last()
            .and_then(|p| date(p))
            .is_some_and(|d| {
                let age = chrono::Local::now().naive_local() - d;
                // Une date dans le futur (horloge changée) ne bloque pas les sauvegardes.
                age >= chrono::Duration::zero() && age < chrono::Duration::hours(HEURES)
            });
        if recente {
            return Ok(None);
        }
        self.sauvegarder(coffre).map(Some)
    }

    /// Sauvegarde le coffre maintenant, vérifie la copie, puis fait le ménage.
    pub fn sauvegarder(&self, coffre: &Path) -> Result<PathBuf> {
        let racine = dossier(coffre);
        let nom = chrono::Local::now().format(NOM).to_string();
        let fini = racine.join(&nom);
        if fini.exists() {
            bail!("la sauvegarde {nom} existe déjà");
        }
        let partiel = racine.join(format!("{nom}.partiel"));
        std::fs::create_dir_all(&partiel)
            .with_context(|| format!("création de {}", partiel.display()))?;
        let r = (|| {
            let base = partiel.join(DB_FILE);
            {
                let mut copie = Connection::open(&base)?;
                copie.pragma_update(None, "key", self.cle.as_str())?;
                Backup::new(&self.conn, &mut copie)?
                    .run_to_completion(2048, Duration::ZERO, None)
                    .context("copie de la base")?;
                // La copie doit tenir en un seul fichier (sans journal WAL à côté).
                copie.pragma_update(None, "journal_mode", "DELETE")?;
            }
            std::fs::copy(coffre.join(HEADER_FILE), partiel.join(HEADER_FILE))
                .context("copie de l'en-tête du coffre")?;
            verifier_base(&base, &self.cle).context("sauvegarde vérifiée")?;
            std::fs::rename(&partiel, &fini)?;
            Ok(fini.clone())
        })();
        if r.is_err() {
            let _ = std::fs::remove_dir_all(&partiel);
            return r;
        }
        for p in superflues(&lister(&racine)) {
            if let Err(e) = std::fs::remove_dir_all(&p) {
                tracing::warn!("ancienne sauvegarde {} gardée : {e}", p.display());
            }
        }
        r
    }
}

/// Remet une sauvegarde à la place du coffre. Elle est d'abord ouverte avec `ouvrir`
/// (mot de passe ou code de secours) et relue en entier ; le coffre actuel n'est pas
/// effacé mais renommé, et ce nouveau nom est rendu. Embryon doit être fermée.
pub fn restaurer(
    sauvegarde: &Path,
    coffre: &Path,
    ouvrir: impl FnOnce(&Path) -> Result<Vault>,
) -> Result<Option<PathBuf>> {
    if !Vault::exists(sauvegarde) || !sauvegarde.join(DB_FILE).is_file() {
        bail!("{} n'est pas une sauvegarde", sauvegarde.display());
    }
    let v = ouvrir(sauvegarde)?;
    verifier_base(&sauvegarde.join(DB_FILE), &v.sqlcipher_key())?;

    let mut nom = coffre.file_name().unwrap_or_default().to_owned();
    nom.push(".restauration");
    let nouveau = coffre.with_file_name(&nom);
    if nouveau.exists() {
        std::fs::remove_dir_all(&nouveau)?;
    }
    std::fs::create_dir_all(&nouveau)?;
    for f in [HEADER_FILE, DB_FILE] {
        std::fs::copy(sauvegarde.join(f), nouveau.join(f))
            .with_context(|| format!("copie de {f}"))?;
    }
    verifier_base(&nouveau.join(DB_FILE), &v.sqlcipher_key())?;

    let ancien = if coffre.exists() {
        let mut nom = coffre.file_name().unwrap_or_default().to_owned();
        nom.push(format!(
            ".avant-restauration-{}",
            chrono::Local::now().format(NOM)
        ));
        let a = coffre.with_file_name(nom);
        std::fs::rename(coffre, &a)
            .context("le coffre est encore utilisé : ferme Embryon d'abord")?;
        Some(a)
    } else {
        None
    };
    if let Err(e) = std::fs::rename(&nouveau, coffre) {
        // Remettre l'ancien coffre plutôt que de laisser la place vide.
        if let Some(a) = &ancien {
            let _ = std::fs::rename(a, coffre);
        }
        return Err(e).context("mise en place de la sauvegarde");
    }
    Ok(ancien)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::MemoryKind;
    use crate::vault::KdfParams;

    const MDP: &str = "mot de passe test";

    fn coffre() -> (tempfile::TempDir, PathBuf, String, Memory) {
        let d = tempfile::tempdir().unwrap();
        let c = d.path().join("coffre");
        let (v, code) = Vault::create(&c, MDP, KdfParams::insecure_for_tests()).unwrap();
        let mut m = Memory::open(&v).unwrap();
        m.set_embedding_dim(3, "test").unwrap();
        (d, c, code, m)
    }

    #[test]
    fn sauvegarde_puis_restauration() {
        let (_d, c, code, m) = coffre();
        m.add_memory(
            MemoryKind::Fait,
            "Le chat s'appelle Pixel",
            3,
            None,
            Some(&[1.0, 0.0, 0.0]),
        )
        .unwrap();
        let s = m.sauvegarder_si_due(&c).unwrap().expect("première copie");
        assert_eq!(m.sauvegarder_si_due(&c).unwrap(), None);
        // Chiffrée, et d'un seul tenant.
        let brut = std::fs::read(s.join(DB_FILE)).unwrap();
        assert!(!brut.starts_with(b"SQLite format 3"));
        assert!(!brut.windows(5).any(|w| w == b"Pixel"));
        assert_eq!(std::fs::read_dir(&s).unwrap().count(), 2);

        // Après la copie : un souvenir perdu, un autre ajouté.
        m.delete_memory(1).unwrap();
        m.add_memory(MemoryKind::Fait, "Ajout tardif", 3, None, None)
            .unwrap();
        drop(m);

        // Mauvais mot de passe : rien ne bouge.
        assert!(restaurer(&s, &c, |d| Ok(Vault::open(d, "mauvais mot")?)).is_err());
        assert!(c.join(DB_FILE).is_file());

        let ancien = restaurer(&s, &c, |d| Ok(Vault::open_with_recovery(d, &code)?))
            .unwrap()
            .expect("ancien coffre gardé");
        let m = Memory::open(&Vault::open(&c, MDP).unwrap()).unwrap();
        assert_eq!(m.count_memories().unwrap(), 1);
        assert_eq!(m.search_text("chat", 5).unwrap().len(), 1);
        assert_eq!(m.search_by_embedding(&[1.0, 0.0, 0.0], 1).unwrap().len(), 1);
        let a = Memory::open(&Vault::open(&ancien, MDP).unwrap()).unwrap();
        assert_eq!(a.search_text("tardif", 5).unwrap().len(), 1);
    }

    #[test]
    fn copie_abimee_refusee() {
        let (_d, c, _, m) = coffre();
        let s = m.sauvegarder(&c).unwrap();
        drop(m);
        let f = s.join(DB_FILE);
        let mut o = std::fs::read(&f).unwrap();
        let i = o.len() - 2000;
        o[i] ^= 0xFF;
        std::fs::write(&f, o).unwrap();
        let e = restaurer(&s, &c, |d| Ok(Vault::open(d, MDP)?)).unwrap_err();
        assert!(format!("{e:#}").contains("abîmée"), "{e:#}");
        Memory::open(&Vault::open(&c, MDP).unwrap()).unwrap();
    }

    #[test]
    fn menage_garde_les_recentes_et_une_par_mois() {
        let mut v: Vec<PathBuf> = Vec::new();
        for (mois, jours) in [("2026-10", 3), ("2026-11", 4), ("2026-12", 10)] {
            for j in 1..=jours {
                v.push(format!("{mois}-{j:02}_08-00-00").into());
            }
        }
        let trop = superflues(&v);
        let restent: Vec<_> = v.iter().filter(|p| !trop.contains(p)).collect();
        // 7 récentes + la dernière plus ancienne de chaque mois.
        assert_eq!(restent.len(), 10);
        assert!(restent.contains(&&PathBuf::from("2026-10-03_08-00-00")));
        assert!(restent.contains(&&PathBuf::from("2026-11-04_08-00-00")));
        assert!(restent.contains(&&PathBuf::from("2026-12-03_08-00-00")));
    }
}
