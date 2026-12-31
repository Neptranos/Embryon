//! Rappel des souvenirs pendant la discussion, et extraction des souvenirs
//! d'une conversation (« relire la journée »).

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use anyhow::Result;
use embryon_core::Config;
use embryon_llm::{ChatSession, Embedder, Model, SessionOptions};
use embryon_memory::{ChunkHit, Memory, MemoryItem, MemoryKind};
use embryon_naissance as naissance;

/// Souvenirs pertinents pour un message : par le sens et par les mots qui comptent.
pub fn recall(
    cfg: &Config,
    memory: &Memory,
    sens: Option<&[f32]>,
    message: &str,
) -> Result<Vec<MemoryItem>> {
    let k = cfg.memory.recall;
    let trouves = memory.rappeler(message, sens, k, cfg.memory.max_distance)?;
    crate::apercu::completer(memory, message, trouves, k)
}

/// Message envoyé au modèle : souvenirs utiles + message de l'utilisateur.
pub fn with_memories(message: &str, memories: &[MemoryItem]) -> String {
    with_context(message, memories, &[], "Jérémie")
}

/// Un souvenir sur lui, à son nom : « l'utilisateur » et un « je » qu'il a noté lui-même se
/// mélangeaient avec elle.
fn a_son_nom(souvenir: &MemoryItem, lui: &str) -> String {
    let t = (souvenir.content)
        .replace("L'utilisateur", lui)
        .replace("l'utilisateur", lui);
    let je = t
        .to_lowercase()
        .replace('’', "'")
        .split(|c: char| !c.is_alphanumeric())
        .any(|m| ["je", "j", "moi", "mon", "ma", "mes"].contains(&m));
    // Dans une correction, « je » peut être elle : ce qu'elle doit faire autrement.
    if je && souvenir.kind != MemoryKind::Correction {
        format!("{lui} dit : « {t} »")
    } else {
        t
    }
}

/// Message envoyé au modèle, puis les souvenirs et les extraits de documents. Le message
/// vient d'abord : son début peut être lu pendant que Jérémie parle encore. `lui` : son prénom.
pub fn with_context(
    message: &str,
    memories: &[MemoryItem],
    chunks: &[ChunkHit],
    lui: &str,
) -> String {
    if memories.is_empty() && chunks.is_empty() {
        return message.to_owned();
    }
    let mut s = format!("{}\n\n[Fin du message]\n", message.trim());
    if !memories.is_empty() {
        s.push_str(
            "[Souvenirs qui peuvent être utiles, du plus ancien au plus récent. Si deux se \
             contredisent, la situation a changé : seul le dernier est vrai, réponds avec lui, et \
             ne parle de l'ancien que s'il te le demande. Ne les cite pas s'ils ne servent pas]\n",
        );
        // Consigne mesurée sur Gemma E2B, avec un ancien et un nouveau souvenir : 5 justes sur
        // 6, contre 0 à 2 sans elle.
        let mut memories: Vec<&MemoryItem> = memories.iter().collect();
        memories.sort_by_key(|m| m.id);
        // Chacun dit de qui il parle : après une naissance, son « je m'appelle Embryon » répondait à
        // « comment est-ce que je m'appelle ? » (une fois sur cinq, 30/12).
        memories.sort_by_key(|m| !naissance::d_elle(&m.content));
        let mut avant = None;
        for m in memories {
            let elle = naissance::d_elle(&m.content);
            if avant != Some(elle) {
                if elle {
                    s.push_str("Sur toi, Embryon (« je » y est toi) :\n");
                } else {
                    s.push_str(&format!("Sur {lui}, qui te parle :\n"));
                }
                avant = Some(elle);
            }
            // La date dit si « en ce moment » ou « le mois prochain » valent encore.
            let date = chrono::DateTime::parse_from_rfc3339(&m.created_at)
                .map(|d| format!(", noté le {}", d.format("%d/%m/%Y")))
                .unwrap_or_default();
            let passe = if m.passe() { ", c'est passé" } else { "" };
            s.push_str(&format!(
                "- ({}{date}{passe}) {}\n",
                m.kind.as_str(),
                if elle {
                    m.content.clone()
                } else {
                    a_son_nom(m, lui)
                }
            ));
        }
    }
    if !chunks.is_empty() {
        s.push_str("[Extraits de documents de l'utilisateur — cite le titre si tu t'en sers]\n");
        for c in chunks {
            s.push_str(&format!("« {} » : {}\n", c.title, c.text));
        }
    }
    s.truncate(s.trim_end().len());
    s
}

