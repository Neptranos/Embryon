//! Outils d'Embryon pour agir sur les appareils, par le courtier matériel.
//!
//! Règle voulue par Jérémie : Embryon voit tout, mais n'agit qu'à sa demande et sans
//! jamais rien casser. Ici :
//! - le premier accès à un appareil (hôte du réseau local, port série, clé USB) demande
//!   une autorisation valable jusqu'à la fermeture d'Embryon ;
//! - chaque action qui change quelque chose (requête autre que lecture, envoi sur un
//!   port série, rangement ou annulation sur une clé) demande une confirmation, avec le
//!   détail de ce qui sera fait ;
//! - sur une clé, rien n'est supprimé ni écrasé, et le dernier rangement s'annule.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use embryon_llm::{ParamType, ToolCall, ToolParam, ToolSpec};
use embryon_perception::courtier::{self, Deplacement, Dossier, Volume};
use embryon_perception::Capteur;
use embryon_runtime::outils::ToolOutput;
use serde_json::json;

use crate::outils::Outils;

/// Délai de réponse aux demandes d'autorisation et de confirmation.
const DELAI: Duration = Duration::from_secs(300);

/// État partagé des appareils pour la session : autorisations données et journal
/// du dernier rangement de chaque clé.
#[derive(Default)]
pub struct EtatAppareils {
    autorises: HashSet<String>,
    derniers_rangements: HashMap<String, PathBuf>,
}

fn etat() -> &'static Mutex<EtatAppareils> {
    static E: OnceLock<Mutex<EtatAppareils>> = OnceLock::new();
    E.get_or_init(Default::default)
}

fn p(name: &str, kind: ParamType, desc: &str, requis: bool) -> ToolParam {
    if requis {
        ToolParam::required(name, kind, desc)
    } else {
        ToolParam::optional(name, kind, desc)
    }
}

pub fn specs() -> Vec<ToolSpec> {
    use ParamType::{Integer, String as Txt};
    vec![
        ToolSpec::new(
            "appareil_http",
            "Envoie une requête HTTP à un appareil du réseau local (domotique, Home Assistant, \
             imprimante, enceinte…). Adresses http:// privées seulement (jamais Internet). \
             GET lit ; les autres méthodes agissent et demandent une confirmation à Jérémie.",
            vec![
                p("adresse", Txt, "Par exemple http://192.168.1.30/api/etat ou http://homeassistant.local:8123/api/states", true),
                p("methode", Txt, "GET (par défaut), POST, PUT, PATCH, DELETE ou HEAD", false),
                p("corps", Txt, "Corps de la requête (souvent du JSON)", false),
                p("entetes", Txt, "En-têtes, un par ligne : « Nom: valeur »", false),
            ],
        ),
        ToolSpec::new(
            "appareil_serie",
            "Échange avec un appareil branché sur un port série (Arduino, ESP32, modem…) : \
             envoie un texte puis renvoie ce que l'appareil répond. Tout envoi demande une \
             confirmation à Jérémie ; un envoi vide ne fait qu'écouter.",
            vec![
                p("port", Txt, "Par exemple COM3", true),
                p("debit", Integer, "Vitesse en bauds (115200 par défaut)", false),
                p("envoyer", Txt, "Texte à envoyer (\\n pour un retour à la ligne)", false),
                p("attente_ms", Integer, "Durée d'écoute de la réponse (1000 par défaut, 30000 max)", false),
            ],
        ),
        ToolSpec::new(
            "cles_usb",
            "Liste les clés USB et disques amovibles branchés (lettre, nom, place).",
            vec![],
        ),
        ToolSpec::new(
            "cle_lister",
            "Liste les fichiers d'une clé USB (avec l'accord de Jérémie la première fois).",
            vec![
                p("cle", Txt, "Lettre de la clé, par exemple E:", true),
                p("dossier", Txt, "Dossier de la clé (racine par défaut)", false),
                p("profondeur", Integer, "Niveaux de sous-dossiers (1 à 5, 2 par défaut)", false),
            ],
        ),
        ToolSpec::new(
            "cle_lire",
            "Lit un fichier texte d'une clé USB (64 Ko au plus).",
            vec![p("cle", Txt, "Lettre de la clé", true), p("fichier", Txt, "Chemin dans la clé", true)],
        ),
        ToolSpec::new(
            "cle_ranger",
            "Range une clé USB en déplaçant ou renommant des fichiers et dossiers. Le plan est \
             vérifié (rien n'est écrasé ni supprimé), montré à Jérémie, et appliqué seulement \
             s'il confirme. Il s'annule ensuite avec cle_annuler.",
            vec![
                p("cle", Txt, "Lettre de la clé", true),
                p(
                    "plan",
                    Txt,
                    "Liste JSON des déplacements : [{\"de\":\"DCIM/IMG_1.jpg\",\"vers\":\"Photos/2026/IMG_1.jpg\"}, …]",
                    true,
                ),
            ],
        ),
        ToolSpec::new(
            "cle_annuler",
            "Annule le dernier rangement fait sur une clé USB pendant cette session.",
            vec![p("cle", Txt, "Lettre de la clé", true)],
        ),
    ]
}

