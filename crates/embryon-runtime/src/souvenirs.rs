//! Rappel des souvenirs pendant la discussion, et extraction des souvenirs
//! d'une conversation (« relire la journée »).

use std::collections::HashSet;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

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
{\"genre\": \"fait|preference|humeur|correction\", \"contenu\": \"…\", \"importance\": 1-5, \"prives\": [\"…\"]}
« prives » (facultatif) : les noms propres personnels que contient ce souvenir et qui ne doivent \
jamais partir dans une recherche web : son nom, ceux de ses proches, sa ville ou sa rue, son \
employeur. Jamais un nom de produit, de langage, de lieu célèbre ou de domaine.
Si rien ne mérite d'être retenu, réponds exactement : AUCUN";

const RAPPEL_FORMAT: &str =
    "Écris maintenant seulement les lignes JSON demandées, une par souvenir : \
{\"genre\": \"fait\", \"contenu\": \"L'utilisateur…\", \"importance\": 3}. Sinon, réponds : AUCUN";

/// Ni souvenir lisible, ni « AUCUN » : le modèle n'a pas suivi la consigne.
fn extraction_ratee(answer: &str) -> bool {
    parse_extraction(answer).is_empty() && !answer.to_uppercase().contains("AUCUN")
}

/// Comme [`extract`], en ouvrant une session pour l'occasion.
pub fn extract_avec_modele(
    model: &Model<'_>,
    memory: &Memory,
    embedder: Option<&mut Embedder<'_>>,
    conversation: i64,
) -> Result<Vec<String>> {
    let opts = SessionOptions {
        n_ctx: 12_288,
        ..SessionOptions::default()
    };
    let mut session = model.chat(&opts, EXTRACTION_PROMPT, 0.0)?;
    extract(&mut session, memory, embedder, conversation, None)
}

/// Extrait et enregistre les souvenirs d'une conversation : seulement ce qui n'a pas
/// encore été relu, morceau par morceau. Renvoie les souvenirs ajoutés. `stop` arrête la
/// relecture au plus tôt : le morceau en cours sera repris une autre fois.
///
/// Se fait à part dans le contexte de la session, qui retrouve ensuite sa conversation.
pub fn extract(
    session: &mut ChatSession<'_>,
    memory: &Memory,
    mut embedder: Option<&mut Embedder<'_>>,
    conversation: i64,
    stop: Option<Arc<AtomicBool>>,
) -> Result<Vec<String>> {
    let relu = memory.reviewed_until(conversation)?;
    let messages: Vec<(i64, String)> = memory
        .messages_depuis(relu)?
        .into_iter()
        .filter(|(_, c, _, _)| *c == conversation)
        .map(|(id, _, role, texte)| {
            let qui = if role == "user" {
                "Utilisateur"
            } else {
                "Embryon"
            };
            (id, format!("{qui} : {texte}\n"))
        })
        .collect();
    if messages.is_empty() {
        return Ok(Vec::new());
    }
    session.a_part(EXTRACTION_PROMPT, &[], 0.0, stop, |s| {
        let max = (s.n_ctx() * 2 / 3).max(256);
        let mut added = Vec::new();
        let mut reste = &messages[..];
        while !reste.is_empty() {
            let compter = |t: &str| s.compter(t);
            let mut texte = String::new();
            let mut place = max;
            let mut n = 0;
            for (_, m) in reste {
                let m = crate::contexte::couper(m, max / 2, &compter);
                let t = compter(&m);
                if t > place && n > 0 {
                    break;
                }
                place = place.saturating_sub(t);
                texte.push_str(&m);
                n += 1;
            }
            s.reset();
            let (mut answer, mut stats) =
                s.ask(&format!("Conversation :\n\n{texte}"), 1536, |_| {})?;
            if !stats.interrompue && extraction_ratee(&answer) {
                tracing::debug!("relecture mal formée : {answer:?}");
                // Un petit modèle bavarde parfois au lieu d'écrire ses lignes : on insiste
                // une fois, sinon ces souvenirs seraient perdus.
                (answer, stats) = s.ask(RAPPEL_FORMAT, 1024, |_| {})?;
                if extraction_ratee(&answer) {
                    tracing::warn!("relecture illisible ({} caractères)", answer.len());
                    tracing::debug!("{answer:?}");
                }
            }
            if stats.interrompue {
                break;
            }
            added.extend(ranger(
                memory,
                embedder.as_deref_mut(),
                conversation,
                &answer,
            )?);
            memory.mark_reviewed(conversation, reste[n - 1].0)?;
            reste = &reste[n..];
        }
        Ok(added)
    })
}

/// Enregistre les souvenirs écrits par le modèle, sauf ceux déjà connus.
fn ranger(
    memory: &Memory,
    mut embedder: Option<&mut Embedder<'_>>,
    conversation: i64,
    answer: &str,
) -> Result<Vec<String>> {
    // Détails privés : jamais dans une recherche web (embryon_esprit::recherche_sure).
    for p in prives_extraits(answer) {
        let _ = embryon_esprit::ajouter_prive(memory, &p);
    }
    let mut added = Vec::new();
    for (kind, content, importance) in parse_extraction(answer) {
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
    Ok(added)
}

/// Objets JSON trouvés dans un texte, un par ligne ou étalés, même rangés dans une liste.
fn objets_json(texte: &str) -> Vec<serde_json::Value> {
    let mut v = Vec::new();
    let mut reste = texte;
    while let Some(i) = reste.find('{') {
        reste = &reste[i..];
        let mut lecteur = serde_json::Deserializer::from_str(reste).into_iter();
        match lecteur.next() {
            Some(Ok(o)) => {
                v.push(o);
                reste = &reste[lecteur.byte_offset()..];
            }
            _ => reste = &reste[1..],
        }
    }
    v
}

/// Lit les souvenirs écrits en JSON par le modèle, en tolérant le bruit autour.
pub fn parse_extraction(answer: &str) -> Vec<(MemoryKind, String, i64)> {
    objets_json(answer)
        .iter()
        .filter_map(|v| {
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

/// Détails privés signalés par le modèle dans ses souvenirs (champ « prives »).
pub fn prives_extraits(answer: &str) -> Vec<String> {
    objets_json(answer)
        .iter()
        .filter_map(|v| v.get("prives")?.as_array().cloned())
        .flatten()
        .filter_map(|p| p.as_str().map(|s| s.trim().to_owned()))
        .filter(|p| p.chars().count() >= 3 && p.chars().count() <= 80)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn details_prives_extraits() {
        let r = "{\"genre\":\"fait\",\"contenu\":\"Sa sœur Léa vit à Annecy.\",\"prives\":[\"Léa\",\"Annecy\",\"x\"]}\n{\"genre\":\"fait\",\"contenu\":\"Il code en Rust.\"}";
        assert_eq!(prives_extraits(r), vec!["Léa", "Annecy"]);
        assert_eq!(parse_extraction(r).len(), 2);
    }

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
        // Réponse réelle de Gemma 4 E2B : une liste étalée sur plusieurs lignes.
        let etalee =
            "```json\n[\n  {\n    \"genre\": \"fait\",\n    \"contenu\": \"Son oiseau préféré \
                      est le colibri {oui}.\",\n    \"importance\": 4\n  },\n  {\n    \"genre\": \
                      \"fait\",\n    \"contenu\": \"Son chat s'appelle Pixel.\"\n  }\n]\n```";
        let out = parse_extraction(etalee);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].1, "Son oiseau préféré est le colibri {oui}.");
        assert!(!extraction_ratee(etalee));
        // Coupée en route : ce qui est entier est gardé.
        assert_eq!(parse_extraction(&etalee[..etalee.len() - 40]).len(), 1);
        assert!(parse_extraction("AUCUN").is_empty());
        assert!(!extraction_ratee("Aucun."));
        assert!(extraction_ratee(""));
        assert!(extraction_ratee(
            "Voici ce que je retiens : il aime les colibris."
        ));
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