// Mesuré avec Gemma 26B (Q3_K_XL) sur 16 phrases dites en passant, dont 8 jamais utilisées pour
// régler la consigne : « faits durables, utiles à long terme » en retenait 11 (la place de la
// voiture ou les livres à rendre se perdaient), celle-ci 16, et rien de cinq échanges banals.
const EXTRACTION_PROMPT: &str =
    "Tu relis une conversation entre l'utilisateur et toi (Embryon) pour décider ce qu'il faut \
retenir. Retiens ce qu'il pourrait te redemander, ou s'attendre à ce que tu saches, un autre \
jour, même dès demain : les faits sur lui, ses proches et sa vie, ses préférences, ses projets, \
ce qui l'attend et quand, où sont ses affaires, ce qu'il a promis, où il en est dans ce qu'il \
fait, lit ou regarde, son humeur du moment si elle est marquante, et les corrections qu'il t'a \
faites. Une petite chose dite en passant compte aussi : dans le doute, retiens-la avec \
l'importance 1. Ignore les politesses, les questions et exercices auxquels tu as répondu, et le \
détail des documents ou des textes qu'il te fait lire. Écris chaque souvenir comme une phrase \
autonome à la 3e personne (« L'utilisateur… »). Remplace les dates relatives (« demain », « la \
semaine prochaine ») par la vraie date.

