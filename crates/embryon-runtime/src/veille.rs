//! Veille de nuit (Embryon est curieuse) : avant la séance d'entraînement, modèle encore
//! chargé, elle relit les échanges du jour, choisit quelques sujets à creuser, se
//! renseigne avec son navigateur en **lecture seule** et range une fiche sourcée dans sa
//! base de savoir. Le lendemain, la première réponse peut en dire un mot.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use anyhow::Result;
use embryon_core::Config;
use embryon_evolution::registre::aujourdhui;
use embryon_evolution::veille::{self, DejaVus};
use embryon_llm::{ChatSession, Embedder};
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
    session: &mut ChatSession<'_>,
    memory: &mut Memory,
    mut embedder: Option<&mut Embedder<'_>>,
    tools: &mut dyn ToolBox,
    arret: &Arc<AtomicBool>,
    progres: &dyn Fn(&str),
) -> Result<Vec<String>> {
    // 0. Son programme de la nuit, composé par elle (une fois par nuit).
    if let Err(e) = programme_de_la_nuit(cfg, session, memory, arret) {
        tracing::warn!("programme de la nuit : {e:#}");
    }
    let depuis: i64 = memory
        .meta(META_DERNIER)?
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let messages = memory.messages_depuis(depuis)?;
    // Sans échange nouveau, elle creuse encore ses objectifs et son programme.
    let dernier = messages.last().map(|m| m.0);
    if dernier.is_none()
        && crate::objectifs::sujets_de_veille(memory).is_empty()
        && embryon_esprit::programme(memory)
            .ok()
            .flatten()
            .is_none_or(|p| p.sujets.is_empty())
    {
        return Ok(Vec::new());
    }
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
    let stop = Some(Arc::clone(arret));
    let place = (session.n_ctx() * 2).min(20_000);
    let r = if echanges.is_empty() {
        String::new()
    } else {
        let (r, stats) = session.a_part(veille::SYSTEME_SUJETS, &[], 0.0, stop.clone(), |s| {
            s.ask(
                &format!(
                    "Échanges de la journée :\n\n{}",
                    veille::transcription(&echanges, place)
                ),
                700,
                |_| {},
            )
        })?;
        if stats.interrompue {
            return Ok(Vec::new()); // Jérémie est revenu : la journée sera relue une autre fois.
        }
        r
    };
    let sujets = veille::lire_sujets(&r);
    // Pas de nombre imposé : ceux qu'elle a choisis, ou ceux de son programme, bornés seulement
    // par le temps qu'elle s'est donné.
    let max = match cfg.evolution.veille_sujets {
        0 => usize::MAX,
        n => n,
    };
    let programme = embryon_esprit::programme(memory).ok().flatten();
    let mut sujets = sujets;
    if let Some(p) = &programme {
        for s in &p.sujets {
            sujets.push(veille::Sujet {
                sujet: s.clone(),
                pourquoi: p.pourquoi.clone(),
                recherche: s.clone(),
            });
        }
    }
    // Ses objectifs ouverts qui veulent découvrir ou retenir : n'importe quel sujet.
    let mut lies: Vec<(String, String)> = Vec::new();
    for (sujet, pourquoi, recherche, id) in crate::objectifs::sujets_de_veille(memory) {
        lies.push((sujet.clone(), id));
        sujets.push(veille::Sujet {
            sujet,
            pourquoi,
            recherche,
        });
    }
    let sujets = deja.choisir(sujets, max, &jour);
    let fin = programme.filter(|p| p.curiosite_min > 0).map(|p| {
        std::time::Instant::now() + std::time::Duration::from_secs(p.curiosite_min as u64 * 60)
    });

    // 2. Se renseigner sur chacun.
    let permis = outils_lecture(tools);
    if permis.is_empty() {
        return Ok(Vec::new());
    }
    let prives = embryon_esprit::prives(memory).unwrap_or_default();
    let mut politesse = embryon_esprit::Politesse::new(cfg.esprit.politesse_ms);
    // Sources libres retenues par elle, réglage des licences, questions d'examen à écarter.
    let mut registre = registre_des_sources(memory);
    let reglage = embryon_evolution::sources::Reglage {
        nc: cfg.evolution.licences_nc,
        nd: cfg.evolution.licences_nd,
    };
    let examen = embryon_evolution::decontamination::Index::examen(
        &cfg.evolution.exercices_dir.join("examen"),
    )
    .ok();
    // Disque presque plein : elle lit encore, mais ne range plus de pages.
    let disque_plein = embryon_esprit::mesurer(&cfg.home)
        .bloque(&embryon_esprit::Bornes::from(&cfg.esprit))
        .is_some_and(|r| r.contains("disque"));
    let mut faits = Vec::new();
    for s in sujets {
        if arret.load(Ordering::SeqCst) || fin.is_some_and(|f| std::time::Instant::now() >= f) {
            break;
        }
        progres(&format!("Veille : je me renseigne sur « {} »…", s.sujet));
        let sens = crate::index::sens(embedder.as_deref_mut(), &s.sujet)?;
        let profil: Vec<String> = crate::souvenirs::recall(cfg, memory, sens.as_deref(), &s.sujet)?
            .into_iter()
            .map(|m| m.content)
            .collect();
        let consigne = veille::consigne(&s, &profil);
        let trouve = session.a_part(
            veille::SYSTEME_RECHERCHE,
            &permis,
            0.3,
            stop.clone(),
            |session| {
                chercher_sources(
                    session,
                    tools,
                    &consigne,
                    arret,
                    &prives,
                    &mut politesse,
                    &mut registre,
                    reglage,
                )
            },
        );
        if arret.load(Ordering::SeqCst) {
            break; // recherche inachevée : ni fiche, ni sujet marqué comme vu
        }
        if let Ok(t) = &trouve {
            if !disque_plein {
                ranger_sources_garde(memory, embedder.as_deref_mut(), &t.sources, examen.as_ref());
            }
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
                if let Some((_, id)) = lies.iter().find(|(x, _)| *x == s.sujet) {
                    let debut: String = fiche.chars().take(200).collect();
                    let _ = crate::objectifs::fiche_rangee(memory, id, &debut);
                }
                faits.push(s.sujet.clone());
            }
            Ok(None) => {
                let _ =
                    memory.journal_add("veille", &format!("rien de fiable sur « {} »", s.sujet));
            }
            Err(e) => tracing::warn!("veille sur un sujet : {e:#}"),
        }
        deja.noter(&s.sujet, &jour);
    }
    if !arret.load(Ordering::SeqCst) {
        // Interrompue : la journée sera relue, sans refaire les sujets déjà vus.
        if let Some(d) = dernier {
            memory.set_meta(META_DERNIER, &d.to_string())?;
        }
    }
    memory.set_meta(META_DEJA, &serde_json::to_string(&deja)?)?;
    memory.set_meta(META_SOURCES, &serde_json::to_string(&registre)?)?;
    if !faits.is_empty() {
        memory.set_meta(META_A_DIRE, &serde_json::to_string(&faits)?)?;
    }
    Ok(faits)
}

