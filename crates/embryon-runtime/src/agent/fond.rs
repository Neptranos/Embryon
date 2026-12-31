//! Travaux entre deux messages : tâches de fond, séances, documents scannés, suivi du coffre.

use super::*;

/// Ce qu'Embryon se demande devant un message inachevé.
pub(super) const CONSIGNE_INTERVENIR: &str =
    "(Pour toi, pas écrit par Jérémie : il n'a pas fini, voilà \
seulement le début de son message. L'interrompre doit lui rendre service tout de suite : il part \
sur un malentendu ou une erreur importante, ou tu as déjà la réponse exacte à ce qu'il cherche. \
Si tu hésites, si c'est un détail ou s'il manque la suite pour comprendre, laisse-le finir. \
Réponds seulement RIEN pour le laisser finir, sinon la seule phrase, courte, à lui dire \
maintenant.)";

pub(super) fn note_date() -> String {
    format!(
        "(Pour toi, pas écrit par Jérémie : nous sommes le {}, il est {}.)",
        contexte::jour(chrono::Local::now().date_naive()),
        chrono::Local::now().format("%H:%M")
    )
}

/// Ce que garde la conversation d'une réponse faite d'un son, sans un mot.
pub(super) const SON_SANS_MOTS: &str = "♪";

/// Numéros des réponses qu'Embryon commence d'elle-même, loin de ceux des messages.
pub(super) const SUITES: u64 = 1 << 50;

/// Message auquel Embryon est en train de répondre : (conversation, texte).
pub(super) const CLE_EN_COURS: &str = "message_en_cours";

/// Au lancement : range dans sa conversation le message dont la réponse a été coupée par un
/// arrêt brutal (coupure de courant, programme arrêté de force). Rend cette conversation.
/// `ecrit` : ce qu'elle avait déjà écrit, si on l'a encore.
pub(super) fn recuperer_echange_coupe(memory: &Memory, ecrit: &str) -> Result<Option<i64>> {
    let Some(v) = memory.meta(CLE_EN_COURS)?.filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    let mut coupee = None;
    if let Ok((conversation, said)) = serde_json::from_str::<(i64, String)>(&v) {
        memory.add_message(conversation, "user", &said)?;
        memory.add_message(
            conversation,
            "assistant",
            format!("{ecrit}\n[réponse coupée : je me suis arrêtée brusquement]").trim_start(),
        )?;
        coupee = Some(conversation);
    }
    memory.set_meta(CLE_EN_COURS, "")?;
    Ok(coupee)
}