pub const CONSIGNES: &str = "Appareils : tu vois les appareils (decouvrir_appareils, \
     lister_accessoires) mais tu n'agis sur eux qu'à la demande de Jérémie, par les outils \
     appareil_http, appareil_serie et cle_*. Lis avant d'agir, écris si besoin du Python dans \
     le bac à sable pour préparer un plan ou décoder une réponse, et ne touche jamais à un \
     appareil sans raison liée à sa demande.";

fn cle_normale(c: &str) -> Result<String> {
    let l = c
        .trim()
        .chars()
        .next()
        .ok_or_else(|| anyhow!("lettre de clé manquante"))?;
    if !l.is_ascii_alphabetic() {
        bail!("« {c} » n'est pas une lettre de lecteur");
    }
    Ok(format!("{}:", l.to_ascii_uppercase()))
}

fn ligne_volume(v: &Volume) -> String {
    let go = |o: u64| o as f64 / 1e9;
    format!(
        "{} « {} » : {:.1} Go libres sur {:.1} Go",
        v.racine.display(),
        v.nom,
        go(v.libre),
        go(v.total)
    )
}

impl Outils {
    /// Autorisation d'accès à un appareil, demandée une fois par session.
    fn autoriser(&self, id: &str, titre: &str, detail: &str) -> Result<()> {
        if etat().lock().expect("appareils").autorises.contains(id) {
            return Ok(());
        }
        let ok = self.approbations.demander(
            "appareil",
            titre,
            &format!("{detail}\nAccepter vaut jusqu'à la fermeture d'Embryon."),
            DELAI,
        );
        if !ok {
            bail!("Jérémie n'a pas autorisé l'accès à cet appareil");
        }
        etat()
            .lock()
            .expect("appareils")
            .autorises
            .insert(id.to_string());
        Ok(())
    }

    /// Confirmation d'une action qui change quelque chose.
    fn confirmer(&self, titre: &str, detail: &str) -> Result<()> {
        if !self.approbations.demander("action", titre, detail, DELAI) {
            bail!("Jérémie n'a pas confirmé : rien n'a été fait");
        }
        Ok(())
    }

    fn cle(&self, call: &ToolCall) -> Result<(String, Dossier, Volume)> {
        let lettre = cle_normale(call.str("cle").unwrap_or_default())?;
        let v = courtier::volumes_amovibles()
            .into_iter()
            .find(|v| {
                v.racine
                    .to_string_lossy()
                    .to_ascii_uppercase()
                    .starts_with(&lettre)
            })
            .ok_or_else(|| anyhow!("aucune clé USB en {lettre}"))?;
        self.autoriser(
            &format!("cle:{lettre}:{}", v.nom),
            &format!("Embryon veut ouvrir la clé {lettre} « {} »", v.nom),
            "Elle pourra lister et lire ses fichiers. Tout rangement te sera montré avant.",
        )?;
        Ok((lettre, Dossier::new(&v.racine)?, v))
    }