/// Clé coffre du registre des sources libres qu'elle a examinées.
pub const META_SOURCES: &str = "sources_libres";

/// Registre des sources libres (vide au départ : la liste de départ s'applique).
pub fn registre_des_sources(memory: &Memory) -> embryon_evolution::sources::Registre {
    memory
        .meta(META_SOURCES)
        .ok()
        .flatten()
        .and_then(|j| serde_json::from_str(&j).ok())
        .unwrap_or_default()
}

/// Examine un site (texte de sa page de licence) et note dans le registre la décision et pourquoi.
pub fn examiner_source(
    cfg: &Config,
    memory: &Memory,
    url: &str,
    texte_licence: &str,
    raison: &str,
) -> Result<embryon_evolution::sources::Source> {
    let mut r = registre_des_sources(memory);
    let reglage = embryon_evolution::sources::Reglage {
        nc: cfg.evolution.licences_nc,
        nd: cfg.evolution.licences_nd,
    };
    let s = r
        .examiner(url, texte_licence, raison, reglage, &aujourdhui())
        .clone();
    memory.set_meta(META_SOURCES, &serde_json::to_string(&r)?)?;
    memory.journal_add(
        "source",
        &format!(
            "{} {} : {}",
            s.site,
            if s.retenue { "retenue" } else { "refusée" },
            s.pourquoi
        ),
    )?;
    Ok(s)
}

/// Le modèle de la session, comme [`embryon_esprit::Penseur`] (session à part, interruptible).
fn penseur<'s, 'm>(
    session: &'s mut ChatSession<'m>,
    arret: &'s Arc<AtomicBool>,
) -> impl FnMut(&str, usize, &AtomicBool) -> Result<String> + use<'s, 'm> {
    move |invite: &str, max: usize, _annuler: &AtomicBool| {
        let (r, stats) =
            session.a_part("Tu es Embryon.", &[], 0.3, Some(Arc::clone(arret)), |s| {
                s.ask(invite, max, |_| {})
            })?;
        anyhow::ensure!(!stats.interrompue, "interrompue");
        Ok(r)
    }
}

