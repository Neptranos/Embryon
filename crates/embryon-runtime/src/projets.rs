//! Générer une application complète : Embryon écrit un projet de plusieurs fichiers
//! dans son dossier `projets/<nom>` (jamais ailleurs), puis le vérifie en l'exécutant
//! dans le bac à sable (Python, Rust, ou un langage qu'elle a appris), et corrige
//! jusqu'à ce que ses tests passent. Jérémie récupère le dossier.

use std::path::{Path, PathBuf};

use anyhow::{bail, Result};

/// Taille maximale d'un projet (tous fichiers).
const TAILLE_MAX: usize = 2 << 20;
/// Nombre maximal de fichiers.
const FICHIERS_MAX: usize = 200;

/// Nom de projet sûr (lettres, chiffres, `-`, `_`).
pub fn nom_sur(nom: &str) -> Result<String> {
    let n: String = nom
        .trim()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let n = n.trim_matches('-').to_owned();
    if n.is_empty() || n.len() > 60 {
        bail!("nom de projet refusé : {nom}");
    }
    Ok(n)
}

/// Chemin relatif sûr dans le projet (pas de `..`, pas de chemin absolu).
pub fn chemin_sur(c: &str) -> Result<PathBuf> {
    let c = c.trim().replace('\\', "/");
    if c.is_empty()
        || c.starts_with('/')
        || c.contains(':')
        || c.split('/').any(|p| p.is_empty() || p == ".." || p == ".")
    {
        bail!("chemin refusé : {c}");
    }
    Ok(c.split('/').collect())
}

/// Écrit (ou met à jour) les fichiers d'un projet. Rend son dossier.
pub fn ecrire(racine: &Path, nom: &str, fichiers: &[(String, String)]) -> Result<PathBuf> {
    let nom = nom_sur(nom)?;
    if fichiers.is_empty() || fichiers.len() > FICHIERS_MAX {
        bail!("un projet compte de 1 à {FICHIERS_MAX} fichiers");
    }
    let total: usize = fichiers.iter().map(|(_, c)| c.len()).sum();
    if total > TAILLE_MAX {
        bail!("projet trop gros ({total} octets)");
    }
    let dossier = racine.join(&nom);
    let mut chemins = Vec::new();
    for (c, _) in fichiers {
        chemins.push(chemin_sur(c)?);
    }
    for (p, (_, contenu)) in chemins.iter().zip(fichiers) {
        let f = dossier.join(p);
        if let Some(d) = f.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(&f, contenu)?;
    }
    Ok(dossier)
}

/// Tous les fichiers d'un projet (chemins relatifs avec `/`), pour le vérifier.
pub fn lire(dossier: &Path) -> Result<Vec<(String, String)>> {
    fn parcourir(base: &Path, d: &Path, v: &mut Vec<(String, String)>) -> Result<()> {
        for e in std::fs::read_dir(d)? {
            let p = e?.path();
            if p.is_dir() {
                parcourir(base, &p, v)?;
            } else if let Ok(t) = std::fs::read_to_string(&p) {
                let r = p
                    .strip_prefix(base)?
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                v.push((r, t));
            }
        }
        Ok(())
    }
    let mut v = Vec::new();
    parcourir(dossier, dossier, &mut v)?;
    v.sort();
    Ok(v)
}

/// Fichiers à plat (le bac à sable n'accepte pas de sous-dossiers pour l'instant).
pub fn a_plat(fichiers: &[(String, String)]) -> Result<Vec<(&str, &str)>> {
    fichiers
        .iter()
        .map(|(n, c)| {
            if n.contains('/') {
                bail!(
                    "{n} : pour être vérifié dans le bac à sable, le projet doit avoir ses \
                     fichiers de code à plat (sans sous-dossier)"
                );
            }
            Ok((n.as_str(), c.as_str()))
        })
        .collect()
}

/// Lit les fichiers donnés par le modèle : chaque fichier commence par une ligne
/// `=== chemin/du/fichier ===`, suivie de son contenu.
pub fn lire_fichiers(texte: &str) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = Vec::new();
    for l in texte.lines() {
        let t = l.trim();
        if t.len() > 8 && t.starts_with("=== ") && t.ends_with(" ===") {
            v.push((t[4..t.len() - 4].trim().to_owned(), String::new()));
        } else if let Some((_, c)) = v.last_mut() {
            c.push_str(l);
            c.push('\n');
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fichiers_lus() {
        let v = lire_fichiers("=== main.py ===\nimport a\n\n=== a.py ===\nx = 1\n");
        assert_eq!(v.len(), 2);
        assert_eq!(v[0], ("main.py".into(), "import a\n\n".into()));
        assert_eq!(v[1].1, "x = 1\n");
    }

    #[test]
    fn ecriture_sure() {
        let r = std::env::temp_dir().join(format!("embryon-projets-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&r);
        let d = ecrire(
            &r,
            "Mon appli !",
            &[
                (
                    "main.py".into(),
                    "import outils\nprint(outils.f())\n".into(),
                ),
                ("doc/LISEZMOI.md".into(), "# Appli\n".into()),
            ],
        )
        .unwrap();
        assert!(d.ends_with("Mon-appli"));
        let v = lire(&d).unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].0, "doc/LISEZMOI.md");
        assert!(a_plat(&v).is_err());
        assert!(a_plat(&v[1..]).is_ok());
        for mauvais in ["../x", "/etc/x", "C:/x", "a//b", "./x", ""] {
            assert!(
                ecrire(&r, "p", &[(mauvais.into(), "x".into())]).is_err(),
                "{mauvais}"
            );
        }
        assert!(nom_sur("..").is_err());
        let _ = std::fs::remove_dir_all(&r);
    }
}
