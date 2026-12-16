//! Veille de nuit (Embryon est curieuse) : avant la séance d'entraînement, modèle encore
//! chargé, elle relit les échanges du jour, choisit quelques sujets à creuser, se
//! renseigne avec son navigateur en **lecture seule** et range une fiche sourcée dans sa
//! base de savoir. Le lendemain, la première réponse peut en dire un mot.

use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Result;
use embryon_core::Config;
use embryon_evolution::registre::aujourdhui;
use embryon_evolution::veille::{self, DejaVus};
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
    let permis = outils_lecture(tools);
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
        let trouve = chercher(
            model,
            &opts,
            tools,
            &permis,
            &veille::consigne(&s, &profil),
            arret,
        );
        if let Ok(t) = &trouve {
            ranger_sources(memory, embedder.as_deref_mut(), &t.sources);
        }
        match trouve.map(|t| veille::lire_fiche(&t.reponse)) {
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

/// Outils de lecture offerts par la boîte à outils.
pub fn outils_lecture(tools: &dyn ToolBox) -> Vec<embryon_llm::ToolSpec> {
    tools
        .specs()
        .into_iter()
        .filter(|t| veille::OUTILS_LECTURE.contains(&t.name.as_str()))
        .collect()
}

/// Page d'une source libre lue pendant une recherche.
#[derive(Debug, Clone)]
pub struct Source {
    pub adresse: String,
    pub titre: String,
    pub texte: String,
    pub licence: &'static str,
}

/// Ce qu'une recherche rapporte.
#[derive(Debug, Clone, Default)]
pub struct Trouvaille {
    pub reponse: String,
    pub sources: Vec<Source>,
}

/// Range les pages de sources libres dans la base de savoir (une entrée par adresse).
pub fn ranger_sources(
    memory: &mut Memory,
    mut embedder: Option<&mut Embedder<'_>>,
    sources: &[Source],
) {
    // Plusieurs parties d'une même page : réunies.
    let mut par_page: Vec<(String, String, String, &str)> = Vec::new();
    for s in sources {
        match par_page.iter_mut().find(|p| p.0 == s.adresse) {
            Some(p) => {
                if !p.2.contains(&s.texte) {
                    p.2.push_str("\n\n");
                    p.2.push_str(&s.texte);
                }
            }
            None => par_page.push((
                s.adresse.clone(),
                s.titre.clone(),
                s.texte.clone(),
                s.licence,
            )),
        }
    }
    for (adresse, titre, texte, licence) in par_page {
        let r = crate::docs::add_text(
            memory,
            embedder.as_deref_mut(),
            &format!("source:{adresse}"),
            &format!("{titre} ({adresse})"),
            &format!("Source : {adresse} — licence : {licence}\n\n{texte}"),
        );
        match r {
            Ok(_) => {
                let _ = memory.journal_add("source", &adresse);
            }
            Err(e) => tracing::warn!("source {adresse} non rangée : {e:#}"),
        }
    }
}

/// Une recherche : le modèle appelle les outils de lecture, puis écrit sa réponse finale.
pub fn chercher(
    model: &Model<'_>,
    opts: &SessionOptions,
    tools: &mut dyn ToolBox,
    permis: &[embryon_llm::ToolSpec],
    consigne: &str,
    arret: &AtomicBool,
) -> Result<Trouvaille> {
    let mut session = model.chat(opts, veille::SYSTEME_RECHERCHE, 0.3)?;
    session.set_tools(permis)?;
    let (mut texte, _) = session.ask(consigne, 1200, |_| {})?;
    let mut sources = Vec::new();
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
        // Page d'une source libre : gardée pour la base de savoir.
        if out.ok && matches!(call.name.as_str(), "ouvrir_page" | "lire_page") {
            let champ = |k: &str| {
                out.response
                    .get(k)
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_owned()
            };
            let adresse = champ("adresse");
            if let Some(licence) = veille::source_libre(&adresse) {
                let texte = champ("texte");
                if texte.len() > 200 {
                    sources.push(Source {
                        adresse,
                        titre: champ("titre"),
                        texte,
                        licence,
                    });
                }
            }
        }
        let (suite, _) = session.tool_response(&call.name, &out.response, None, 1200, |_| {})?;
        texte = suite;
        if etapes > ETAPES_MAX + 2 {
            break;
        }
    }
    Ok(Trouvaille {
        reponse: texte,
        sources,
    })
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