/// Fait la prochaine tâche de fond due (une à la fois), et ne prévient Jérémie que s'il
/// y a du nouveau.
pub(super) fn tache_de_fond(
    session: &mut ChatSession<'_>,
    memory: &mut Memory,
    embedder: Option<&mut embryon_llm::Embedder<'_>>,
    tools: &mut dyn ToolBox,
    arret: &Arc<AtomicBool>,
    emit: &dyn Fn(Event),
) -> Result<()> {
    use embryon_evolution::taches;
    let maintenant = chrono::Local::now();
    let mut liste = crate::outils_agent::lire_taches(memory);
    let Some(t) = liste.due(maintenant) else {
        return Ok(());
    };
    let permis = crate::veille::outils_lecture(tools);
    if permis.is_empty() {
        return Ok(());
    }
    let mut embedder = embedder;
    let consigne = taches::consigne(&t);
    let trouve = session.a_part(
        embryon_evolution::veille::SYSTEME_RECHERCHE,
        &permis,
        0.3,
        Some(Arc::clone(arret)),
        |s| crate::veille::chercher(s, tools, &consigne, arret),
    );
    let trouve = match trouve {
        Ok(t) => t,
        Err(e) => {
            // Ni acharnement chaque minute, ni silence quand elle renonce.
            if liste.echouee(t.id, maintenant) {
                emit(Event::Info {
                    message: format!(
                        "Je n'arrive pas à faire la tâche n° {} ({}) : {e:#}. {}",
                        t.id,
                        t.consigne,
                        if t.frequence == taches::Frequence::UneFois {
                            "Je l'abandonne ; redemande-la-moi si elle compte encore."
                        } else {
                            "Je réessaierai à son prochain tour."
                        }
                    ),
                });
            }
            crate::outils_agent::sauver_taches(memory, &liste)?;
            return Err(e);
        }
    };
    crate::veille::ranger_sources(memory, embedder.as_deref_mut(), &trouve.sources);
    let r = trouve.reponse;
    if arret.load(Ordering::SeqCst) {
        return Ok(()); // interrompue : refaite plus tard
    }
    let cr = taches::compte_rendu(&r);
    if let Some(c) = &cr {
        emit(Event::Info {
            message: format!("Tâche n° {} ({}) :\n{c}", t.id, t.consigne),
        });
        crate::docs::add_text(
            memory,
            embedder,
            &format!("tache:{}", t.id),
            &format!("Tâche n° {} : {}", t.id, t.consigne),
            &format!(
                "{} — {}\n\n{c}",
                t.consigne,
                maintenant.format("%d/%m/%Y %H:%M")
            ),
        )?;
    }
    let _ = memory.journal_add(
        "tache",
        &format!(
            "n° {} : {}",
            t.id,
            if cr.is_some() {
                "du nouveau"
            } else {
                "rien de nouveau"
            }
        ),
    );
    liste = crate::outils_agent::lire_taches(memory);
    liste.faite(t.id, cr.as_deref().unwrap_or(""), maintenant);
    crate::outils_agent::sauver_taches(memory, &liste)
}

/// Compte les langages de programmation cités dans une demande (ceux qu'Embryon ne
/// sait pas encore exécuter) et, si la séance de la nuit a décidé d'en proposer un,
/// rend la note à ajouter à la demande (une seule fois).
pub(super) fn initiative(cfg: &Config, memory: &Memory, text: &str) -> Option<String> {
    use crate::evolution::{langages_connus, META_BESOINS, META_INITIATIVE};
    use embryon_evolution::langages::{self, Besoins};
    let connus = langages_connus(cfg);
    if !langages::reperer(text).is_empty() {
        let mut b: Besoins = memory
            .meta(META_BESOINS)
            .ok()
            .flatten()
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default();
        b.noter(text, &aujourdhui(), &connus);
        if let Ok(j) = serde_json::to_string(&b) {
            let _ = memory.set_meta(META_BESOINS, &j);
        }
    }
    let id = memory
        .meta(META_INITIATIVE)
        .ok()
        .flatten()
        .filter(|i| !i.is_empty())?;
    let _ = memory.set_meta(META_INITIATIVE, "");
    if connus.contains(&id) {
        return None;
    }
    Some(format!(
        "\n\n[Note pour toi, pas de Jérémie : il te parle souvent de {} et tu ne sais pas encore \
         exécuter ce langage dans ton bac à sable. Après ta réponse, propose-lui en une phrase de \
         l'apprendre. S'il accepte, cherche toi-même sur le web un interpréteur ou compilateur open \
         source qui produit du WebAssembly WASI et ses exercices MultiPL-E, puis appelle \
         apprendre_langage : il lui montrera la recette et n'installera rien sans son accord.]",
        langages::nom_repere(&id)
    ))
}

