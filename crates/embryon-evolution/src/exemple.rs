//! Exemples d'entraînement : une conversation courte dont la réponse a été **vérifiée**.
//!
//! Règle d'Embryon : on n'entraîne un expert que sur du vérifié. Chaque exemple garde
//! donc la trace de ce qui l'a vérifié (Jérémie, des tests exécutés, une source fiable).
//! Le format écrit sur le disque pour l'entraînement est celui qu'attend
//! `llama-finetune-lora --assistant-loss-only` : une ligne JSON `{"messages":[…]}`.

use std::collections::HashSet;
use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// Un message d'un exemple.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Message {
    /// `system`, `user` ou `assistant`.
    pub role: String,
    pub content: String,
}

impl Message {
    pub fn system(c: impl Into<String>) -> Self {
        Self {
            role: "system".into(),
            content: c.into(),
        }
    }
    pub fn user(c: impl Into<String>) -> Self {
        Self {
            role: "user".into(),
            content: c.into(),
        }
    }
    pub fn assistant(c: impl Into<String>) -> Self {
        Self {
            role: "assistant".into(),
            content: c.into(),
        }
    }
}

/// Ce qui garantit qu'un exemple est juste.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verification {
    /// Jérémie a approuvé la réponse, ou l'a écrite lui-même (correction).
    Jeremie,
    /// Déduit de la suite de l'échange : Jérémie a confirmé avec ses mots (« merci, ça
    /// marche »), ou sa reprise contenait la bonne réponse.
    Deduite,
    /// Du code exécuté dans le bac à sable a passé tous ses tests.
    Tests,
    /// Tiré d'une source fiable (jeu de données ouvert reconnu, document ajouté par Jérémie).
    SourceFiable,
    /// Réponse du modèle de base lui-même, rejouée pour ne pas oublier ce qu'il sait
    /// (« auto-distillation »). Ne sert qu'à l'anti-oubli, jamais à créer un expert.
    Rappel,
}

impl Verification {
    /// Un exemple de ce genre peut-il servir à apprendre quelque chose de nouveau ?
    pub fn enseigne(self) -> bool {
        !matches!(self, Verification::Rappel)
    }
}

/// Un exemple d'entraînement.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Exemple {
    /// Domaine (« code-python », « cuisine »…), qui désigne l'expert concerné.
    pub domaine: String,
    pub messages: Vec<Message>,
    pub verification: Verification,
    /// Origine lisible (« MBPP 612 », « conversation du 2026-12-16 »…).
    pub origine: String,
    /// Date d'ajout (AAAA-MM-JJ).
    pub date: String,
}

impl Exemple {
    /// Question posée (dernier message de l'utilisateur).
    pub fn question(&self) -> &str {
        self.messages
            .iter()
            .rev()
            .find(|m| m.role == "user")
            .map(|m| m.content.as_str())
            .unwrap_or("")
    }

    /// Un exemple est utilisable s'il se termine par une réponse non vide
    /// précédée d'une question.
    pub fn valide(&self) -> bool {
        matches!(self.messages.last(), Some(m) if m.role == "assistant" && !m.content.trim().is_empty())
            && self.messages.iter().any(|m| m.role == "user")
            && self
                .messages
                .iter()
                .all(|m| matches!(m.role.as_str(), "system" | "user" | "assistant"))
    }

    /// Clé de déduplication : rôles + contenus normalisés.
    pub fn empreinte(&self) -> String {
        self.messages
            .iter()
            .filter(|m| m.role != "system")
            .map(|m| {
                format!(
                    "{}:{}",
                    m.role,
                    m.content.split_whitespace().collect::<Vec<_>>().join(" ")
                )
            })
            .collect::<Vec<_>>()
            .join("\u{1f}")
    }

    /// Ligne JSONL au format de QVAC Fabric.
    pub fn ligne_entrainement(&self) -> String {
        serde_json::json!({ "messages": self.messages }).to_string()
    }
}

/// Retire les doublons (même contenu), en gardant le premier.
pub fn dedupliquer(exemples: Vec<Exemple>) -> Vec<Exemple> {
    let mut vus = HashSet::new();
    exemples
        .into_iter()
        .filter(|e| vus.insert(e.empreinte()))
        .collect()
}

/// Écrit un jeu d'entraînement JSONL. Le fichier est temporaire : les exemples tirés
/// des conversations restent dans le coffre chiffré et ne sont écrits en clair que
/// le temps d'un entraînement (voir [`crate::entrainement`]).
pub fn ecrire_jsonl(chemin: &Path, exemples: &[Exemple]) -> Result<()> {
    let mut f = std::io::BufWriter::new(
        std::fs::File::create(chemin)
            .with_context(|| format!("création de {}", chemin.display()))?,
    );
    for e in exemples.iter().filter(|e| e.valide()) {
        writeln!(f, "{}", e.ligne_entrainement())?;
    }
    f.flush()?;
    Ok(())
}

/// Relit un fichier d'exemples (une ligne JSON [`Exemple`] par ligne).
pub fn lire_exemples(chemin: &Path) -> Result<Vec<Exemple>> {
    if !chemin.is_file() {
        return Ok(Vec::new());
    }
    let texte = std::fs::read_to_string(chemin)
        .with_context(|| format!("lecture de {}", chemin.display()))?;
    texte
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).with_context(|| format!("ligne invalide : {l}")))
        .collect()
}

/// Ajoute des exemples à un fichier (une ligne JSON [`Exemple`] par ligne).
pub fn ajouter_exemples(chemin: &Path, exemples: &[Exemple]) -> Result<()> {
    if let Some(d) = chemin.parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(chemin)
        .with_context(|| format!("ouverture de {}", chemin.display()))?;
    for e in exemples {
        writeln!(f, "{}", serde_json::to_string(e)?)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ex(q: &str, r: &str) -> Exemple {
        Exemple {
            domaine: "test".into(),
            messages: vec![Message::user(q), Message::assistant(r)],
            verification: Verification::Tests,
            origine: "essai".into(),
            date: "2026-12-16".into(),
        }
    }

    #[test]
    fn format_fabric() {
        let l = ex("Bonjour ?", "Salut.").ligne_entrainement();
        assert_eq!(
            l,
            r#"{"messages":[{"content":"Bonjour ?","role":"user"},{"content":"Salut.","role":"assistant"}]}"#
        );
    }

    #[test]
    fn validite_et_doublons() {
        assert!(ex("q", "r").valide());
        assert!(!ex("q", "  ").valide());
        let mut sans_question = ex("q", "r");
        sans_question.messages.remove(0);
        assert!(!sans_question.valide());
        let v = dedupliquer(vec![ex("a  b", "c"), ex("a b", "c"), ex("a b", "d")]);
        assert_eq!(v.len(), 2);
    }

    #[test]
    fn aller_retour_fichier() {
        let d = std::env::temp_dir().join(format!("embryon-ex-{}", std::process::id()));
        let f = d.join("x.jsonl");
        let _ = std::fs::remove_file(&f);
        ajouter_exemples(&f, &[ex("1", "2"), ex("3", "4")]).unwrap();
        ajouter_exemples(&f, &[ex("5", "6")]).unwrap();
        let v = lire_exemples(&f).unwrap();
        assert_eq!(v.len(), 3);
        assert_eq!(v[2].question(), "5");
        let _ = std::fs::remove_dir_all(&d);
    }
}