/// Compose le programme de la nuit s'il n'y en a pas encore pour cette nuit, et compacte le
/// carnet d'avis en leçons. Le matériel est mesuré ; le temps disponible va jusqu'à la fin de
/// la nuit (`[evolution] nuit_fin`).
pub fn programme_de_la_nuit(
    cfg: &Config,
    session: &mut ChatSession<'_>,
    memory: &Memory,
    arret: &Arc<AtomicBool>,
) -> Result<Option<embryon_esprit::Programme>> {
    use chrono::Timelike;
    let maintenant = embryon_esprit::maintenant();
    if let Some(p) = embryon_esprit::programme(memory)? {
        if maintenant - p.quand < chrono::Duration::hours(12) {
            return Ok(Some(p));
        }
    }
    let mut materiel = embryon_esprit::mesurer(&cfg.home);
    let fin = cfg.evolution.nuit_fin as i64;
    let heure = maintenant.hour() as i64 * 60 + maintenant.minute() as i64;
    let jusqua = (fin * 60 - heure).rem_euclid(24 * 60);
    materiel.minutes_disponibles = Some(jusqua as u32);
    let deja: Vec<String> = memory
        .meta(META_DEJA)?
        .and_then(|j| serde_json::from_str::<DejaVus>(&j).ok())
        .map(|d| d.sujets.into_keys().rev().take(30).collect())
        .unwrap_or_default();
    let mut p = penseur(session, arret);
    let _ = embryon_esprit::compacter(memory, &mut p, arret);
    embryon_esprit::composer_programme(
        memory,
        &cfg.esprit,
        &mut p,
        &materiel,
        &deja,
        "experts de code (cœur s'il sait s'entraîner, sinon second niveau)",
        arret,
    )
}

/// Ce qui partirait sur le web contient-il une information personnelle ?
fn refus_personnel(
    call: &embryon_llm::ToolCall,
    prives: &[String],
) -> Option<embryon_esprit::Refus> {
    let champ = match call.name.as_str() {
        "chercher_web" => "requete",
        "ouvrir_page" => "adresse",
        _ => return None,
    };
    let valeur = call
        .args
        .get(champ)
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    embryon_esprit::recherche_sure(valeur, prives).err()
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
    pub licence: String,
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
    embedder: Option<&mut Embedder<'_>>,
    sources: &[Source],
) {
    ranger_sources_garde(memory, embedder, sources, None);
}

/// [`ranger_sources`], en écartant les pages qui recopient l'examen (décontamination 13 mots) :
/// la base de savoir ne doit jamais lui souffler une réponse d'épreuve.
pub fn ranger_sources_garde(
    memory: &mut Memory,
    mut embedder: Option<&mut Embedder<'_>>,
    sources: &[Source],
    examen: Option<&embryon_evolution::decontamination::Index>,
) {
    let sources: Vec<&Source> = sources
        .iter()
        .filter(|s| {
            let sale = examen.is_some_and(|i| i.contamine(&s.texte));
            if sale {
                let _ = memory.journal_add("source", &format!("écartée (examen) : {}", s.adresse));
            }
            !sale
        })
        .collect();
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
                s.licence.as_str(),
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
            Err(e) => tracing::warn!("source non rangée : {e:#}"),
        }
    }
}

/// Une recherche : le modèle appelle les outils de lecture, puis écrit sa réponse finale.
/// La session est déjà prête (invite [`veille::SYSTEME_RECHERCHE`] et outils de lecture).
pub fn chercher(
    session: &mut ChatSession<'_>,
    tools: &mut dyn ToolBox,
    consigne: &str,
    arret: &AtomicBool,
) -> Result<Trouvaille> {
    let mut politesse = embryon_esprit::Politesse::new(POLITESSE_MS);
    chercher_garde(session, tools, consigne, arret, &[], &mut politesse)
}

/// Écart par défaut entre deux requêtes au même site (ms).
pub const POLITESSE_MS: u64 = 2_000;

/// [`chercher`], avec les garde-fous dans le code : aucune recherche ne part si elle contient
/// une information personnelle (mail, numéro, lien à paramètres, un des `prives`), et une
/// requête au plus par site toutes les `politesse`.
pub fn chercher_garde(
    session: &mut ChatSession<'_>,
    tools: &mut dyn ToolBox,
    consigne: &str,
    arret: &AtomicBool,
    prives: &[String],
    politesse: &mut embryon_esprit::Politesse,
) -> Result<Trouvaille> {
    let mut registre = embryon_evolution::sources::Registre::default();
    chercher_sources(
        session,
        tools,
        consigne,
        arret,
        prives,
        politesse,
        &mut registre,
        embryon_evolution::sources::Reglage::default(),
    )
}