/// Elle écrit son premier souvenir ; sans effet hors d'une naissance. En cas d'échec ou si
/// l'utilisateur revient, la naissance reste ouverte et ce sera refait. Sans `arret`, elle finit
/// maintenant, quoi qu'il manque.
pub(super) fn finir_naissance(
    disc: &mut Discussion,
    session: &mut ChatSession<'_>,
    memory: &Memory,
    tools: Option<&dyn ToolBox>,
    embedder: Option<&mut embryon_llm::Embedder<'_>>,
    arret: Option<&Arc<AtomicBool>>,
    emit: &dyn Fn(Event),
) {
    let Some(e) = disc.eveil.as_mut() else { return };
    let finie = match e.raconter(session, memory, embedder, &disc.charte, arret) {
        Ok(finie) => finie,
        Err(err) => {
            tracing::warn!("premier souvenir : {err:#}");
            false
        }
    };
    if finie {
        emit(Event::Naissance { phase: e.phase() });
        sauvegarder_changements(&disc.cfg, memory, COPIE_MAX);
    }
    if finie {
        // Tous ses modes d'emploi, comme au prochain lancement : elle n'aura pas à les relire.
        disc.groupes = contexte::groupes_de_depart(session.n_ctx());
    }
    // L'invite ne parle plus de naissance.
    disc.a_basculer |= finie;
    if session.ctx_used() == 0 && !disc.fil.vide() {
        disc.reconstruire(session, tools, &|_| {});
    }
}

/// Enregistre l'invite et les outils tels qu'elle vient de les lire, si le prochain lancement les
/// trouvera pareils : au premier démarrage après sa naissance, tout relire prenait 86 s (31/12).
pub(super) fn garder_preparation(
    disc: &Discussion,
    session: &mut ChatSession<'_>,
    memory: &Memory,
    modele: &Path,
) {
    let nait = (disc.eveil.as_ref()).is_some_and(|e| e.invite().is_some());
    if !nait
        && !disc.a_basculer
        && disc.groupes == contexte::groupes_de_depart(session.n_ctx())
        && session.tete_prete()
    {
        crate::preparation::garder(session, memory, &disc.cfg.vault_dir(), modele);
    }
}

/// Leurs derniers échanges, toutes conversations confondues.
pub(super) fn derniers_tours(memory: &Memory) -> Result<Vec<(String, String)>> {
    let mut messages = Vec::new();
    for c in memory.messages_depuis(0)?.into_iter().rev().take(12).rev() {
        if messages.last() != Some(&c.1) {
            messages.push(c.1);
        }
    }
    let mut v = Vec::new();
    for c in messages {
        v.extend(tours(&memory.messages(c)?));
    }
    Ok(v.split_off(v.len().saturating_sub(6)))
}

/// Échanges (Jérémie, Embryon) d'une conversation enregistrée.
pub(super) fn tours(messages: &[embryon_memory::StoredMessage]) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = Vec::new();
    for m in messages {
        match m.role.as_str() {
            "user" => v.push((m.content.clone(), String::new())),
            "assistant" => match v.last_mut() {
                Some((_, r)) if r.is_empty() => r.clone_from(&m.content),
                // Elle a parlé d'elle-même ensuite (image regardée…).
                Some((_, r)) => r.push_str(&format!("\n\n{}", m.content)),
                None => {}
            },
            _ => {}
        }
    }
    // Un message resté sans réponse (panne) casserait l'alternance.
    v.retain(|(_, r)| !r.is_empty());
    v
}

/// Ce qu'Embryon a appris et ce dont elle s'occupe.
pub(super) fn savoir(memory: &Memory, charte: &str, registre: &Registre) -> Result<Event> {
    Ok(Event::Savoir {
        documents: memory.list_documents()?,
        taches: crate::outils_agent::lire_taches(memory).liste,
        experts: registre
            .experts
            .iter()
            .filter(|e| e.courante().is_some())
            .map(|e| ExpertInfo {
                id: e.id.clone(),
                domaine: e.domaine.clone(),
                versions: e.historique.len(),
                utilisations: e.utilisations,
            })
            .collect(),
        charte: charte.to_owned(),
    })
}

/// Séances commencées au plus dans une même nuit.
pub(super) const SEANCES_MAX: u32 = 3;