Réponds UNIQUEMENT par des lignes JSON, une par souvenir, sans texte autour :
{\"genre\": \"fait|preference|humeur|correction\", \"contenu\": \"…\", \"importance\": 1-5, \
\"prives\": [\"…\"], \"jusqua\": \"AAAA-MM-JJ\"}
« prives » (facultatif) : les noms propres personnels que contient ce souvenir et qui ne doivent \
jamais partir dans une recherche web : son nom, ceux de ses proches, sa ville ou sa rue, son \
employeur. Jamais un nom de produit, de langage, de lieu célèbre ou de domaine.
« jusqua » (facultatif) : le dernier jour où ce souvenir sert, seulement pour un rendez-vous, un trajet \
ou une échéance ; jamais pour une habitude ou une situation qui commence.
Si rien ne mérite d'être retenu, réponds exactement : AUCUN";

const RAPPEL_FORMAT: &str =
    "Écris maintenant seulement les lignes JSON demandées, une par souvenir : \
{\"genre\": \"fait\", \"contenu\": \"L'utilisateur…\", \"importance\": 3}. Sinon, réponds : AUCUN";

/// Tokens de conversation relus à la fois. Mesuré sur Gemma E2B, huit faits dits entre six longs
/// documents : 1 retenu avec tout ensemble, 8 en relisant chaque document à part.
const MORCEAU_RELU: usize = 500;
/// À partir de là, un message est relu seul, jusqu'à `DOCUMENT_RELU` tokens.
const MESSAGE_LONG: usize = 160;
const DOCUMENT_RELU: usize = 2048;
/// Tokens gardés d'une réponse d'Embryon : elle sert à comprendre l'échange.
const REPONSE_RELUE: usize = 120;
/// Ajouté à la relecture d'un message long.
const NOTE_LONG: &str = "\n\n(Message long. Si l'utilisateur y parle de lui et de sa vie, retiens-le. \
Si c'est un document qu'il te fait lire, rien de son contenu n'est à retenir, pas même la réponse à \
sa question : ni numéros, ni relevés, ni noms. Dans ce cas, réponds : AUCUN)";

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
    // (numéro, texte, est de l'utilisateur)
    let messages: Vec<(i64, String, bool)> = memory
        .messages_depuis(relu)?
        .into_iter()
        .filter(|(_, c, _, _)| *c == conversation)
        .map(|(id, _, role, texte)| {
            let lui = role == "user";
            let qui = if lui { "Utilisateur" } else { "Embryon" };
            (id, format!("{qui} : {texte}\n"), lui)
        })
        .collect();
    if messages.is_empty() {
        return Ok(Vec::new());
    }
    let jour = memory
        .messages(conversation)?
        .last()
        .and_then(|m| chrono::DateTime::parse_from_rfc3339(&m.created_at).ok())
        .unwrap_or_else(|| chrono::Local::now().fixed_offset());
    // Avec la date seule, « jeudi » est devenu « jeudi 1er janvier 2027 », un vendredi.
    let jour = crate::contexte::semaine(jour.date_naive());
    session.a_part(EXTRACTION_PROMPT, &[], 0.0, stop, |s| {
        let max = s.n_ctx() * 2 / 3;
        let mut added = Vec::new();
        let mut reste = &messages[..];
        while !reste.is_empty() {
            let compter = |t: &str| s.compter(t);
            let (mut texte, n, long) = morceau(reste, max, &compter);
            if long {
                texte.push_str(NOTE_LONG);
            }
            s.reset();
            let (mut answer, mut stats) = s.ask(
                &format!("Conversation du {jour} :\n\n{texte}"),
                1536,
                |_| {},
            )?;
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
            let answer = crate::contexte::accorder_jours(&answer, &texte);
            added.extend(ranger(
                memory,
                embedder.as_deref_mut(),
                conversation,
                &answer,
                long,
            )?);
            memory.mark_reviewed(conversation, reste[n - 1].0)?;
            reste = &reste[n..];
        }
        Ok(added)
    })
}

/// Début de `reste` à relire en une fois, et combien de messages il prend (au moins un).
/// Un long message de l'utilisateur (`true` à la fin) est toujours seul : les faits dits autour
/// s'y noieraient. La réponse qui le suit est passée : sans lui, elle ne veut plus rien dire.
fn morceau(
    reste: &[(i64, String, bool)],
    max: usize,
    compter: &dyn Fn(&str) -> usize,
) -> (String, usize, bool) {
    let mut texte = String::new();
    let mut place = max.min(MORCEAU_RELU);
    let mut n = 0;
    for (_, m, lui) in reste {
        if *lui && compter(m) > MESSAGE_LONG {
            if n > 0 {
                break;
            }
            let reponse = reste.get(1).is_some_and(|(_, _, lui)| !lui);
            return (
                crate::contexte::couper(m, max.min(DOCUMENT_RELU), compter),
                1 + usize::from(reponse),
                true,
            );
        }
        let m = if *lui {
            m.clone()
        } else {
            crate::contexte::couper(m, REPONSE_RELUE, compter)
        };
        let t = compter(&m);
        if t > place && n > 0 {
            break;
        }
        place = place.saturating_sub(t);
        texte.push_str(&m);
        n += 1;
    }
    (texte, n, false)
}