/// [`chercher_garde`], en gardant les pages des sources libres de son registre (celles
/// qu'elle a retenues après lecture de leur licence) en plus de la liste de départ.
#[allow(clippy::too_many_arguments)]
pub fn chercher_sources(
    session: &mut ChatSession<'_>,
    tools: &mut dyn ToolBox,
    consigne: &str,
    arret: &AtomicBool,
    prives: &[String],
    politesse: &mut embryon_esprit::Politesse,
    registre: &mut embryon_evolution::sources::Registre,
    reglage: embryon_evolution::sources::Reglage,
) -> Result<Trouvaille> {
    let (mut texte, _) = session.ask(consigne, 1200, |_| {})?;
    let mut sources = Vec::new();
    let mut etapes = 0;
    while let Some(call) = session.take_tool_call() {
        etapes += 1;
        let out = if arret.load(Ordering::SeqCst) {
            break; // Jérémie est revenu
        } else if etapes > ETAPES_MAX {
            ToolOutput::erreur("assez de recherches : écris ta fiche maintenant")
        } else if !veille::OUTILS_LECTURE.contains(&call.name.as_str()) {
            ToolOutput::erreur(
                "pendant la veille, seuls chercher_web, ouvrir_page et lire_page sont permis",
            )
        } else if let Some(refus) = refus_personnel(&call, prives) {
            ToolOutput::erreur(format!("{refus} : reformule sans aucun détail personnel"))
        } else {
            let site = match call.name.as_str() {
                "chercher_web" => "https://search.brave.com/".to_owned(),
                "ouvrir_page" => call
                    .args
                    .get("adresse")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_owned(),
                _ => String::new(), // lire_page relit la page déjà chargée
            };
            if !site.is_empty() {
                let attente = politesse.attendre(&site, std::time::Instant::now());
                if !attente.is_zero() {
                    std::thread::sleep(attente);
                }
            }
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
            // Site encore inconnu : elle lit sa licence sur la page même (pied de page,
            // mentions) et note sa décision et pourquoi dans le registre.
            if registre.licence_de(&adresse, reglage).is_none()
                && !registre
                    .sources
                    .iter()
                    .any(|x| x.site == embryon_evolution::sources::domaine(&adresse))
            {
                // Seul le pied de page compte : un article qui parle de licences ne fait
                // pas d'un site une source libre.
                let texte = champ("texte");
                let debut = texte
                    .char_indices()
                    .rev()
                    .nth(1500)
                    .map(|(i, _)| i)
                    .unwrap_or(0);
                let pied = &texte[debut..];
                let licence = embryon_evolution::sources::lire_licence(pied);
                if licence != embryon_evolution::sources::Licence::Inconnue {
                    let raison = format!(
                        "trouvée en cherchant : {}",
                        consigne
                            .lines()
                            .next()
                            .unwrap_or("")
                            .chars()
                            .take(120)
                            .collect::<String>()
                    );
                    registre.examiner(&adresse, pied, &raison, reglage, &aujourdhui());
                }
            }
            if let Some(licence) = registre.licence_de(&adresse, reglage) {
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
        // Garder de quoi écrire la fiche.
        let place = session.n_ctx().saturating_sub(session.ctx_used() + 1500);
        let reponse = if place < 200 {
            serde_json::json!({"erreur": "plus de place : écris ta fiche maintenant"})
        } else {
            crate::contexte::borner(&out.response, place, &|t| session.compter(t))
        };
        let (suite, _) = session.tool_response(&call.name, &reponse, None, 1200, |_| {})?;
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

#[cfg(test)]
mod tests {
    use super::*;

    fn appel(nom: &str, champ: &str, valeur: &str) -> embryon_llm::ToolCall {
        let mut args = serde_json::Map::new();
        args.insert(champ.into(), serde_json::Value::String(valeur.into()));
        embryon_llm::ToolCall {
            name: nom.into(),
            args,
        }
    }

    #[test]
    fn rien_de_personnel_ne_part() {
        let prives = vec!["Rue des Lilas".to_string()];
        assert!(refus_personnel(
            &appel("chercher_web", "requete", "nouveautés Vulkan 2026"),
            &prives
        )
        .is_none());
        assert!(refus_personnel(
            &appel("chercher_web", "requete", "travaux rue des lilas"),
            &prives
        )
        .is_some());
        assert!(refus_personnel(
            &appel("ouvrir_page", "adresse", "https://x.fr/?mail=a@b.fr"),
            &prives
        )
        .is_some());
        assert!(refus_personnel(&appel("lire_page", "partie", "2"), &prives).is_none());
    }
}
