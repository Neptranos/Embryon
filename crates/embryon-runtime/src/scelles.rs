//! Experts appris de conversations : leurs adaptateurs sont scellés sur le disque
//! (chiffrés par le coffre, voir [`embryon_memory::Sceau`]). Les experts tirés
//! seulement d'exercices publics restent en clair : ils ne disent rien de Jérémie.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use embryon_evolution::exemple::{Exemple, Verification};
use embryon_llm::{LlamaLoraAdapter, Model};
use embryon_memory::{est_scelle, FichierOuvert, Memory};

/// Un adaptateur lisible par llama.cpp ou l'outil d'entraînement, tant que la valeur vit.
pub enum Lisible {
    /// Déjà en clair.
    Clair(PathBuf),
    /// Copie en clair d'un fichier scellé, effacée ensuite.
    Ouvert(FichierOuvert),
}

impl Lisible {
    /// Où le lire.
    pub fn chemin(&self) -> &Path {
        match self {
            Self::Clair(p) => p,
            Self::Ouvert(f) => f.chemin(),
        }
    }
}

/// Rend un adaptateur lisible, scellé ou non.
pub fn ouvrir(memoire: Option<&Memory>, chemin: &Path) -> Result<Lisible> {
    if !est_scelle(chemin) {
        return Ok(Lisible::Clair(chemin.to_path_buf()));
    }
    let m = memoire.with_context(|| {
        format!(
            "{} est un expert personnel : il faut ouvrir le coffre (embryon evoluer --coffre)",
            chemin.display()
        )
    })?;
    Ok(Lisible::Ouvert(m.sceau()?.ouvrir_fichier(chemin)?))
}

/// Charge un expert, scellé ou non. La copie en clair ne dure que le chargement.
pub fn charger_lora(
    model: &mut Model<'_>,
    memoire: Option<&Memory>,
    chemin: &Path,
) -> Result<LlamaLoraAdapter> {
    let f = ouvrir(memoire, chemin)?;
    model.load_lora(f.chemin())
}

/// Ce jeu d'entraînement contient-il autre chose que des exercices publics et des
/// réponses générales du modèle ?
pub fn personnel(jeu: &[Exemple]) -> bool {
    jeu.iter()
        .any(|e| !matches!(e.verification, Verification::Tests | Verification::Rappel))
}

/// Restes en clair d'une séance interrompue (coupure de courant, plantage).
fn est_un_reste(nom: &str) -> bool {
    nom.ends_with(".jsonl.tmp") || nom.ends_with(".checkpoints") || nom.contains(".gguf.ouvert-")
}

/// Efface les restes en clair de plus de `age` dans un dossier d'experts.
pub fn effacer_restes(dossier: &Path, age: Duration) -> usize {
    let mut n = 0;
    for e in std::fs::read_dir(dossier).into_iter().flatten().flatten() {
        if !est_un_reste(&e.file_name().to_string_lossy()) {
            continue;
        }
        let vieux = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|a| a >= age);
        if !vieux {
            continue;
        }
        let p = e.path();
        let r = if p.is_dir() {
            std::fs::remove_dir_all(&p)
        } else {
            std::fs::remove_file(&p)
        };
        match r {
            Ok(()) => n += 1,
            Err(e) => tracing::warn!("reste non effacé ({}) : {e}", p.display()),
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use embryon_evolution::exemple::Message;

    fn ex(v: Verification) -> Exemple {
        Exemple {
            domaine: "d".into(),
            messages: vec![Message::user("q"), Message::assistant("r")],
            verification: v,
            origine: String::new(),
            date: String::new(),
        }
    }

    #[test]
    fn seuls_les_exercices_publics_restent_en_clair() {
        assert!(!personnel(&[
            ex(Verification::Tests),
            ex(Verification::Rappel)
        ]));
        for v in [
            Verification::Jeremie,
            Verification::Deduite,
            Verification::SourceFiable,
        ] {
            assert!(personnel(&[ex(Verification::Tests), ex(v)]));
        }
    }

    #[test]
    fn restes_effaces_sans_toucher_aux_experts() {
        let d = std::env::temp_dir().join(format!("embryon-restes-{}", std::process::id()));
        std::fs::create_dir_all(d.join("a-v2.checkpoints")).unwrap();
        for f in [
            "a-v1.gguf",
            "a-v1.gguf.scelle",
            "registre.json",
            "a-v2.jsonl.tmp",
            "a-v1.gguf.ouvert-00ff",
        ] {
            std::fs::write(d.join(f), "x").unwrap();
        }
        assert_eq!(effacer_restes(&d, Duration::from_secs(3600)), 0);
        assert_eq!(effacer_restes(&d, Duration::ZERO), 3);
        let mut reste: Vec<String> = std::fs::read_dir(&d)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        reste.sort();
        assert_eq!(reste, ["a-v1.gguf", "a-v1.gguf.scelle", "registre.json"]);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