/// Enregistre les souvenirs écrits par le modèle, sauf ceux déjà connus.
fn ranger(
    memory: &Memory,
    mut embedder: Option<&mut Embedder<'_>>,
    conversation: i64,
    answer: &str,
    long: bool,
) -> Result<Vec<String>> {
    // Détails privés : jamais dans une recherche web (embryon_esprit::recherche_sure).
    for p in prives_extraits(answer) {
        let _ = embryon_esprit::ajouter_prive(memory, &p);
    }
    let mut added = Vec::new();
    for (kind, content, importance, jusqua) in parse_extraction(answer) {
        let emb = match embedder.as_deref_mut() {
            Some(e) => Some(e.embed(&content)?),
            None => None,
        };
        // Déjà en mémoire : on ne le rajoute pas. Les vecteurs seuls ne suffisent pas à le
        // dire : « 5821 euros » et « 7350 euros » n'y sont qu'à 0,064 (bge-m3), et c'est
        // alors la correction de Jérémie qui se perdait.
        if let Some(v) = &emb {
            if memory
                .search_by_embedding(v, 3)?
                .iter()
                .any(|(m, d)| *d < 0.08 && memes_mots(&m.content, &content))
            {
                continue;
            }
        }
        let id = memory.add_memory(
            kind,
            &content,
            importance,
            Some(conversation),
            emb.as_deref(),
        )?;
        // Une date déjà passée vient d'une erreur de calcul : mieux vaut ne pas s'y fier.
        if let Some(j) = jusqua.filter(|j| *j >= chrono::Local::now().date_naive()) {
            memory.valable_jusqua(id, Some(j))?;
        }
        // Tiré d'un document ou d'un long récit : il ne prend la place d'aucun autre souvenir.
        if long {
            memory.consolide(id)?;
        }
        added.push(content);
    }
    Ok(added)
}

/// Mêmes mots, à l'ordre, à la casse et à la ponctuation près : un nombre, un nom ou une
/// négation en plus suffit à dire autre chose.
fn memes_mots(a: &str, b: &str) -> bool {
    let mots = |t: &str| -> std::collections::BTreeSet<String> {
        t.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|m| !m.is_empty())
            .map(str::to_owned)
            .collect()
    };
    mots(a) == mots(b)
}

