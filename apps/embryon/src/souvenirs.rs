//! Rappel des souvenirs pendant la discussion, et extraction des souvenirs
//! d'une conversation (« relire la journée »).

use std::collections::HashSet;

use anyhow::Result;
use embryon_core::Config;
use embryon_llm::{ChatSession, Embedder, Model, SessionOptions};
use embryon_memory::{ChunkHit, Memory, MemoryItem, MemoryKind};

/// Souvenirs pertinents pour un message : recherche par le sens + par mots-clés.
pub fn recall(
    cfg: &Config,
    memory: &Memory,
    embedder: Option<&mut Embedder<'_>>,
    message: &str,
) -> Result<Vec<MemoryItem>> {
    let k = cfg.memory.recall;
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    if let Some(e) = embedder {
        let v = e.embed(message)?;
        for (m, dist) in memory.search_by_embedding(&v, k)? {
            if dist <= cfg.memory.max_distance && seen.insert(m.id) {
                out.push(m);
            }
        }
    }
    for m in memory.search_text(message, k / 2 + 1)? {
        if out.len() >= k {
            break;
        }
        if seen.insert(m.id) {
            out.push(m);
        }
    }
    Ok(out)
}

/// Message envoyé au modèle : souvenirs utiles + message de l'utilisateur.
#[cfg(test)]
pub fn with_memories(message: &str, memories: &[MemoryItem]) -> String {
    with_context(message, memories, &[])
}

/// Message envoyé au modèle : souvenirs, extraits de documents, puis le message.
pub fn with_context(message: &str, memories: &[MemoryItem], chunks: &[ChunkHit]) -> String {
    if memories.is_empty() && chunks.is_empty() {
        return message.to_owned();
    }
    let mut s = String::new();
    if !memories.is_empty() {
        s.push_str("[Souvenirs qui peuvent être utiles — ne les cite pas s'ils ne servent pas]\n");
        for m in memories {
            s.push_str(&format!("- ({}) {}\n", m.kind.as_str(), m.content));
        }
        s.push('\n');
    }
    if !chunks.is_empty() {
        s.push_str("[Extraits de documents de l'utilisateur — cite le titre si tu t'en sers]\n");
        for c in chunks {
            s.push_str(&format!("« {} » : {}\n", c.title, c.text));
        }
        s.push('\n');
    }
    s.push_str("[Message]\n");
    s.push_str(message);
    s
}

const EXTRACTION_PROMPT: &str = "Tu relis une conversation entre l'utilisateur et toi (Embryon) pour \
décider ce qu'il faut retenir à long terme. Retiens seulement ce qui sera utile plus tard : faits \
durables sur l'utilisateur et sa vie, ses préférences, ses projets, son humeur du moment si elle est \
marquante, et les corrections qu'il t'a faites. Ignore les banalités et ce qui ne concerne que cette \
conversation. Écris chaque souvenir comme une phrase autonome à la 3e personne (« L'utilisateur… »).

Réponds UNIQUEMENT par des lignes JSON, une par souvenir, sans texte autour :
{\"genre\": \"fait|preference|humeur|correction\", \"contenu\": \"…\", \"importance\": 1-5}
Si rien ne mérite d'être retenu, réponds exactement : AUCUN";

/// Extrait et enregistre les souvenirs d'une conversation. Renvoie les souvenirs ajoutés.
pub fn extract(
    model: &Model<'_>,
    memory: &Memory,
    mut embedder: Option<&mut Embedder<'_>>,
    conversation: i64,
) -> Result<Vec<String>> {
    let messages = memory.messages(conversation)?;
    if messages.is_empty() {
        memory.mark_reviewed(conversation)?;
        return Ok(Vec::new());
    }
    let mut transcript = String::new();
    for m in &messages {
        let who = if m.role == "user" {
            "Utilisateur"
        } else {
            "Embryon"
        };
        transcript.push_str(&format!("{who} : {}\n", m.content));
    }
    // Les longues conversations sont coupées au début (on garde la fin, plus récente).
    let max_chars = 24_000;
    if transcript.len() > max_chars {
        let mut cut = transcript.len() - max_chars;
        while !transcript.is_char_boundary(cut) {
            cut += 1;
        }
        transcript = transcript[cut..].to_owned();
    }

    let opts = SessionOptions {
        n_ctx: 12_288,
        ..SessionOptions::default()
    };
    let mut session: ChatSession<'_> = model.chat(&opts, EXTRACTION_PROMPT, 0.0)?;
    let (answer, _) = session.ask(&format!("Conversation :\n\n{transcript}"), 1024, |_| {})?;
    drop(session);

    let mut added = Vec::new();
    for (kind, content, importance) in parse_extraction(&answer) {
        let emb = match embedder.as_deref_mut() {
            Some(e) => Some(e.embed(&content)?),
            None => None,
        };
        // Doublon presque exact déjà en mémoire : on ne le rajoute pas.
        if let Some(v) = &emb {
            if memory
                .search_by_embedding(v, 1)?
                .first()
                .is_some_and(|(_, d)| *d < 0.08)
            {
                continue;
            }
        }
        memory.add_memory(
            kind,
            &content,
            importance,
            Some(conversation),
            emb.as_deref(),
        )?;
        added.push(content);
    }
    memory.mark_reviewed(conversation)?;
    Ok(added)
}

/// Lit les lignes JSON produites par le modèle, en tolérant le bruit autour.
pub fn parse_extraction(answer: &str) -> Vec<(MemoryKind, String, i64)> {
    answer
        .lines()
        .filter_map(|line| {
            let start = line.find('{')?;
            let end = line.rfind('}')?;
            let v: serde_json::Value = serde_json::from_str(line.get(start..=end)?).ok()?;
            let kind = MemoryKind::parse(v.get("genre")?.as_str()?)?;
            let content = v.get("contenu")?.as_str()?.trim().to_owned();
            if content.is_empty() {
                return None;
            }
            let importance = v.get("importance").and_then(|i| i.as_i64()).unwrap_or(3);
            Some((kind, content, importance))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_noisy_json_lines() {
        let out = parse_extraction(
            "```json\n{\"genre\": \"préférence\", \"contenu\": \"L'utilisateur aime le café.\", \"importance\": 4}\n\
             blabla\n{\"genre\":\"fait\",\"contenu\":\"Il a une RX 6900 XT.\"}\n{\"genre\":\"inconnu\",\"contenu\":\"x\"}\n```",
        );
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].0, MemoryKind::Preference);
        assert_eq!(out[0].2, 4);
        assert_eq!(out[1].2, 3);
        assert!(parse_extraction("AUCUN").is_empty());
    }

    #[test]
    fn memories_are_prefixed() {
        let m = MemoryItem {
            id: 1,
            kind: MemoryKind::Fait,
            content: "Il s'appelle Jérémie.".into(),
            importance: 3,
            created_at: String::new(),
        };
        let s = with_memories("Salut", &[m]);
        assert!(s.contains("- (fait) Il s'appelle Jérémie.") && s.ends_with("[Message]\nSalut"));
        assert_eq!(with_memories("Salut", &[]), "Salut");
    }
}