/// Note la séance de cette nuit : finie, ou à reprendre (trois essais au plus).
pub(super) fn noter_seance(memory: &Memory, finie: bool) {
    let jour = aujourdhui();
    let essais = memory
        .meta("evolution_essais")
        .ok()
        .flatten()
        .and_then(|v| v.strip_prefix(&format!("{jour}:"))?.parse::<u32>().ok())
        .unwrap_or(0)
        + 1;
    let _ = memory.set_meta("evolution_essais", &format!("{jour}:{essais}"));
    if finie || essais >= SEANCES_MAX {
        let _ = memory.set_meta("evolution_derniere", &jour);
    }
}

/// Un document scanné en cours de lecture.
pub(super) struct LectureScan {
    pub(super) nom: String,
    pub(super) cle: String,
    pub(super) empreinte: String,
    pub(super) scan: crate::scan::Scan,
    /// Prochaine page à lire.
    pub(super) page: usize,
    pub(super) texte: String,
    /// Pages dont l'image n'a pas pu être lue.
    pub(super) manquees: usize,
}

/// Lit la page suivante d'un document scanné. Rend vrai quand il est fini et rangé.
pub(super) fn lire_scan(
    l: &mut LectureScan,
    session: &mut ChatSession<'_>,
    vision: &mut Vision,
    memory: &mut Memory,
    embedder: Option<&mut embryon_llm::Embedder<'_>>,
    arret: &Arc<AtomicBool>,
    emit: &dyn Fn(Event),
) -> Result<bool> {
    let total = l.scan.pages();
    if l.page < total {
        emit(Event::Progress {
            message: format!("Je lis « {} » : page {} sur {total}…", l.nom, l.page + 1),
        });
        match l.scan.lire(l.page, session, vision, Arc::clone(arret)) {
            Ok(None) => return Ok(false), // Jérémie parle : cette page sera relue ensuite.
            Ok(Some(t)) => {
                if !t.trim().is_empty() {
                    l.texte
                        .push_str(&format!("[Page {}]\n{}\n\n", l.page + 1, t.trim()));
                }
            }
            Err(e) => {
                tracing::warn!("page {} du document scanné : {e:#}", l.page + 1);
                l.manquees += 1;
                if l.manquees == total {
                    return Err(e);
                }
            }
        }
        l.page += 1;
        if l.page < total {
            return Ok(false);
        }
    }
    if l.texte.is_empty() {
        anyhow::bail!("je n'y vois aucun texte");
    }
    let n = docs::store(memory, embedder, &l.cle, &l.nom, &l.empreinte, &l.texte)?;
    let reste = match l.manquees {
        0 => String::new(),
        m => format!(" {m} page(s) sont restées illisibles."),
    };
    emit(Event::Info {
        message: format!(
            "J'ai lu « {} » en entier et je l'ai ajouté à ma base de savoir ({n} morceaux).{reste}",
            l.nom
        ),
    });
    Ok(true)
}

/// Vrai si c'est le moment d'une séance d'évolution : activée, la nuit (heures
/// réglables), personne depuis un moment, et pas déjà faite aujourd'hui.
pub(super) fn moment_d_evoluer(cfg: &Config, memory: &Memory, derniere_activite: Instant) -> bool {
    let ev = &cfg.evolution;
    if !ev.active || derniere_activite.elapsed() < Duration::from_secs(ev.inactivite_min * 60) {
        return false;
    }
    let heure = chrono::Timelike::hour(&chrono::Local::now());
    if !dans_la_nuit(heure, ev.nuit_debut, ev.nuit_fin) {
        return false;
    }
    memory.meta("evolution_derniere").ok().flatten().as_deref() != Some(aujourdhui().as_str())
}

/// L'heure est-elle dans [debut, fin) ? (gère les plages qui passent minuit : 22 → 6).
pub(super) fn dans_la_nuit(heure: u32, debut: u32, fin: u32) -> bool {
    if debut <= fin {
        heure >= debut && heure < fin
    } else {
        heure >= debut || heure < fin
    }
}
