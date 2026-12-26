//! Réglages que la fenêtre propose, sans avoir à ouvrir embryon.toml. Les commentaires et
//! les autres valeurs du fichier sont gardés ; l'effet vient au prochain démarrage.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::Serialize;

use crate::Config;

/// Forme d'un réglage à l'écran.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "genre", rename_all = "snake_case")]
pub enum Forme {
    /// Oui ou non.
    Oui,
    /// Nombre entier entre deux bornes.
    Entier { min: i64, max: i64 },
    /// Une valeur parmi celles-ci : (valeur, texte affiché).
    Choix {
        choix: &'static [(i64, &'static str)],
    },
}

/// Un réglage et sa valeur en vigueur.
#[derive(Debug, Clone, Serialize)]
pub struct Reglage {
    /// « section.clé » dans embryon.toml.
    pub cle: &'static str,
    pub nom: &'static str,
    pub aide: &'static str,
    pub forme: Forme,
    pub valeur: serde_json::Value,
}

/// Réglages proposés, dans l'ordre d'affichage.
const REGLAGES: &[(&str, &str, &str, Forme)] = &[
    (
        "core.reflexion",
        "Réflexion avant de répondre",
        "Plus elle réfléchit, meilleures sont les réponses difficiles, et plus elles tardent.",
        Forme::Choix {
            choix: &[(0, "jamais"), (1024, "courte"), (2048, "normale"), (6144, "longue")],
        },
    ),
    (
        "core.n_ctx",
        "Longueur de conversation gardée mot pour mot",
        "Au-delà, le début est résumé. « Automatique » prend ce qui tient sur la carte graphique.",
        Forme::Choix {
            choix: &[
                (0, "automatique"),
                (8192, "8 000 tokens"),
                (16384, "16 000 tokens"),
                (32768, "32 000 tokens"),
            ],
        },
    ),
    (
        "evolution.active",
        "Apprendre la nuit",
        "Embryon s'exerce et entraîne ses experts quand tu ne l'utilises pas, fenêtre ouverte.",
        Forme::Oui,
    ),
    (
        "evolution.veille",
        "Se renseigner la nuit",
        "Elle lit sur le web ce qu'elle ne savait pas dans la journée, sans rien envoyer d'autre qu'une recherche.",
        Forme::Oui,
    ),
    (
        "evolution.nuit_debut",
        "Début de la nuit (heure)",
        "",
        Forme::Entier { min: 0, max: 23 },
    ),
    (
        "evolution.nuit_fin",
        "Fin de la nuit (heure)",
        "",
        Forme::Entier { min: 0, max: 23 },
    ),
    (
        "fenetre.verrou_min",
        "Se verrouiller après une absence",
        "Le mot de passe est redemandé. Le travail de la nuit continue.",
        Forme::Choix {
            choix: &[
                (0, "jamais"),
                (5, "5 minutes"),
                (15, "15 minutes"),
                (60, "1 heure"),
            ],
        },
    ),
    (
        "fenetre.rester_active",
        "Rester active quand je ferme la fenêtre",
        "Elle se range près de l'horloge et garde sa place sur la carte graphique. « Quitter » est dans son menu.",
        Forme::Oui,
    ),
    (
        "fenetre.interventions",
        "Pouvoir intervenir avant la fin de mon message",
        "Après quelques phrases, seulement si tu pars sur un malentendu ou si elle a déjà la réponse. Elle se tait si tu continues.",
        Forme::Oui,
    ),
    (
        "avatar.actif",
        "Montrer la lumière sur le bureau à l'ouverture",
        "",
        Forme::Oui,
    ),
    (
        "avatar.regarder_ecran",
        "Voir mon écran en direct",
        "Ton accord, gardé jusqu'à ce que tu le coupes (ici ou d'un clic sur le voyant). Fenêtres privées noircies, images en mémoire vive seulement.",
        Forme::Oui,
    ),
];

/// Fichier où écrire les réglages : celui qui a été lu, sinon un nouveau à côté des données.
pub fn fichier(lu: Option<&Path>, cfg: &Config) -> PathBuf {
    match lu {
        Some(p) => p.to_path_buf(),
        None => cfg.home.join("embryon.toml"),
    }
}

