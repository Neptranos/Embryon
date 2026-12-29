//! Sa conscience d'elle-même et du PC où elle vit, et les habitudes de Jérémie
//! (`embryon-esprit`), branchées sur l'agent.

use anyhow::{bail, Result};
use embryon_core::Config;
use embryon_esprit::conscience::{Droits, Monde};
use embryon_esprit::habitudes::Suggestion;
use embryon_llm::ToolCall;
use embryon_memory::Memory;
use serde_json::json;

use crate::outils::{Sante, ToolBox, ToolOutput};

/// La partie d'elle ou du PC dont cet outil dit l'état. Les autres outils échouent surtout par
/// de mauvais arguments, qui ne disent rien d'une panne.
fn organe(outil: &str) -> Option<&'static str> {
    Some(match outil {
        "chercher_web" | "ouvrir_page" | "voir_page" | "cliquer" => "navigateur",
        "regarder_ecran" => "regard",
        "regarder_camera" => "yeux",
        "applications" | "lire_application" | "agir_application" => "applications",
        _ => return None,
    })
}

/// Un outil vient de finir : retient ce qui marche, ce qui est lent et ce qui est en panne.
pub fn noter(mem: &Memory, call: &ToolCall, out: &ToolOutput, duree: std::time::Duration) {
    let Some(organe) = organe(&call.name) else {
        return;
    };
    let erreur = (!out.ok).then_some(out.resume.as_str());
    // Un refus ou un interrupteur coupé est un choix de Jérémie, pas une panne.
    if erreur.is_some_and(|e| e.contains("accept") || e.contains("coupé")) {
        return;
    }
    let mut c = embryon_esprit::conscience(mem);
    c.appel(
        organe,
        out.ok,
        duree.as_millis() as u64,
        erreur,
        embryon_esprit::maintenant(),
    );
    if let Err(e) = embryon_esprit::sauver_conscience(mem, &c) {
        tracing::warn!("conscience non enregistrée : {e:#}");
    }
}

/// Outil `mon_environnement` : elle, et ce qui l'entoure.
pub fn environnement(
    cfg: &Config,
    mem: &Memory,
    tools: Option<&dyn ToolBox>,
) -> Result<ToolOutput> {
    let mut c = embryon_esprit::conscience(mem);
    c.droits(Droits {
        permis: Vec::new(),
        fermes: tools
            .map(|t| t.coupes())
            .unwrap_or_default()
            .into_iter()
            .map(|q| (q, "coupé par Jérémie, en haut de la fenêtre".to_owned()))
            .collect(),
    });
    // Relevé pour cette réponse seulement : rien n'est enregistré, donc rien n'est annoncé.
    let quand = embryon_esprit::maintenant();
    for organe in ["memoire", "cerveau"] {
        if !c.organes.contains_key(organe) {
            c.poser(organe, Sante::Bonne, "", quand);
        }
    }
    for (organe, sante, detail) in tools.map(|t| t.etats()).unwrap_or_default() {
        c.poser(organe, sante, &detail, quand);
    }
    let rapport = c.rapport(&Monde {
        machine: embryon_esprit::machine(&cfg.home),
        ouvert: tools.map(|t| t.applications_ouvertes()).unwrap_or_default(),
        projets: Vec::new(),
        limites: Vec::new(),
    });
    Ok(ToolOutput::ok(
        "je me repère",
        json!({ "environnement": rapport }),
    ))
}

/// Outil `habitudes` : liste, oui, non, oublier.
pub fn habitudes(mem: &Memory, call: &ToolCall) -> Result<ToolOutput> {
    let mut r = embryon_esprit::routines(mem);
    let action = call.str("action").unwrap_or_default().trim().to_owned();
    match call.str("quoi").unwrap_or("liste") {
        "liste" => {}
        _ if action.is_empty() => {
            bail!("action vide : reprends-la telle qu'elle est dans la liste")
        }
        _ if !r.habitudes.iter().any(|h| h.action == action) => {
            bail!("habitude inconnue : « {action} »")
        }
        "oui" => r.repondre(&action, true),
        "non" => r.repondre(&action, false),
        "oublier" => r.effacer(&action),
        autre => bail!("« {autre} » : attendu liste, oui, non ou oublier"),
    }
    embryon_esprit::sauver_routines(mem, &r)?;
    Ok(ToolOutput::ok(
        "habitudes relues",
        json!({ "habitudes": r.liste() }),
    ))
}

