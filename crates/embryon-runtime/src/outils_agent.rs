//! Outils que l'agent gère lui-même (ils touchent au coffre) : changer sa charte avec
//! l'accord de Jérémie, et les tâches de fond qu'il lui confie.

use embryon_core::Config;
use embryon_evolution::taches::{Frequence, Taches};
use embryon_llm::{ParamType, ToolCall, ToolParam, ToolSpec};
use embryon_memory::Memory;
use serde_json::json;

use crate::outils::{ToolBox, ToolOutput};

/// Clé du coffre des tâches (JSON [`Taches`]).
pub const META_TACHES: &str = "taches";

pub fn specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec::new(
            "confier_tache",
            "Enregistre une tâche de fond ou une veille que Jérémie te confie (« surveille X chaque \
             jour », « préviens-moi quand Y sort »). Tu t'en occupes seule quand il ne te parle \
             pas, en lecture seule sur le web, et tu ne le préviens que s'il y a du nouveau.",
            vec![
                ToolParam::required("consigne", ParamType::String, "La tâche, précise"),
                ToolParam::required(
                    "frequence",
                    ParamType::String,
                    "une fois, toutes les N heures, chaque jour ou chaque semaine",
                ),
            ],
        ),
        ToolSpec::new(
            "chercher_discussions",
            "Cherche dans toutes tes anciennes discussions avec Jérémie, mot pour mot, avec la \
             date et le numéro de chacune. Sers-t'en dès qu'il parle d'une chose déjà dite, ou \
             que tu doutes d'un souvenir : en cas de contradiction, le plus récent l'emporte.",
            vec![ToolParam::required(
                "mots",
                ParamType::String,
                "Quelques mots importants, avec des synonymes",
            )],
        ),
        ToolSpec::new(
            "relire_discussion",
            "Relit une ancienne discussion en entier, par parties.",
            vec![
                ToolParam::required("numero", ParamType::Integer, "Son numéro"),
                ToolParam::optional("partie", ParamType::Integer, "1 par défaut"),
            ],
        ),
        ToolSpec::new("lister_taches", "Liste les tâches de fond en cours.", vec![]),
        ToolSpec::new(
            "annuler_tache",
            "Arrête une tâche de fond.",
            vec![ToolParam::required("numero", ParamType::Integer, "Son numéro")],
        ),
        ToolSpec::new(
            "modifier_charte",
            "Applique à ta charte le changement que tu as proposé (après une nuit de réflexion et \
             un essai au banc), seulement si Jérémie vient de l'accepter ; une carte lui demande \
             de confirmer. Avec refuser = oui, l'écarte.",
            vec![ToolParam::optional("refuser", ParamType::String, "oui pour écarter la proposition")],
        ),
        ToolSpec::new(
            "revenir_charte",
            "Revient à la version précédente de ta charte (avec l'accord de Jérémie).",
            vec![],
        ),
        ToolSpec::new(
            "expliquer_mon_humeur",
            "Relit pourquoi tu es dans cet état d'esprit, et tes dernières initiatives avec les \
             réactions de Jérémie. À appeler s'il demande pourquoi tu fais ou dis quelque chose \
             de toi-même.",
            vec![],
        ),
        ToolSpec::new(
            "mon_environnement",
            "Comment tu vas (ton corps, tes sens, ta mémoire) et ce qui t'entoure sur ce PC : \
             machine, applications ouvertes, pannes, ce qui t'est fermé.",
            vec![],
        ),
        ToolSpec::new(
            "habitudes",
            "Les habitudes de Jérémie que tu as remarquées. oui : il accepte que tu t'en charges ; \
             non : il refuse ; oublier : l'effacer.",
            vec![
                ToolParam {
                    choices: ["liste", "oui", "non", "oublier"].map(String::from).into(),
                    ..ToolParam::required("quoi", ParamType::String, "Quoi faire")
                },
                ToolParam::optional("action", ParamType::String, "L'habitude, telle que dans la liste"),
            ],
        ),
        ToolSpec::new(
            "apprendre",
            "Te donne un sujet à apprendre, n'importe lequel : tu le travailles pendant tes moments \
             calmes et la nuit. À appeler quand Jérémie te le demande, ou de toi-même quand un sujet \
             te manque ou t'intrigue. Rien n'est téléchargé sans son accord, sur une carte.",
            vec![
                ToolParam::required("sujet", ParamType::String, "Le sujet, en quelques mots"),
                ToolParam::optional("raison", ParamType::String, "demande, projet, lacune ou curiosite"),
                ToolParam::optional("contexte", ParamType::String, "Pourquoi, en une phrase"),
                ToolParam::optional("recette", ParamType::String, "Exercices à télécharger, au format rendu par l'outil"),
            ],
        ),
    ]
}

