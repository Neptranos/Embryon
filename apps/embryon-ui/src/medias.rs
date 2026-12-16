//! Comprendre une vidéo ou un fichier audio joint : images clés regardées par Gemma,
//! paroles transcrites (Parakeet, hors ligne) et sons reconnus (CED), avec l'instant
//! de chaque élément.

use std::sync::{Mutex, OnceLock};

use anyhow::{anyhow, Result};
use embryon_llm::{ParamType, ToolCall, ToolParam, ToolSpec};
use embryon_medias::video::{self, horodatage, FREQUENCE};
use embryon_runtime::outils::ToolOutput;
use embryon_voice::Transcriber;
use serde_json::json;

use crate::outils::Outils;

/// Durée des tranches transcrites (s) : Parakeet est le plus juste sur des extraits courts.
const TRANCHE_PAROLE_S: usize = 25;
/// Durée des tranches où les sons sont reconnus (s).
const TRANCHE_SONS_S: usize = 10;

pub fn spec() -> ToolSpec {
    ToolSpec::new(
        "comprendre_media",
        "Regarde et écoute la vidéo ou le fichier audio que Jérémie a joint : renvoie des \
         images clés réparties sur toute la durée, la transcription des paroles et les sons \
         reconnus (musique, bruits…), avec leurs instants. Pour résumer, décrire ou répondre \
         à une question sur ce média.",
        vec![ToolParam::optional(
            "images",
            ParamType::Integer,
            "Nombre d'images clés (1 à 8, 6 par défaut)",
        )],
    )
}

fn transcripteur(cfg: &embryon_voice::VoiceConfig) -> Result<&'static Mutex<Transcriber>> {
    static T: OnceLock<std::result::Result<Mutex<Transcriber>, String>> = OnceLock::new();
    T.get_or_init(|| {
        Transcriber::load(cfg)
            .map(Mutex::new)
            .map_err(|e| format!("{e:#}"))
    })
    .as_ref()
    .map_err(|e| anyhow!("reconnaissance de la parole indisponible : {e}"))
}

impl Outils {
    pub fn comprendre_media(&mut self, call: &ToolCall) -> Result<ToolOutput> {
        let (octets, ext) = self.pieces.lock().unwrap().video.clone().ok_or_else(|| {
            anyhow!(
                "aucune vidéo ni aucun son joint : demande à Jérémie de le glisser dans la fenêtre"
            )
        })?;
        let n = call.int("images").unwrap_or(6).clamp(1, 8) as usize;
        let a = video::analyser(&octets, &ext, n, 768)?;

        // Paroles, par tranches horodatées.
        let mut paroles = Vec::new();
        let mut note_parole = None;
        if !a.son.is_empty() {
            match transcripteur(&self.voix_cfg) {
                Ok(t) => {
                    let t = t.lock().unwrap();
                    for (i, tranche) in a
                        .son
                        .chunks(TRANCHE_PAROLE_S * FREQUENCE as usize)
                        .enumerate()
                    {
                        let texte = t.transcribe(tranche);
                        if !texte.trim().is_empty() {
                            paroles.push(format!(
                                "[{}] {}",
                                horodatage((i * TRANCHE_PAROLE_S) as f64),
                                texte.trim()
                            ));
                        }
                    }
                }
                Err(e) => note_parole = Some(e.to_string()),
            }
        }

        // Sons reconnus, par tranches (les plus nets seulement).
        let mut sons = Vec::new();
        if !a.son.is_empty() {
            let dossier = crate::sons::dossier(&self.home);
            for (i, tranche) in a
                .son
                .chunks(TRANCHE_SONS_S * FREQUENCE as usize)
                .enumerate()
            {
                if tranche.len() < FREQUENCE as usize {
                    continue;
                }
                match crate::sons::etiqueter(&dossier, tranche) {
                    Ok(e) => {
                        let nets: Vec<String> = e
                            .iter()
                            .filter(|(_, p)| *p >= 0.3)
                            .take(3)
                            .map(|(n, p)| format!("{n} {:.0} %", p * 100.0))
                            .collect();
                        if !nets.is_empty() {
                            sons.push(format!(
                                "[{}] {}",
                                horodatage((i * TRANCHE_SONS_S) as f64),
                                nets.join(", ")
                            ));
                        }
                    }
                    Err(_) => break, // modèle absent : on s'en passe
                }
                if sons.len() >= 120 {
                    break;
                }
            }
        }

        let instants: Vec<String> = a.images.iter().map(|(t, _)| horodatage(*t)).collect();
        let images: Vec<Vec<u8>> = a.images.into_iter().map(|(_, j)| j).collect();
        let resume = format!(
            "{} de {} : {} image(s), {} passage(s) de parole",
            if images.is_empty() { "son" } else { "vidéo" },
            horodatage(a.duree),
            images.len(),
            paroles.len()
        );
        let mut r = json!({
            "duree": horodatage(a.duree),
            "images_cles_aux_instants": instants,
            "paroles": if paroles.is_empty() { "aucune parole reconnue".to_string() } else { crate::outils::tronquer(&paroles.join("\n")) },
            "sons": if sons.is_empty() { "rien de net".to_string() } else { crate::outils::tronquer(&sons.join("\n")) },
            "note": "Les images clés sont jointes dans l'ordre. Les noms de sons sont des catégories AudioSet en anglais : traduis-les.",
        });
        if a.duree > video::MAX_AUDIO_S {
            r["limite"] = json!(format!(
                "seules les {} premières minutes du son ont été analysées",
                video::MAX_AUDIO_S as u32 / 60
            ));
        }
        if let Some(n) = note_parole {
            r["parole_indisponible"] = json!(n);
        }
        let mut sortie = ToolOutput::ok(resume, r);
        sortie.images = images;
        Ok(sortie)
    }
}