/// Ce qu'il faut lui glisser avec un message : ce qui a changé chez elle, puis une habitude à
/// proposer. Rend aussi vrai s'il faut l'outil `habitudes` pour noter la réponse.
pub fn note_a_dire(mem: &Memory) -> (Option<String>, bool) {
    let mut notes = Vec::new();
    let mut c = embryon_esprit::conscience(mem);
    if let Some(a) = c.alerte() {
        let _ = embryon_esprit::sauver_conscience(mem, &c);
        notes.push(a);
    }
    let mut r = embryon_esprit::routines(mem);
    let proposition = r
        .prevoir(embryon_esprit::maintenant())
        .into_iter()
        .find_map(|s| match s {
            Suggestion::Proposer { action, pourquoi } => Some((action, pourquoi)),
            Suggestion::Agir { .. } => None,
        });
    let propose = proposition.is_some();
    if let Some((action, pourquoi)) = proposition {
        r.propose(&action);
        let _ = embryon_esprit::sauver_routines(mem, &r);
        notes.push(format!(
            "Tu as remarqué une habitude de Jérémie : {pourquoi}. Après ta réponse, propose-lui en \
             une phrase de t'en charger, puis note sa réponse avec habitudes (action = {action})."
        ));
    }
    let note = (!notes.is_empty())
        .then(|| format!("\n\n[Note pour toi, pas de Jérémie : {}]", notes.join(" ")));
    (note, propose)
}

/// Suit les applications que Jérémie ouvre, pour connaître ses habitudes.
#[derive(Default)]
pub struct Suivi {
    /// Applications ouvertes au dernier relevé ; vide avant le premier.
    ouvertes: Option<Vec<String>>,
    /// Ce qu'elle a déjà fait d'elle-même (jour, action) : jamais deux fois le même jour.
    faites: Vec<(chrono::NaiveDate, String)>,
}