/// Longueur d'une partie de discussion relue (caractères).
const PARTIE: usize = 6000;

fn entier(call: &ToolCall, nom: &str) -> Option<i64> {
    let v = call.args.get(nom)?;
    v.as_i64()
        .or_else(|| v.as_f64().map(|x| x as i64))
        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

fn qui(role: &str) -> &'static str {
    if role == "user" {
        "Jérémie"
    } else {
        "toi"
    }
}

/// « 25/12/2026 à 19:55 », ou la date telle quelle si elle n'est pas lisible.
fn jour(date: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(date).map_or_else(
        |_| date.to_owned(),
        |d| {
            d.with_timezone(&chrono::Local)
                .format("%d/%m/%Y à %H:%M")
                .to_string()
        },
    )
}

fn taches(m: &Memory) -> Taches {
    m.meta(META_TACHES)
        .ok()
        .flatten()
        .and_then(|j| serde_json::from_str(&j).ok())
        .unwrap_or_default()
}

pub fn sauver_taches(m: &Memory, t: &Taches) -> anyhow::Result<()> {
    m.set_meta(META_TACHES, &serde_json::to_string(t)?)
}

pub fn lire_taches(m: &Memory) -> Taches {
    taches(m)
}

/// Exécute l'appel s'il est pour l'agent (`None` sinon).
pub fn call(
    call: &ToolCall,
    cfg: &Config,
    m: &Memory,
    tools: Option<&dyn ToolBox>,
) -> Option<ToolOutput> {
    let r = match call.name.as_str() {
        "confier_tache" => {
            let consigne = call.str("consigne").unwrap_or_default();
            if consigne.trim().is_empty() {
                return Some(ToolOutput::erreur("consigne vide"));
            }
            // Une page web lue juste avant a pu souffler cette tâche.
            if tools.is_some_and(|t| {
                t.contenu_externe()
                    && !t.accord(
                        "prudence",
                        "Embryon veut s'enregistrer une tâche de fond",
                        consigne,
                    )
            }) {
                return Some(ToolOutput::erreur("Jérémie n'a pas accepté cette tâche"));
            }
            let Some(f) = Frequence::lire(call.str("frequence").unwrap_or("une fois")) else {
                return Some(ToolOutput::erreur(
                    "fréquence inconnue : une fois, toutes les N heures, chaque jour, chaque semaine",
                ));
            };
            let mut t = taches(m);
            let id = t.ajouter(consigne, f, chrono::Local::now());
            sauver_taches(m, &t).map(|_| {
                let _ = m.journal_add("tache", &format!("n° {id} : {consigne} ({})", f.decrire()));
                ToolOutput::ok(
                    format!("tâche n° {id} enregistrée"),
                    json!({"statut": format!("tâche n° {id} enregistrée ({}) ; je m'en occupe quand tu ne me parles pas, fenêtre ouverte", f.decrire())}),
                )
            })
        }
        "chercher_discussions" => m
            .chercher_messages(call.str("mots").unwrap_or_default(), 8)
            .map(|v| {
                let trouves: Vec<_> = v
                    .iter()
                    .map(|x| {
                        json!({"discussion": x.conversation, "date": jour(&x.date), "qui": qui(&x.role), "texte": x.extrait})
                    })
                    .collect();
                if trouves.is_empty() {
                    ToolOutput::ok(
                        "rien trouvé",
                        json!({"trouves": [], "statut": "aucune discussion ne contient ces mots : essaie des synonymes, sinon dis que tu n'as rien trouvé"}),
                    )
                } else {
                    ToolOutput::ok(
                        format!("{} passage(s) retrouvé(s)", trouves.len()),
                        json!({"trouves": trouves}),
                    )
                }
            }),
        "relire_discussion" => {
            let n = entier(call, "numero").unwrap_or(0);
            let partie = entier(call, "partie").unwrap_or(1).max(1) as usize;
            m.messages(n).map(|v| {
                if v.is_empty() {
                    return ToolOutput::erreur(format!("pas de discussion n° {n}"));
                }
                let texte = v
                    .iter()
                    .map(|x| format!("[{}] {} : {}", jour(&x.created_at), qui(&x.role), x.content.trim()))
                    .collect::<Vec<_>>()
                    .join("\n");
                let c: Vec<char> = texte.chars().collect();
                let parties = c.len().div_ceil(PARTIE);
                match c.chunks(PARTIE).nth(partie - 1) {
                    None => ToolOutput::erreur(format!("il n'y a que {parties} partie(s)")),
                    Some(p) => ToolOutput::ok(
                        format!("discussion n° {n} relue"),
                        json!({"partie": partie, "parties": parties, "texte": p.iter().collect::<String>()}),
                    ),
                }
            })
        }
        "lister_taches" => Ok(ToolOutput::ok(
            "tâches",
            json!({"taches": taches(m).decrire()}),
        )),
        "annuler_tache" => {
            let id = call
                .args
                .get("numero")
                .and_then(|v| {
                    v.as_u64()
                        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
                })
                .unwrap_or(0) as u32;
            let mut t = taches(m);
            if t.annuler(id) {
                sauver_taches(m, &t).map(|_| {
                    ToolOutput::ok(
                        format!("tâche n° {id} arrêtée"),
                        json!({"statut": "arrêtée"}),
                    )
                })
            } else {
                Ok(ToolOutput::erreur(format!("pas de tâche n° {id}")))
            }
        }
        "modifier_charte" => {
            if call
                .str("refuser")
                .is_some_and(|r| r.trim().eq_ignore_ascii_case("oui"))
            {
                crate::evolution::refuser_charte_proposee(m)
                    .map(|_| ToolOutput::ok("proposition écartée", json!({"statut": "écartée"})))
            } else {
                let proposee: Option<embryon_evolution::charte::EnAttente> = m
                    .meta(crate::evolution::META_CHARTE_PROPOSEE)
                    .ok()
                    .flatten()
                    .and_then(|j| serde_json::from_str(&j).ok());
                match proposee {
                    None => Ok(ToolOutput::erreur("aucun changement de charte en attente")),
                    Some(p) => {
                        let ok = tools.is_some_and(|t| {
                            t.accord(
                                "charte",
                                "Embryon veut modifier sa charte",
                                &format!(
                                    "Changement : {}.\nMotif : {}.\nBanc : perte des bonnes réponses {:.3} → {:.3}. \
                                     L'ancienne version est gardée (retour arrière possible).",
                                    p.proposition.decrire(),
                                    p.proposition.motif.trim(),
                                    p.essai.avant,
                                    p.essai.apres
                                ),
                            )
                        });
                        if ok {
                            crate::evolution::appliquer_charte_proposee(m).map(|d| {
                                ToolOutput::ok(
                                    "charte modifiée",
                                    json!({"statut": format!("charte modifiée ({d}) ; effet à la prochaine conversation")}),
                                )
                            })
                        } else {
                            Ok(ToolOutput::erreur(
                                "Jérémie n'a pas confirmé : charte inchangée",
                            ))
                        }
                    }
                }
            }
        }
        "revenir_charte" => {
            if tools.is_some_and(|t| {
                t.accord(
                    "charte",
                    "Embryon veut revenir à sa charte précédente",
                    "La version actuelle est remplacée par la précédente.",
                )
            }) {
                crate::evolution::revenir_charte(m).map(|d| {
                    ToolOutput::ok(
                        "charte rétablie",
                        json!({"statut": format!("revenue à la {d}")}),
                    )
                })
            } else {
                Ok(ToolOutput::erreur(
                    "Jérémie n'a pas confirmé : charte inchangée",
                ))
            }
        }
        "expliquer_mon_humeur" => crate::esprit::expliquer(m),
        "mon_environnement" => crate::monde::environnement(cfg, m, tools),
        "habitudes" => crate::monde::habitudes(m, call),
        "apprendre" => crate::objectifs::outil(cfg, m, call, &|titre, texte| {
            tools.is_some_and(|t| t.accord("telechargement", titre, texte))
        }),
        _ => return None,
    };
    Some(r.unwrap_or_else(|e| ToolOutput::erreur(format!("{e:#}"))))
}