    /// Outils des appareils ; `None` si `call` n'en est pas un.
    pub fn appareil(&mut self, call: &ToolCall) -> Option<Result<ToolOutput>> {
        let r = match call.name.as_str() {
            "appareil_http" => self.http(call),
            "appareil_serie" => self.serie(call),
            "cles_usb" => {
                let _u = match self.capteur(Capteur::Accessoires, "voir les clés USB branchées") {
                    Ok(u) => u,
                    Err(e) => return Some(Err(e)),
                };
                let v = courtier::volumes_amovibles();
                let lignes: Vec<String> = v.iter().map(ligne_volume).collect();
                Ok(ToolOutput::ok(
                    format!("{} clé(s)", v.len()),
                    json!({"cles": if lignes.is_empty() { "aucune clé USB branchée".into() } else { lignes.join("\n") }}),
                ))
            }
            "cle_lister" => (|| {
                let (lettre, d, _) = self.cle(call)?;
                let prof = call.int("profondeur").unwrap_or(2).clamp(1, 5) as usize;
                let l = d.lister(call.str("dossier").unwrap_or(""), prof, 800)?;
                let lignes: Vec<String> = l
                    .iter()
                    .map(|e| {
                        if e.dossier {
                            format!("{}/", e.chemin)
                        } else {
                            format!("{} ({} o)", e.chemin, e.taille)
                        }
                    })
                    .collect();
                Ok(ToolOutput::ok(
                    format!("{} élément(s) sur {lettre}", l.len()),
                    json!({"fichiers": crate::outils::tronquer(&lignes.join("\n"))}),
                ))
            })(),
            "cle_lire" => (|| {
                let (_, d, _) = self.cle(call)?;
                let f = call.str("fichier").unwrap_or_default();
                let o = d.lire(f, 64 * 1024)?;
                Ok(ToolOutput::ok(
                    format!("« {f} » lu"),
                    json!({"contenu": crate::outils::tronquer(&String::from_utf8_lossy(&o))}),
                ))
            })(),
            "cle_ranger" => self.ranger(call),
            "cle_annuler" => (|| {
                let (lettre, d, _) = self.cle(call)?;
                let journal = etat()
                    .lock()
                    .expect("appareils")
                    .derniers_rangements
                    .get(&lettre)
                    .cloned()
                    .ok_or_else(|| anyhow!("aucun rangement à annuler sur {lettre}"))?;
                self.confirmer(
                    &format!("Annuler le dernier rangement de la clé {lettre} ?"),
                    "Les fichiers reviennent à leur place d'origine (rien n'est écrasé).",
                )?;
                let n = d.annuler(&journal)?;
                etat()
                    .lock()
                    .expect("appareils")
                    .derniers_rangements
                    .remove(&lettre);
                Ok(ToolOutput::ok(
                    format!("{n} déplacement(s) défait(s)"),
                    json!({"defaits": n}),
                ))
            })(),
            _ => return None,
        };
        Some(r)
    }