/// Réglages et leur valeur, tels que le fichier les donne maintenant.
pub fn lister(fichier: &Path) -> Result<Vec<Reglage>> {
    let cfg = if fichier.is_file() {
        Config::from_file(fichier)?
    } else {
        Config::default()
    };
    let t = toml::Table::try_from(cfg)?;
    REGLAGES
        .iter()
        .map(|&(cle, nom, aide, forme)| {
            let (section, k) = cle.split_once('.').expect("section.clé");
            let v = t.get(section).and_then(|s| s.get(k));
            let valeur = match v {
                Some(toml::Value::Boolean(b)) => (*b).into(),
                Some(toml::Value::Integer(i)) => (*i).into(),
                _ => bail!("réglage {cle} introuvable"),
            };
            Ok(Reglage {
                cle,
                nom,
                aide,
                forme,
                valeur,
            })
        })
        .collect()
}

/// Change un réglage. Le nouveau fichier n'est gardé que s'il se relit sans erreur.
pub fn changer(fichier: &Path, cle: &str, valeur: &serde_json::Value) -> Result<()> {
    let Some((_, _, _, forme)) = REGLAGES.iter().find(|r| r.0 == cle) else {
        bail!("réglage inconnu : {cle}");
    };
    let v = match (forme, valeur.as_bool(), valeur.as_i64()) {
        (Forme::Oui, Some(b), _) => toml_edit::value(b),
        (Forme::Entier { min, max }, _, Some(i)) if (*min..=*max).contains(&i) => {
            toml_edit::value(i)
        }
        (Forme::Choix { choix }, _, Some(i)) if choix.iter().any(|c| c.0 == i) => {
            toml_edit::value(i)
        }
        _ => bail!("valeur refusée pour {cle} : {valeur}"),
    };
    let texte = match std::fs::read_to_string(fichier) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).with_context(|| format!("lecture de {}", fichier.display())),
    };
    let mut doc: toml_edit::DocumentMut = texte.parse().context("embryon.toml illisible")?;
    let (section, k) = cle.split_once('.').expect("section.clé");
    let table = doc
        .entry(section)
        .or_insert_with(toml_edit::table)
        .as_table_like_mut()
        .with_context(|| format!("[{section}] n'est pas une section"))?;
    // Garder le commentaire placé après l'ancienne valeur.
    let decor = table
        .get(k)
        .and_then(|i| i.as_value())
        .map(|v| v.decor().clone());
    let mut v = v;
    if let (Some(d), Some(n)) = (decor, v.as_value_mut()) {
        *n.decor_mut() = d;
    }
    table.insert(k, v);
    let nouveau = doc.to_string();
    Config::from_toml(&nouveau).context("réglage refusé")?;
    if let Some(d) = fichier.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = fichier.with_extension("toml.nouveau");
    std::fs::write(&tmp, nouveau)?;
    std::fs::rename(&tmp, fichier).with_context(|| format!("écriture de {}", fichier.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn change_sans_perdre_les_commentaires() {
        let d = std::env::temp_dir().join(format!("embryon-reglages-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let f = d.join("embryon.toml");
        // Fichier absent : créé.
        changer(&f, "avatar.actif", &false.into()).unwrap();
        assert!(!Config::from_file(&f).unwrap().avatar.actif);
        std::fs::write(
            &f,
            "# à moi\n[core]\nn_ctx = 0   # automatique\nfile = \"x.gguf\"\n",
        )
        .unwrap();
        changer(&f, "core.n_ctx", &16384.into()).unwrap();
        changer(&f, "evolution.nuit_debut", &23.into()).unwrap();
        let t = std::fs::read_to_string(&f).unwrap();
        assert!(t.contains("# à moi") && t.contains("n_ctx = 16384   # automatique"));
        assert!(t.contains("file = \"x.gguf\""));
        let l = lister(&f).unwrap();
        assert_eq!(l.len(), REGLAGES.len());
        assert_eq!(l[1].valeur, 16384);
        for (cle, v) in [
            ("core.n_ctx", 12.into()),
            ("evolution.nuit_fin", 24.into()),
            ("avatar.actif", 1.into()),
            ("home", "x".into()),
        ] {
            assert!(changer(&f, cle, &v).is_err(), "{cle}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}
