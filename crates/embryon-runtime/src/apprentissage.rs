//! Installer un langage appris : la recette rédigée par Embryon est contrôlée, montrée
//! à Jérémie, et **rien n'est téléchargé sans son accord**. L'application elle-même ne
//! va jamais sur Internet : c'est `scripts/windows/langage.ps1` (embarqué ici) qui
//! télécharge, vérifie et range les fichiers, comme les autres scripts d'installation.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};
use embryon_core::Config;
use embryon_evolution::langages::{self, Execution, LangageInstalle, Recette, RECETTE, TEMOIN};
use serde_json::json;

use crate::evolution::dossier_langages;

/// Script d'installation (PowerShell, Windows).
pub const SCRIPT: &str = include_str!("../../../scripts/windows/langage.ps1");

/// Texte montré à Jérémie avant toute installation.
pub fn description(r: &Recette) -> String {
    let mut d = format!(
        "Outil : {} (licence {}).\n",
        r.projet.trim(),
        r.licence.trim()
    );
    d.push_str(match &r.execution {
        Execution::Interprete { .. } => {
            "Il s'exécute en WebAssembly dans le bac à sable (ni Internet, ni accès à tes fichiers).\n"
        }
        Execution::Compilateur { .. } => {
            "Attention : c'est un compilateur qui tourne sur ton PC, hors du bac à sable, avec \
             les mêmes droits que toi. Seuls les programmes qu'il produit sont isolés.\n"
        }
    });
    if let Execution::Compilateur { commande, env } = &r.execution {
        d.push_str(&format!("Commande lancée :\n  {}\n", commande.join(" ")));
        for (k, v) in env {
            d.push_str(&format!("  avec {k}={v}\n"));
        }
    }
    d.push_str("Téléchargements :\n");
    for t in &r.installation {
        d.push_str(&format!("- {}\n", t.url));
        match &t.sha256 {
            Some(h) => d.push_str(&format!("  empreinte vérifiée : {h}\n")),
            None => d.push_str("  sans empreinte publiée\n"),
        }
    }
    if !r.exercices.is_empty() {
        d.push_str(&format!(
            "Exercices libres avec tests : MultiPL-E ({}), via huggingface.co.\n",
            r.exercices.join(", ")
        ));
    }
    d.push_str(&format!(
        "Rangé dans bac-a-sable\\langages\\{}. Retirable en supprimant ce dossier.",
        r.id
    ));
    d
}

/// Bilan d'une installation.
#[derive(Debug)]
pub struct Bilan {
    pub recette: Recette,
    pub exercices: usize,
    pub journal: String,
}

/// Installe un langage : contrôle, accord de Jérémie (`accord` reçoit le titre et la
/// description et rend sa réponse), téléchargement par le script, puis les deux essais.
pub fn installer(
    cfg: &Config,
    texte_recette: &str,
    accord: impl FnOnce(&str, &str) -> bool,
) -> Result<Bilan> {
    let recette = Recette::lire(texte_recette)?;
    let dossier = dossier_langages(cfg).join(&recette.id);
    if dossier.join(TEMOIN).is_file() {
        bail!(
            "{} est déjà appris (dossier {})",
            recette.nom,
            dossier.display()
        );
    }
    let titre = format!("Embryon veut apprendre le langage {}", recette.nom);
    if !accord(&titre, &description(&recette)) {
        bail!("Jérémie n'a pas donné son accord : rien n'a été installé");
    }
    std::fs::create_dir_all(&dossier)?;
    std::fs::write(dossier.join(RECETTE), recette.en_toml()?)?;
    let journal = lancer_script(cfg, &recette, &dossier)?;
    let exercices_dir = &cfg.evolution.exercices_dir;
    let exercices: usize = langages::fichiers_exercices(exercices_dir, &recette.id)
        .iter()
        .filter_map(|f| std::fs::read_to_string(f).ok())
        .map(|t| t.lines().filter(|l| !l.trim().is_empty()).count())
        .sum();
    let b = cfg.home.join("bac-a-sable");
    let l = LangageInstalle::charger(&dossier, &b.join("travail"), Some(&b.join("cache")))?;
    l.valider().with_context(|| {
        format!(
            "{} est téléchargé mais ses essais échouent : corrige la recette (exécution, \
             prélude ou programmes d'essai) et redemande",
            recette.nom
        )
    })?;
    Ok(Bilan {
        recette,
        exercices,
        journal,
    })
}

/// Lance `langage.ps1` avec la liste des fichiers (JSON) : téléchargement, empreinte
/// SHA-256, extraction, exercices MultiPL-E.
fn lancer_script(cfg: &Config, r: &Recette, dossier: &Path) -> Result<String> {
    if !cfg!(windows) && std::env::var_os("EMBRYON_POWERSHELL").is_none() {
        bail!("l'installation d'un langage se fait sous Windows (PowerShell)");
    }
    let plan = json!({
        "id": r.id,
        "dossier": dossier,
        "exercices_dir": cfg.evolution.exercices_dir,
        "telechargements": r.installation,
        "exercices": r.exercices,
    });
    let plan_f = dossier.join("installation.json");
    std::fs::write(&plan_f, serde_json::to_string_pretty(&plan)?)?;
    let script = dossier.join("langage.ps1");
    // BOM UTF-8 : Windows PowerShell 5.1 lit sinon le script en ANSI.
    let mut octets = vec![0xEF, 0xBB, 0xBF];
    octets.extend(SCRIPT.trim_start_matches('\u{feff}').as_bytes());
    std::fs::write(&script, octets)?;
    let ps: PathBuf = std::env::var_os("EMBRYON_POWERSHELL")
        .map(PathBuf::from)
        .unwrap_or_else(|| "powershell.exe".into());
    let o = Command::new(ps)
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&script)
        .arg("-Plan")
        .arg(&plan_f)
        // Lancé depuis PowerShell 7, le PSModulePath hérité gêne Windows PowerShell 5.1.
        .env_remove("PSModulePath")
        .output()
        .context("lancement de PowerShell")?;
    let _ = std::fs::remove_file(&script);
    let journal = format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    if !o.status.success() {
        bail!("installation échouée :\n{}", journal.trim());
    }
    Ok(journal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_carte_montre_la_commande_du_compilateur() {
        let r = Recette::lire(&format!(
            r#"
id = "go"
nom = "Go"
extension = "go"
projet = "https://tinygo.org"
licence = "BSD-3-Clause"
essai_reussi = "a"
essai_echec = "b"

[execution]
mode = "compilateur"
commande = ["tinygo/bin/tinygo", "build", "-target=wasip1", "-o", "{{sortie}}", "{{source}}"]
env = {{ GOROOT = "{{dossier}}/go" }}

[[installation]]
url = "https://github.com/tinygo-org/tinygo/releases/download/v0/tinygo.zip"
fichier = "tinygo.zip"
sha256 = "{}"
"#,
            "ab".repeat(32)
        ))
        .unwrap();
        let d = description(&r);
        assert!(d.contains("tinygo/bin/tinygo build -target=wasip1 -o {sortie} {source}"));
        assert!(d.contains("GOROOT={dossier}/go"));
        assert!(d.contains(&"ab".repeat(32)));
        assert!(d.contains("hors du bac à sable"));
    }

    #[test]
    fn script_embarque() {
        assert!(super::SCRIPT.contains("param("));
        assert!(super::SCRIPT.contains("datasets-server.huggingface.co"));
    }
}
