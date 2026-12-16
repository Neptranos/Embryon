//! Veille de nuit (Embryon est curieuse) : avant la séance d'entraînement, modèle encore
//! chargé, elle relit les échanges du jour, choisit quelques sujets à creuser, se
//! renseigne avec son navigateur en **lecture seule** et range une fiche sourcée dans sa
//! base de savoir. Le lendemain, la première réponse peut en dire un mot.

use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Result;
use embryon_core::Config;
use embryon_evolution::registre::aujourdhui;
use embryon_evolution::veille::{self, DejaVus, Sujet};
use embryon_llm::{Embedder, Model, SessionOptions};
use embryon_memory::Memory;

use crate::outils::{ToolBox, ToolOutput};

/// Dernier message déjà relu par la veille.
pub const META_DERNIER: &str = "veille_dernier_message";
/// Sujets déjà creusés (JSON [`DejaVus`]).
pub const META_DEJA: &str = "veille_sujets";
/// Sujets de la nuit à mentionner le lendemain (JSON liste).
pub const META_A_DIRE: &str = "veille_a_dire";

/// Appels d'outils au plus pour un sujet.
const ETAPES_MAX: usize = 10;

/// Lance la veille. Rend les sujets creusés (fiches rangées).
pub fn veiller(
    cfg: &Config,
    model: &Model<'_>,
    memory: &mut Memory,
    mut embedder: Option<&mut Embedder<'_>>,
    tools: &mut dyn ToolBox,
    arret: &AtomicBool,
    progres: &dyn Fn(&str),
) -> Result<Vec<String>> {
    let depuis: i64 = memory
        .meta(META_DERNIER)?
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let messages = memory.messages_depuis(depuis)?;
    let Some(dernier) = messages.last().map(|m| m.0) else {
        return Ok(Vec::new());
    };
    let echanges: Vec<(String, String)> = messages
        .iter()
        .map(|(_, _, role, texte)| (role.clone(), texte.clone()))
        .collect();
    let jour = aujourdhui();
    let mut deja: DejaVus = memory
        .meta(META_DEJA)?
        .and_then(|j| serde_json::from_str(&j).ok())
        .unwrap_or_default();

    // 1. Les sujets du jour.
    progres("Veille : je relis la journée…");
    let opts = SessionOptions {
        n_ctx: 12_288,
        ..SessionOptions::default()
    };
    let sujets = {
        let mut s = model.chat(&opts, veille::SYSTEME_SUJETS, 0.0)?;
        let (r, _) = s.ask(
            &format!(
                "Échanges de la journée :\n\n{}",
                veille::transcription(&echanges, 20_000)
            ),
            700,
            |_| {},
        )?;
        veille::lire_sujets(&r)
    };
    let sujets = deja.choisir(sujets, cfg.evolution.veille_sujets, &jour);
    memory.set_meta(META_DERNIER, &dernier.to_string())?;

    // 2. Se renseigner sur chacun.
    let permis: Vec<_> = tools
        .specs()
        .into_iter()
        .filter(|t| veille::OUTILS_LECTURE.contains(&t.name.as_str()))
        .collect();
    if permis.is_empty() {
        return Ok(Vec::new());
    }
    let mut faits = Vec::new();
    for s in sujets {
        if arret.load(Ordering::SeqCst) {
            break;
        }
        progres(&format!("Veille : je me renseigne sur « {} »…", s.sujet));
        let profil: Vec<String> =
            crate::souvenirs::recall(cfg, memory, embedder.as_deref_mut(), &s.sujet)?
                .into_iter()
                .map(|m| m.content)
                .collect();
        match chercher(model, &opts, tools, &permis, &s, &profil, arret) {
            Ok(Some(fiche)) => {
                let titre = format!("Veille : {}", s.sujet);
                let texte = format!("{titre} ({jour})\nPourquoi : {}\n\n{fiche}", s.pourquoi);
                crate::docs::add_text(
                    memory,
                    embedder.as_deref_mut(),
                    &format!("veille:{}", veille::cle(&s.sujet)),
                    &titre,
                    &texte,
                )?;
                let _ = memory.journal_add("veille", &format!("fiche « {} »", s.sujet));
                faits.push(s.sujet.clone());
            }
            Ok(None) => {
                let _ =
                    memory.journal_add("veille", &format!("rien de fiable sur « {} »", s.sujet));
            }
            Err(e) => tracing::warn!("veille sur {} : {e:#}", s.sujet),
        }
        deja.noter(&s.sujet, &jour);
    }
    memory.set_meta(META_DEJA, &serde_json::to_string(&deja)?)?;
    if !faits.is_empty() {
        memory.set_meta(META_A_DIRE, &serde_json::to_string(&faits)?)?;
    }
    Ok(faits)
}

/// Une recherche : le modèle appelle les outils de lecture, puis écrit sa fiche.
fn chercher(
    model: &Model<'_>,
    opts: &SessionOptions,
    tools: &mut dyn ToolBox,
    permis: &[embryon_llm::ToolSpec],
    s: &Sujet,
    profil: &[String],
    arret: &AtomicBool,
) -> Result<Option<String>> {
    let mut session = model.chat(opts, veille::SYSTEME_RECHERCHE, 0.3)?;
    session.set_tools(permis)?;
    let (mut texte, _) = session.ask(&veille::consigne(s, profil), 1200, |_| {})?;
    let mut etapes = 0;
    while let Some(call) = session.take_tool_call() {
        etapes += 1;
        let out = if arret.load(Ordering::SeqCst) {
            ToolOutput::erreur("Jérémie est revenu : écris ta fiche maintenant avec ce que tu as.")
        } else if etapes > ETAPES_MAX {
            ToolOutput::erreur("assez de recherches : écris ta fiche maintenant")
        } else if !veille::OUTILS_LECTURE.contains(&call.name.as_str()) {
            ToolOutput::erreur(
                "pendant la veille, seuls chercher_web, ouvrir_page et lire_page sont permis",
            )
        } else {
            tools.call(&call)
        };
        let (suite, _) = session.tool_response(&call.name, &out.response, None, 1200, |_| {})?;
        texte = suite;
        if etapes > ETAPES_MAX + 2 {
            break;
        }
    }
    Ok(veille::lire_fiche(&texte))
}

/// Note du lendemain (une seule fois).
pub fn note_a_dire(memory: &Memory) -> Option<String> {
    let j = memory
        .meta(META_A_DIRE)
        .ok()
        .flatten()
        .filter(|j| !j.is_empty())?;
    let _ = memory.set_meta(META_A_DIRE, "");
    let sujets: Vec<String> = serde_json::from_str(&j).ok()?;
    veille::note_du_lendemain(&sujets)
}