const CONSOLIDATION_PROMPT: &str = "Tu ranges ta mémoire sur l'utilisateur. On te donne un souvenir \
récent et d'anciens souvenirs qui parlent peut-être de la même chose, avec leur date. Décide :
- le récent rend un ancien faux ou dépassé (déménagement, changement d'avis, projet terminé) : \
{\"action\": \"remplacer\", \"ids\": [anciens dépassés]}
- ils disent la même chose ou se complètent sur le même sujet précis : {\"action\": \"fusionner\", \
\"ids\": [anciens à fondre], \"contenu\": \"une phrase qui garde TOUTES les informations, sans rien inventer\"}
- ils sont différents, ou tu hésites : {\"action\": \"garder\"}

Réponds UNIQUEMENT par une ligne JSON.";

/// Au-delà de cette distance, deux souvenirs ne parlent pas de la même chose.
const DISTANCE_PROCHE: f64 = 0.35;

/// Ce que le modèle propose pour un souvenir récent.
#[derive(Debug, PartialEq)]
enum Rangement {
    Garder,
    Remplacer(Vec<i64>),
    Fusionner(Vec<i64>, String),
}

/// Lit la décision ; tout ce qui est douteux devient « garder ».
fn lire_rangement(reponse: &str, permis: &[i64]) -> Rangement {
    let lire = || {
        let json = reponse.get(reponse.find('{')?..=reponse.rfind('}')?)?;
        let v: serde_json::Value = serde_json::from_str(json).ok()?;
        let mut ids: Vec<i64> = v
            .get("ids")?
            .as_array()?
            .iter()
            // Les petits modèles écrivent parfois "10" au lieu de 10.
            .filter_map(|i| i.as_i64().or_else(|| i.as_str()?.trim().parse().ok()))
            .filter(|i| permis.contains(i))
            .collect();
        ids.sort_unstable();
        ids.dedup();
        if ids.is_empty() {
            return None;
        }
        let contenu = v
            .get("contenu")
            .and_then(|c| c.as_str())
            .map(|c| c.trim().to_owned())
            .filter(|c| (8..=600).contains(&c.chars().count()));
        match v.get("action")?.as_str()? {
            "remplacer" => Some(Rangement::Remplacer(ids)),
            "fusionner" => Some(Rangement::Fusionner(ids, contenu?)),
            _ => None,
        }
    };
    lire().unwrap_or(Rangement::Garder)
}

/// Compare les souvenirs récents aux anciens : ce qui est dépassé est archivé, ce qui se
/// répète est regroupé. Rien n'est effacé pour de bon. Rend le nombre de souvenirs archivés.
pub fn consolider(
    session: &mut ChatSession<'_>,
    memory: &Memory,
    embedder: &mut Embedder<'_>,
    stop: Arc<AtomicBool>,
) -> Result<usize> {
    let mut archives = memory.oublier_humeurs(30)?;
    let nouveaux = memory.a_consolider(20)?;
    // (récent, son vecteur, anciens proches du même genre)
    let mut a_voir = Vec::new();
    for m in nouveaux {
        let v = embedder.embed(&m.content)?;
        let proches: Vec<MemoryItem> = memory
            .search_by_embedding(&v, 8)?
            .into_iter()
            .filter(|(p, d)| {
                // Une « correction » peut démentir un « fait ».
                p.id < m.id && p.kind != MemoryKind::Humeur && *d <= DISTANCE_PROCHE
            })
            .map(|x| x.0)
            .take(5)
            .collect();
        // Une humeur ne remplace pas une autre : elles s'effacent avec le temps.
        if proches.is_empty() || m.kind == MemoryKind::Humeur {
            memory.consolide(m.id)?;
        } else {
            a_voir.push((m, proches));
        }
    }
    if a_voir.is_empty() {
        return Ok(archives);
    }
    session.a_part(CONSOLIDATION_PROMPT, &[], 0.0, Some(stop), |s| {
        for (m, proches) in &a_voir {
            // Un ancien a pu être archivé au tour précédent.
            let mut permis = Vec::new();
            let mut liste = String::new();
            for p in proches {
                if let Some(p) = memory.souvenir(p.id)? {
                    permis.push(p.id);
                    liste.push_str(&format!("{} ({}) : {}\n", p.id, jour(&p), p.content));
                }
            }
            if permis.is_empty() {
                memory.consolide(m.id)?;
                continue;
            }
            s.reset();
            let (r, stats) = s.ask(
                &format!(
                    "Souvenir récent ({}) : {}\n\nAnciens souvenirs :\n{liste}",
                    jour(m),
                    m.content
                ),
                400,
                |_| {},
            )?;
            if stats.interrompue {
                break;
            }
            let (ids, raison) = match lire_rangement(&r, &permis) {
                Rangement::Garder => (Vec::new(), ""),
                Rangement::Remplacer(mut ids) => {
                    let mut anciens = lire_tous(memory, &ids)?;
                    anciens.retain(|a| !autre_reference(&m.content, &a.content));
                    ids.retain(|i| anciens.iter().any(|a| a.id == *i));
                    if ids.is_empty() {
                        tracing::info!("remplacement écarté : deux références différentes");
                        memory.consolide(m.id)?;
                        continue;
                    }
                    let c = avec_avant(&m.content, &anciens);
                    let v = embedder.embed(&c)?;
                    memory.reecrire(m.id, &c, Some(&v))?;
                    (ids, "remplacé par un souvenir plus récent")
                }
                Rangement::Fusionner(ids, contenu)
                    if !garde_tout(&m.content, &lire_tous(memory, &ids)?, &contenu) =>
                {
                    tracing::info!("regroupement écarté : il perdait une information");
                    (Vec::new(), "")
                }
                Rangement::Fusionner(ids, contenu) => {
                    let v = embedder.embed(&contenu)?;
                    memory.reecrire(m.id, &contenu, Some(&v))?;
                    // Un fait durable fondu avec un rendez-vous ne passe pas avec lui.
                    if lire_tous(memory, &ids)?
                        .iter()
                        .any(|a| a.jusqua != m.jusqua)
                    {
                        memory.valable_jusqua(m.id, None)?;
                    }
                    (ids, "regroupé avec un autre souvenir")
                }
            };
            for id in ids {
                memory.archiver(id, raison)?;
                archives += 1;
            }
            memory.consolide(m.id)?;
        }
        Ok(archives)
    })
}

fn lire_tous(memory: &Memory, ids: &[i64]) -> Result<Vec<MemoryItem>> {
    let mut v = Vec::new();
    for id in ids {
        v.extend(memory.souvenir(*id)?);
    }
    Ok(v)
}

/// Chacun nomme sa référence (« KX-1074 », « KX-1111 ») et elles diffèrent : ce sont deux objets,
/// pas un changement. Le 26B s'y trompe quand le reste de la phrase est le même.
fn autre_reference(a: &str, b: &str) -> bool {
    let references = |t: &str| -> std::collections::BTreeSet<String> {
        // Le souvenir lui-même, sans son historique.
        actuel(t)
            .split(|c: char| !c.is_alphanumeric() && c != '-')
            .filter(|m| {
                m.chars().any(char::is_uppercase)
                    && m.chars().filter(char::is_ascii_digit).count() >= 2
            })
            .map(str::to_owned)
            .collect()
    };
    let (a, b) = (references(a), references(b));
    !a.is_empty() && !b.is_empty() && a.is_disjoint(&b)
}

const AVANT: &str = " (avant, noté le ";

/// Un souvenir sans ce qui valait avant lui.
fn actuel(t: &str) -> &str {
    t.split_once(AVANT).map_or(t, |(debut, _)| debut)
}

/// Le souvenir à jour, puis ce qu'il remplace et depuis quand. Écrit sans le modèle, qui
/// pourrait se tromper de valeur. Une seule étape en arrière : le reste est aux archives.
fn avec_avant(recent: &str, anciens: &[MemoryItem]) -> String {
    let recent = actuel(recent.trim());
    match anciens.iter().max_by_key(|a| a.id) {
        Some(a) => format!("{recent}{AVANT}{} : {})", jour(a), actuel(&a.content)),
        None => recent.to_owned(),
    }
}

/// Un regroupement garde-t-il chaque nombre et chaque mot qui compte ? Un petit modèle a déjà
/// réduit « noix de cajou et arachides » à « noix de cajou ».
fn garde_tout(recent: &str, anciens: &[MemoryItem], groupe: &str) -> bool {
    let mots = |t: &str| -> Vec<String> {
        t.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|m| m.chars().count() >= 4 || m.chars().any(|c| c.is_ascii_digit()))
            .map(|m| {
                // « allergie » et « allergique » se valent ; deux nombres, jamais.
                let n = if m.chars().any(|c| c.is_ascii_digit()) {
                    usize::MAX
                } else {
                    4
                };
                m.chars().take(n).collect()
            })
            .collect()
    };
    let gardes = mots(groupe);
    std::iter::once(recent)
        .chain(anciens.iter().map(|a| a.content.as_str()))
        .flat_map(mots)
        .all(|m| gardes.contains(&m))
}

fn jour(m: &MemoryItem) -> &str {
    m.created_at.get(..10).unwrap_or("?")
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
/// Le dernier champ est le dernier jour utile, pour un rendez-vous ou une échéance.
pub fn parse_extraction(answer: &str) -> Vec<(MemoryKind, String, i64, Option<chrono::NaiveDate>)> {
    objets_json(answer)
        .iter()
        .filter_map(|v| {
            let kind = MemoryKind::parse(v.get("genre")?.as_str()?)?;
            let content = v.get("contenu")?.as_str()?.trim().to_owned();
            if content.is_empty() {
                return None;
            }
            let importance = v.get("importance").and_then(|i| i.as_i64()).unwrap_or(3);
            let jusqua = v.get("jusqua").and_then(|j| j.as_str()?.parse().ok());
            Some((kind, content, importance, jusqua))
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
    fn un_long_message_est_relu_seul() {
        let compter = |t: &str| t.split_whitespace().count();
        let court = |id, lui| (id, "Le code est 4408.\n".to_owned(), lui);
        let long = |id, lui| (id, "mot ".repeat(5000), lui);
        let m = [
            court(1, true),
            court(2, false),
            long(3, true),
            long(4, false),
            court(5, true),
        ];
        let (t, n, seul) = morceau(&m, 8000, &compter);
        assert_eq!((t.matches("4408").count(), n, seul), (2, 2, false));
        // Avec la réponse au document, qui n'est pas relue.
        let (t, n, seul) = morceau(&m[2..], 8000, &compter);
        assert!(seul && n == 2 && compter(&t) <= DOCUMENT_RELU);
        assert_eq!(morceau(&m[2..3], 8000, &compter).1, 1);
        // La longue réponse d'Embryon est réduite : le fait qui la suit reste lisible.
        let (t, n, _) = morceau(&m[3..], 8000, &compter);
        assert!(n == 2 && t.contains("4408") && compter(&t) <= REPONSE_RELUE + 10);
        let suite: Vec<_> = (0..500).map(|i| court(i, true)).collect();
        let (_, n, _) = morceau(&suite, 8000, &compter);
        assert_eq!(n, MORCEAU_RELU / 4);
    }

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
    fn decisions_de_rangement() {
        let l = |r: &str| lire_rangement(r, &[3, 7]);
        assert_eq!(
            l(r#"```{"action": "remplacer", "ids": [3, 99, 3]}```"#),
            Rangement::Remplacer(vec![3])
        );
        // Réponse réelle de Gemma 4 E2B : l'identifiant entre guillemets.
        assert_eq!(
            l(r#"{"action": "remplacer", "ids": ["7"]}"#),
            Rangement::Remplacer(vec![7])
        );
        assert_eq!(
            l(r#"{"action":"fusionner","ids":[7],"contenu":"Il habite à Nantes."}"#),
            Rangement::Fusionner(vec![7], "Il habite à Nantes.".into())
        );
        // Identifiant inventé, texte vide, bavardage : on ne touche à rien.
        for r in [
            r#"{"action":"remplacer","ids":[42]}"#,
            r#"{"action":"fusionner","ids":[3],"contenu":""}"#,
            r#"{"action":"garder"}"#,
            "je ne sais pas",
        ] {
            assert_eq!(l(r), Rangement::Garder);
        }
    }

    #[test]
    fn un_mot_change_n_est_pas_un_doublon() {
        for (a, b) in [
            (
                "Le budget est de 5821 euros.",
                "Le budget est de 7350 euros.",
            ),
            ("Sa sœur s'appelle Maëlys.", "Sa sœur s'appelle Maëlis."),
            ("Il aime le café.", "Il n'aime plus le café."),
            ("Il n'aime pas le café.", "Il aime le café."),
        ] {
            assert!(!memes_mots(a, b), "{a} / {b}");
        }
        assert!(memes_mots("Il aime le café.", "il aime le café"));
    }

    fn souvenir(id: i64, content: &str) -> MemoryItem {
        MemoryItem {
            id,
            kind: MemoryKind::Fait,
            content: content.into(),
            importance: 3,
            created_at: "2026-12-20T21:14:00+01:00".into(),
            jusqua: None,
        }
    }

    #[test]
    fn un_souvenir_remplace_dit_ce_qui_valait_avant() {
        let s = avec_avant("Réunion le 27 mars.", &[souvenir(1, "Réunion le 14 mars.")]);
        assert_eq!(
            s,
            "Réunion le 27 mars. (avant, noté le 2026-12-20 : Réunion le 14 mars.)"
        );
        // Sans fin : le texte ne grossit pas à chaque changement.
        let mut s = s;
        for i in 0..30 {
            s = avec_avant(&format!("Réunion le {i} avril."), &[souvenir(1, &s)]);
        }
        assert_eq!(
            s,
            "Réunion le 29 avril. (avant, noté le 2026-12-20 : Réunion le 28 avril.)"
        );
    }

    #[test]
    fn deux_objets_ne_se_remplacent_pas() {
        let serie = |n: &str| format!("Le compresseur porte le numéro de série {n}.");
        assert!(autre_reference(&serie("KX-1111"), &serie("KX-1074")));
        assert!(!autre_reference(&serie("KX-1111"), &serie("KX-1111")));
        for (a, b) in [
            ("Réunion le 27 mars 2027.", "Réunion le 14 mars 2027."),
            ("Train à 7h12.", "Train à 9h40."),
            ("Budget de 7350 euros.", "Budget de 5821 euros."),
            (
                "Le portail s'ouvre avec 9152.",
                "Le portail s'ouvre avec AB44.",
            ),
        ] {
            assert!(!autre_reference(a, b), "{a} / {b}");
        }
    }

    #[test]
    fn un_regroupement_ne_perd_rien() {
        let recent = "L'utilisateur est allergique aux noix de cajou et aux arachides.";
        let anciens = [souvenir(
            1,
            "L'utilisateur a une allergie aux noix de cajou.",
        )];
        assert!(garde_tout(recent, &anciens, recent));
        assert!(!garde_tout(recent, &anciens, &anciens[0].content));
        assert!(!garde_tout("Code 4408.", &[], "Code 440."));
    }

    #[test]
    fn le_plus_recent_vient_en_dernier() {
        // Le rappel classe par pertinence, pas par date.
        let s = with_memories(
            "Et le budget ?",
            &[souvenir(9, "7350 euros"), souvenir(2, "5821 euros")],
        );
        assert!(s.find("5821").unwrap() < s.find("7350").unwrap());
        assert!(s.contains("seul le dernier est vrai"));
    }

    #[test]
    fn memories_are_prefixed() {
        let m = MemoryItem {
            id: 1,
            kind: MemoryKind::Fait,
            content: "Il s'appelle Jérémie.".into(),
            importance: 3,
            created_at: String::new(),
            jusqua: Some("2020-01-01".into()),
        };
        let s = with_memories("Salut", std::slice::from_ref(&m));
        assert!(s.contains("- (fait, c'est passé) Il"));
        let m = MemoryItem { jusqua: None, ..m };
        let s = with_memories("Salut", std::slice::from_ref(&m));
        assert!(s.contains("- (fait) Il s'appelle Jérémie.") && s.starts_with("Salut\n"));
        assert!(!s.contains("Sur toi"));
        assert_eq!(
            a_son_nom(&souvenir(1, "L'utilisateur aime le thé."), "Camille"),
            "Camille aime le thé."
        );
        assert_eq!(
            a_son_nom(&souvenir(1, "Je suis jardinier."), "Camille"),
            "Camille dit : « Je suis jardinier. »"
        );
        // Le sien d'abord, à part : « je » n'y est pas la même personne.
        let mut elle = souvenir(9, "Ma naissance, le 30/12/2026 : je m'appelle Embryon.");
        elle.created_at.clear();
        let s = with_memories("Salut", &[m, elle]);
        let place = |t: &str| s.find(t).unwrap();
        assert!(place("Sur toi, Embryon") < place("Ma naissance"));
        assert!(place("Ma naissance") < place("Sur Jérémie, qui te parle"));
        assert!(place("Sur Jérémie") < place("Il s'appelle"));
        assert_eq!(with_memories("Salut", &[]), "Salut");
    }
}
