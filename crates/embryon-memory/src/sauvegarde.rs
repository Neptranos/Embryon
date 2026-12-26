//! Sauvegardes du coffre : une copie datée et chiffrée par jour d'utilisation.
//!
//! Chaque sauvegarde est un dossier `AAAA-MM-JJ_HH-MM-SS/` qui contient les deux fichiers
//! du coffre : la base (toujours chiffrée par la même clé) et l'en-tête, qui s'ouvre avec
//! le mot de passe du jour de la copie ou avec le code de secours. Elle n'est gardée
//! qu'après avoir été relue en entier.
//!
//! Une copie rangée sur le même disque protège d'un fichier abîmé, d'une fausse
//! manœuvre ou d'une mise à jour ratée, **pas** d'une panne de ce disque. Pour cela,
//! [`copier`] recopie la dernière sauvegarde dans un dossier choisi (autre disque, dossier
//! synchronisé comme Proton Drive) : seulement les deux fichiers chiffrés.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use rusqlite::backup::Backup;
use rusqlite::Connection;
use sha2::{Digest, Sha256};

use crate::store::{Memory, DB_FILE};
use crate::vault::{Vault, HEADER_FILE};

/// Format du nom d'une sauvegarde.
const NOM: &str = "%Y-%m-%d_%H-%M-%S";
/// Une sauvegarde est due quand la dernière a plus de ce nombre d'heures.
const HEURES: i64 = 20;
/// Sauvegardes récentes toutes gardées ; au-delà, une par mois.
const RECENTES: usize = 7;
const MOIS: usize = 6;

/// Sous-dossier propre à Embryon dans le dossier de copie : rien n'est touché à côté.
const SOUS_DOSSIER: &str = "Embryon";
/// Copies gardées dans ce sous-dossier.
const COPIES: usize = 3;
/// Au-delà de cette taille, une copie par semaine au lieu d'une par jour : la corbeille
/// d'un stockage en ligne compte souvent dans l'espace utilisé.
const GROSSE: u64 = 50 * 1024 * 1024;
const HEURES_GROSSE: i64 = 7 * 24 - 4;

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

/// Vrai si la dernière sauvegarde de `dossier` a moins de `heures` heures.
fn recente(dossier: &Path, heures: i64) -> bool {
    lister(dossier)
        .last()
        .and_then(|p| date(p))
        .is_some_and(|d| {
            let age = chrono::Local::now().naive_local() - d;
            // Une date dans le futur (horloge changée) ne bloque pas les sauvegardes.
            age >= chrono::Duration::zero() && age < chrono::Duration::hours(heures)
        })
}

fn empreinte(f: &Path) -> std::io::Result<[u8; 32]> {
    let mut h = Sha256::new();
    std::io::copy(&mut std::fs::File::open(f)?, &mut h)?;
    Ok(h.finalize().into())
}

/// Dossier où se trouvent les copies, dans le dossier choisi par l'utilisateur.
pub fn dossier_copies(destination: &Path) -> PathBuf {
    destination.join(SOUS_DOSSIER)
}

