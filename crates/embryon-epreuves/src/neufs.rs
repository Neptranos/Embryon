//! Énigmes neuves, fabriquées pour chaque examen par reasoning-gym (Open-Thought,
//! Apache-2.0) : aucun modèle n'a pu les voir pendant son apprentissage. Elles sont
//! fabriquées et notées par le code officiel, exécuté dans le bac à sable.
//!
//! Pour comparer deux versions d'Embryon, il faut le **même** examen : les questions d'une
//! graine sont gardées dans un fichier et relues ensuite.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use embryon_sandbox::{Limites, Python};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::banque::{Correction, Epreuve, Famille};

const PONT: &str = include_str!("reasoning_gym.py");

/// Une énigme fabriquée.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Question {
    id: String,
    question: String,
    niveau: i32,
    jeton: String,
    /// Réponse attendue (pour vérifier le correcteur ; jamais montrée).
    reponse: String,
}

#[derive(Deserialize)]
struct Fabrique {
    questions: Vec<Question>,
}

#[derive(Deserialize)]
struct Notes {
    notes: HashMap<String, f64>,
}

/// Archives Python (`reasoning_gym`, `sympy`, `mpmath`) du dossier d'examen.
fn roues(dossier: &Path) -> Result<Vec<(String, Vec<u8>)>> {
    let mut v = Vec::new();
    let Ok(lecture) = std::fs::read_dir(dossier.join("roues")) else {
        return Ok(v);
    };
    for f in lecture {
        let f = f?.path();
        if f.extension().is_some_and(|e| e == "whl") {
            let nom = f
                .file_name()
                .and_then(|n| n.to_str())
                .context("nom d'archive illisible")?;
            v.push((nom.to_owned(), sans_compression(&f)?));
        }
    }
    v.sort();
    Ok(v)
}

/// Réécrit une archive sans compression : le Python du bac à sable n'a pas zlib.
fn sans_compression(f: &Path) -> Result<Vec<u8>> {
    let mut lue = zip::ZipArchive::new(std::fs::File::open(f)?)
        .with_context(|| format!("archive illisible : {}", f.display()))?;
    let mut ecrite = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for i in 0..lue.len() {
        let mut e = lue.by_index(i)?;
        if e.is_file() {
            let nom = e.name()?.into_owned();
            ecrite.start_file(nom, options)?;
            std::io::copy(&mut e, &mut ecrite)?;
        }
    }
    Ok(ecrite.finish()?.into_inner())
}

/// reasoning-gym est-il installé ?
pub fn disponible(dossier: &Path) -> bool {
    std::fs::read_dir(dossier.join("roues")).is_ok_and(|d| {
        d.flatten()
            .any(|f| f.file_name().to_string_lossy().starts_with("reasoning_gym"))
    })
}

fn executer(python: &Python, dossier: &Path, demande: &serde_json::Value) -> Result<String> {
    let roues = roues(dossier)?;
    let demande = serde_json::to_vec(demande)?;
    let mut fichiers: Vec<(&str, &[u8])> =
        vec![("pont.py", PONT.as_bytes()), ("demande.json", &demande)];
    fichiers.extend(roues.iter().map(|(n, o)| (n.as_str(), o.as_slice())));
    let r = python.executer_projet(
        &fichiers,
        "pont.py",
        &Limites {
            temps: Duration::from_secs(15 * 60),
            memoire: 2 << 30,
            sortie: 64 << 20,
        },
    )?;
    if r.code != Some(0) {
        bail!(
            "reasoning-gym a échoué{} : {}",
            if r.temps_depasse { " (trop lent)" } else { "" },
            r.erreurs
        );
    }
    Ok(r.sortie)
}

/// Fichier des énigmes d'une graine.
fn fichier(dossier: &Path, graine: u64, par_genre: usize) -> PathBuf {
    dossier.join(format!("neufs-{graine}-{par_genre}.json"))
}

/// Énigmes de cette graine : relues si elles existent déjà, sinon fabriquées.
pub fn fabriquer(
    python: &Python,
    dossier: &Path,
    graine: u64,
    par_genre: usize,
) -> Result<Vec<Epreuve>> {
    let f = fichier(dossier, graine, par_genre);
    let texte = if f.is_file() {
        std::fs::read_to_string(&f)?
    } else {
        let s = executer(
            python,
            dossier,
            &json!({"action": "fabriquer", "graine": graine, "par_genre": par_genre, "niveau": 2}),
        )?;
        let tmp = f.with_extension("part");
        std::fs::write(&tmp, &s)?;
        std::fs::rename(&tmp, &f)?;
        s
    };
    let lot: Fabrique =
        serde_json::from_str(&texte).with_context(|| format!("lecture de {}", f.display()))?;
    let mut v: Vec<Epreuve> = lot
        .questions
        .into_iter()
        .map(|q| Epreuve {
            id: format!("neuf-{}", q.id),
            famille: Famille::Neufs,
            niveau: q.niveau,
            consigne: q.question,
            correction: Correction::Neuf { jeton: q.jeton },
            solution: q.reponse,
            fausses: Vec::new(),
        })
        .collect();
    // Un genre après l'autre dans chaque tour : un échantillon garde tous les genres.
    v.sort_by_key(|e| {
        let (genre, n) = e.id.rsplit_once('/').unwrap_or((&e.id, "0"));
        (n.parse::<u32>().unwrap_or(0), genre.to_owned())
    });
    Ok(v)
}

/// Note des réponses avec le correcteur officiel. Une réponse n'est juste que si elle
/// obtient la note entière (les notes partielles récompensent la forme).
pub fn noter(
    python: &Python,
    dossier: &Path,
    reponses: &[(&Epreuve, String)],
) -> Result<HashMap<String, bool>> {
    if reponses.is_empty() {
        return Ok(HashMap::new());
    }
    let lot: Vec<_> = reponses
        .iter()
        .filter_map(|(e, r)| match &e.correction {
            Correction::Neuf { jeton } => Some(json!({
                "id": e.id.strip_prefix("neuf-").unwrap_or(&e.id),
                "jeton": jeton,
                "reponse": r,
            })),
            _ => None,
        })
        .collect();
    let s = executer(
        python,
        dossier,
        &json!({"action": "noter", "reponses": lot}),
    )?;
    let n: Notes = serde_json::from_str(&s).context("notes de reasoning-gym illisibles")?;
    Ok(n.notes
        .into_iter()
        .map(|(id, x)| (format!("neuf-{id}"), x >= 0.99))
        .collect())
}