impl Suivi {
    /// Un relevé, environ une fois par minute quand personne ne parle. Rend l'application à
    /// ouvrir, avec pourquoi, si Jérémie a accepté cette habitude.
    pub fn relever(
        &mut self,
        mem: &Memory,
        tools: &dyn ToolBox,
    ) -> Result<Option<(String, String)>> {
        let ouvertes = tools.applications_ouvertes();
        let t = embryon_esprit::maintenant();
        let mut r = embryon_esprit::routines(mem);
        let avant = self.ouvertes.replace(ouvertes.clone());
        match avant {
            // Ce qui était déjà ouvert n'est pas un geste de Jérémie.
            None => {
                r.demarre(t);
            }
            Some(a) => {
                let neuves: Vec<&String> = ouvertes.iter().filter(|o| !a.contains(o)).collect();
                for n in &neuves {
                    r.action(&format!("application:{n}"), t);
                }
            }
        }
        embryon_esprit::sauver_routines(mem, &r)?;
        let jour = t.date_naive();
        for s in r.prevoir(t) {
            let Suggestion::Agir { action, pourquoi } = s else {
                continue;
            };
            let Some(nom) = action.strip_prefix("application:") else {
                continue;
            };
            let fait = (jour, action.clone());
            if ouvertes.iter().any(|o| o == nom) || self.faites.contains(&fait) {
                continue;
            }
            self.faites.push(fait);
            return Ok(Some((nom.to_owned(), pourquoi)));
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    struct Pc(Vec<String>);

    impl ToolBox for Pc {
        fn specs(&self) -> Vec<embryon_llm::ToolSpec> {
            Vec::new()
        }
        fn consignes(&self) -> String {
            String::new()
        }
        fn call(&mut self, _: &ToolCall) -> ToolOutput {
            ToolOutput::erreur("rien")
        }
        fn applications_ouvertes(&self) -> Vec<String> {
            self.0.clone()
        }
        fn coupes(&self) -> Vec<String> {
            vec!["caméra".into()]
        }
        fn etats(&self) -> Vec<(&'static str, Sante, String)> {
            vec![("corps", Sante::Bonne, "rangé, on ne me voit pas".into())]
        }
    }

    fn coffre() -> (tempfile::TempDir, Memory) {
        let dir = tempfile::tempdir().unwrap();
        let (v, _) = embryon_memory::Vault::create(
            dir.path(),
            "mot de passe test",
            embryon_memory::KdfParams::insecure_for_tests(),
        )
        .unwrap();
        let m = Memory::open(&v).unwrap();
        (dir, m)
    }

    fn appel(nom: &str, args: serde_json::Value) -> ToolCall {
        ToolCall {
            name: nom.into(),
            args: serde_json::from_value(args).unwrap(),
        }
    }

    #[test]
    fn une_panne_se_dit_une_fois_et_un_refus_n_en_est_pas_une() {
        let (_d, m) = coffre();
        let c = appel("chercher_web", json!({}));
        let duree = Duration::from_secs(1);
        noter(
            &m,
            &c,
            &ToolOutput::erreur("Jérémie n'a pas accepté"),
            duree,
        );
        noter(
            &m,
            &c,
            &ToolOutput::erreur("Jérémie n'a pas accepté"),
            duree,
        );
        assert!(note_a_dire(&m).0.is_none());
        noter(&m, &c, &ToolOutput::erreur("page vide"), duree);
        noter(&m, &c, &ToolOutput::erreur("page vide"), duree);
        assert!(note_a_dire(&m).0.unwrap().contains("en panne"));
        assert!(note_a_dire(&m).0.is_none());
        let pc = Pc(vec!["TIDAL".into()]);
        let r = environnement(&Config::default(), &m, Some(&pc)).unwrap();
        let texte = r.response.to_string();
        assert!(
            texte.contains("TIDAL") && texte.contains("caméra"),
            "{texte}"
        );
    }

    /// Trois matins de suite : proposée une fois, puis faite seule après son oui, une fois par jour.
    #[test]
    fn une_habitude_est_proposee_puis_faite_seule() {
        let (_d, m) = coffre();
        let mut r = embryon_esprit::routines(&m);
        for jours in (1..=4).rev() {
            let t = embryon_esprit::maintenant() - chrono::Duration::days(jours);
            r.demarre(t);
            r.action("application:TIDAL", t + chrono::Duration::minutes(1));
        }
        embryon_esprit::sauver_routines(&m, &r).unwrap();
        let mut suivi = Suivi::default();
        let pc = Pc(vec!["explorer".into()]);
        assert!(suivi.relever(&m, &pc).unwrap().is_none());
        let (note, outil) = note_a_dire(&m);
        assert!(outil && note.unwrap().contains("application:TIDAL"));
        assert!(!note_a_dire(&m).1);
        habitudes(
            &m,
            &appel(
                "habitudes",
                json!({"quoi": "oui", "action": "application:TIDAL"}),
            ),
        )
        .unwrap();
        assert_eq!(suivi.relever(&m, &pc).unwrap().unwrap().0, "TIDAL");
        assert!(suivi.relever(&m, &pc).unwrap().is_none());
    }

    #[test]
    fn son_corps_est_releve_sans_rien_annoncer() {
        let (_dir, mem) = coffre();
        let out = environnement(&Config::default(), &mem, Some(&Pc(Vec::new()))).unwrap();
        let texte = out.response["environnement"].as_str().unwrap();
        assert!(texte.contains("rangé, on ne me voit pas"), "{texte}");
        assert!(texte.contains("ma mémoire va bien"), "{texte}");
        assert!(
            note_a_dire(&mem).0.is_none(),
            "un relevé n'est pas une nouvelle"
        );
    }
}