/// Recopie la dernière sauvegarde du coffre dans `destination/Embryon`, la relit, puis ne
/// garde que les `COPIES` dernières. `None` : déjà à jour. `destination` doit exister :
/// un disque absent est une erreur, jamais un dossier créé au mauvais endroit.
pub fn copier(coffre: &Path, destination: &Path) -> Result<Option<PathBuf>> {
    let Some(source) = lister(&dossier(coffre)).pop() else {
        return Ok(None);
    };
    if !destination.is_dir() {
        bail!("{} est introuvable", destination.display());
    }
    let racine = dossier_copies(destination);
    let fini = racine.join(source.file_name().unwrap_or_default());
    let taille = std::fs::metadata(source.join(DB_FILE))?.len();
    let heures = if taille > GROSSE {
        HEURES_GROSSE
    } else {
        HEURES
    };
    if lister(&racine).contains(&fini) || recente(&racine, heures) {
        return Ok(None);
    }
    let existait = fini.exists();
    let r = (|| {
        std::fs::create_dir_all(&fini)?;
        // Écrits sous un nom en .tmp, que Proton Drive n'envoie pas, puis renommés : une
        // copie incomplète n'est ni envoyée ni proposée à la restauration.
        for f in [DB_FILE, HEADER_FILE] {
            let tmp = fini.join(format!("{f}.tmp"));
            std::fs::copy(source.join(f), &tmp)?;
            std::fs::File::options()
                .write(true)
                .open(&tmp)?
                .sync_all()?;
            if empreinte(&source.join(f))? != empreinte(&tmp)? {
                bail!("{f} relu différent de l'original");
            }
        }
        for f in [DB_FILE, HEADER_FILE] {
            std::fs::rename(fini.join(format!("{f}.tmp")), fini.join(f))?;
        }
        Ok(())
    })();
    if let Err(e) = r {
        if !existait {
            let _ = std::fs::remove_dir_all(&fini);
        }
        return Err(e).with_context(|| format!("copie vers {}", racine.display()));
    }
    let toutes = lister(&racine);
    for p in &toutes[..toutes.len().saturating_sub(COPIES)] {
        if let Err(e) = std::fs::remove_dir_all(p) {
            tracing::warn!("ancienne copie {} gardée : {e}", p.display());
        }
    }
    Ok(Some(fini))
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

/// Le nom de la prochaine sauvegarde : l'heure, à la seconde. Si une autre vient d'être faite
/// dans la même seconde, on attend la suivante au lieu d'échouer.
fn nom_libre(racine: &Path) -> Result<String> {
    for _ in 0..30 {
        let nom = chrono::Local::now().format(NOM).to_string();
        if !racine.join(&nom).exists() {
            return Ok(nom);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    bail!(
        "aucun nom libre pour la sauvegarde dans {}",
        racine.display()
    )
}

impl Memory {
    /// Sauvegarde le coffre si la dernière copie a plus de 20 heures. `None` : rien à
    /// faire. À appeler après le déverrouillage puis de temps en temps ; sans danger
    /// pendant que la mémoire sert.
    pub fn sauvegarder_si_due(&self, coffre: &Path) -> Result<Option<PathBuf>> {
        if recente(&dossier(coffre), HEURES) {
            return Ok(None);
        }
        self.sauvegarder(coffre).map(Some)
    }

    /// [`Self::sauvegarder_si_due`], puis [`copier`] si un dossier de copie est réglé. La
    /// copie est retentée à chaque appel tant qu'elle manque (disque absent ou plein).
    pub fn sauvegarder_et_copier(&self, coffre: &Path, copie: Option<&Path>) -> Result<()> {
        self.sauvegarder_si_due(coffre)?;
        if let Some(d) = copie {
            copier(coffre, d).context("la sauvegarde est faite, mais pas sa deuxième copie")?;
        }
        Ok(())
    }

    /// Sauvegarde le coffre maintenant, vérifie la copie, puis fait le ménage.
    pub fn sauvegarder(&self, coffre: &Path) -> Result<PathBuf> {
        let racine = dossier(coffre);
        let nom = nom_libre(&racine)?;
        let fini = racine.join(&nom);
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

    /// Une sauvegarde automatique peut tomber juste avant une autre, demandée.
    #[test]
    fn deux_sauvegardes_de_suite() {
        let (_d, c, _, m) = coffre();
        let une = m.sauvegarder(&c).unwrap();
        let deux = m.sauvegarder(&c).unwrap();
        assert!(une != deux && une.exists() && deux.exists());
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
    fn copie_ailleurs_puis_restauration_sans_le_disque_d_origine() {
        let (d, c, code, m) = coffre();
        m.add_memory(MemoryKind::Fait, "Le chat s'appelle Pixel", 3, None, None)
            .unwrap();
        let drive = d.path().join("My files");

        // Disque absent : signalé, rien n'est créé, la sauvegarde locale est faite.
        let e = m.sauvegarder_et_copier(&c, Some(&drive)).unwrap_err();
        assert!(format!("{e:#}").contains("introuvable"), "{e:#}");
        assert!(!drive.exists());
        assert_eq!(lister(&dossier(&c)).len(), 1);

        // Disque revenu : la copie manquante est faite, le reste du Drive est intact.
        std::fs::create_dir_all(drive.join("Embryon/2020-01-01_00-00-00")).unwrap();
        std::fs::write(drive.join("photo.jpg"), b"x").unwrap();
        std::fs::write(drive.join("Embryon/note.txt"), b"y").unwrap();
        for j in 1..=4 {
            let v = drive.join(format!("Embryon/2024-01-0{j}_08-00-00"));
            std::fs::create_dir_all(&v).unwrap();
            for f in [DB_FILE, HEADER_FILE] {
                std::fs::write(v.join(f), b"vieux").unwrap();
            }
        }
        m.sauvegarder_et_copier(&c, Some(&drive)).unwrap();
        let copies = lister(&dossier_copies(&drive));
        assert_eq!(copies.len(), COPIES);
        assert!(drive.join("photo.jpg").is_file());
        assert!(drive.join("Embryon/note.txt").is_file());
        assert!(drive.join("Embryon/2020-01-01_00-00-00").is_dir());
        let copie = copies.last().unwrap();
        // Seulement les deux fichiers chiffrés.
        assert_eq!(std::fs::read_dir(copie).unwrap().count(), 2);
        let brut = std::fs::read(copie.join(DB_FILE)).unwrap();
        assert!(!brut.starts_with(b"SQLite format 3"));
        assert_eq!(copier(&c, &drive).unwrap(), None);

        // Disque d'origine perdu : restauration dans un dossier neuf, avec le code.
        drop(m);
        std::fs::remove_dir_all(&c).unwrap();
        std::fs::remove_dir_all(dossier(&c)).unwrap();
        let neuf = d.path().join("neuf").join("coffre");
        let a = restaurer(copie, &neuf, |d| Ok(Vault::open_with_recovery(d, &code)?)).unwrap();
        assert_eq!(a, None);
        let m = Memory::open(&Vault::open(&neuf, MDP).unwrap()).unwrap();
        assert_eq!(m.search_text("chat", 5).unwrap().len(), 1);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn copie_impossible_ne_laisse_rien() {
        let (d, c, _, m) = coffre();
        m.sauvegarder(&c).unwrap();
        // Un fichier à la place du sous-dossier : l'écriture échoue, comme sur un disque plein.
        let drive = d.path().join("drive");
        std::fs::create_dir(&drive).unwrap();
        std::fs::write(drive.join("Embryon"), b"").unwrap();
        assert!(m.sauvegarder_et_copier(&c, Some(&drive)).is_err());
        assert_eq!(std::fs::read_dir(&drive).unwrap().count(), 1);
        assert_eq!(m.count_memories().unwrap(), 0);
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