    fn http(&mut self, call: &ToolCall) -> Result<ToolOutput> {
        let url = call.str("adresse").unwrap_or_default();
        let methode = call
            .str("methode")
            .unwrap_or("GET")
            .trim()
            .to_ascii_uppercase();
        let corps = call.str("corps").filter(|c| !c.is_empty());
        let entetes: Vec<(String, String)> = call
            .str("entetes")
            .unwrap_or("")
            .lines()
            .filter_map(|l| l.split_once(':'))
            .map(|(n, v)| (n.trim().to_string(), v.trim().to_string()))
            .collect();
        let (hote, port, _) = courtier::decouper_url(url)?;
        let _u = self.capteur(Capteur::Accessoires, "utiliser un appareil du réseau local")?;
        self.autoriser(
            &format!("http:{hote}:{port}"),
            &format!("Embryon veut parler à l'appareil {hote}:{port} (réseau local)"),
            "Elle pourra lire son état. Toute action sur lui te sera demandée à chaque fois.",
        )?;
        if !matches!(methode.as_str(), "GET" | "HEAD") {
            let apercu: String = corps.unwrap_or("").chars().take(600).collect();
            self.confirmer(
                &format!("Embryon veut agir sur {hote} : {methode}"),
                &format!("{methode} {url}\n{apercu}"),
            )?;
        }
        let r = courtier::http_local(&methode, url, &entetes, corps, Duration::from_secs(10))?;
        let type_ = r
            .entetes
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case("content-type"))
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        Ok(ToolOutput::ok(
            format!("{methode} {url} → {}", r.statut),
            json!({"statut": r.statut, "type": type_, "corps": crate::outils::tronquer(&r.corps)}),
        ))
    }

    fn serie(&mut self, call: &ToolCall) -> Result<ToolOutput> {
        let port = call.str("port").unwrap_or_default().trim().to_string();
        if port.is_empty() {
            bail!("port manquant");
        }
        let debit = call.int("debit").unwrap_or(115_200).clamp(300, 4_000_000) as u32;
        let envoi = call
            .str("envoyer")
            .unwrap_or("")
            .replace("\\n", "\n")
            .replace("\\r", "\r");
        let attente =
            Duration::from_millis(call.int("attente_ms").unwrap_or(1000).clamp(0, 30_000) as u64);
        let _u = self.capteur(Capteur::Accessoires, "utiliser un appareil série")?;
        self.autoriser(
            &format!("serie:{port}"),
            &format!("Embryon veut ouvrir le port série {port}"),
            "Elle pourra écouter l'appareil. Tout envoi te sera demandé à chaque fois.",
        )?;
        if !envoi.is_empty() {
            let apercu: String = envoi.chars().take(400).collect();
            self.confirmer(
                &format!("Embryon veut envoyer un message sur {port}"),
                &format!("À {debit} bauds :\n{apercu}"),
            )?;
        }
        let recu = courtier::serie_echange(&port, debit, envoi.as_bytes(), attente)?;
        Ok(ToolOutput::ok(
            format!("{} octet(s) reçu(s) de {port}", recu.len()),
            json!({"reponse": crate::outils::tronquer(&String::from_utf8_lossy(&recu))}),
        ))
    }

    fn ranger(&mut self, call: &ToolCall) -> Result<ToolOutput> {
        let plan: Vec<Deplacement> = serde_json::from_str(call.str("plan").unwrap_or("[]"))
            .map_err(|e| anyhow!("plan illisible ({e}) : attendu [{{\"de\":…,\"vers\":…}}]"))?;
        let (lettre, d, v) = self.cle(call)?;
        d.verifier(&plan)?;
        let mut apercu: Vec<String> = plan
            .iter()
            .take(25)
            .map(|m| format!("{} → {}", m.de, m.vers))
            .collect();
        if plan.len() > 25 {
            apercu.push(format!("… et {} autre(s)", plan.len() - 25));
        }
        self.confirmer(
            &format!(
                "Ranger la clé {lettre} « {} » : {} déplacement(s) ?",
                v.nom,
                plan.len()
            ),
            &format!(
                "Rien n'est supprimé ni écrasé, et tout s'annule ensuite.\n{}",
                apercu.join("\n")
            ),
        )?;
        let dossier = self.home.join("journaux-cles");
        std::fs::create_dir_all(&dossier)?;
        let journal = dossier.join(format!(
            "{}-{}.json",
            lettre.trim_end_matches(':'),
            chrono::Local::now().format("%Y%m%d-%H%M%S")
        ));
        let resultat = d.appliquer(&plan, &journal);
        if journal.exists() {
            etat()
                .lock()
                .expect("appareils")
                .derniers_rangements
                .insert(lettre.clone(), journal);
        }
        let n = resultat?;
        Ok(ToolOutput::ok(
            format!("{n} déplacement(s) faits sur {lettre}"),
            json!({"faits": n, "annulable": true}),
        ))
    }
}
