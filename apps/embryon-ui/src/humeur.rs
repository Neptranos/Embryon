//! Indices sur l'humeur de Jérémie, d'après ce qui est disponible.
//!
//! Voulu par Jérémie (2026-12-16) : Embryon s'adapte à ce qu'elle a. Sur PC il écrit
//! surtout (pas de caméra) : l'écrit est une source à part entière, y compris sa frappe
//! en direct dans le champ de saisie de la fenêtre (pauses, effacements, passages
//! reformulés). Au téléphone il parle : le ton de sa voix compte. Le visage ne sert
//! que si la caméra est allumée (Gemma le voit alors sur l'image jointe).
//!
//! Choix de Jérémie : pas de modèle d'« émotion » ; chaque mesure est comparée à ses
//! propres habitudes (moyennes glissantes gardées chiffrées dans le coffre, jamais
//! le contenu des messages) et seuls les écarts nets sont signalés à Gemma, comme
//! des indices à interpréter avec prudence.

use std::sync::Mutex;
use std::time::Instant;

use embryon_runtime::agent::{AgentHandle, Event, Request};
use embryon_voice::prosodie::Prosodie;
use serde::{Deserialize, Serialize};

/// Clé des habitudes dans le coffre.
pub const CLE: &str = "habitudes_humeur";
/// Mesures avant de juger un écart (il faut d'abord connaître ses habitudes).
const MIN_MESURES: u32 = 8;
/// Écart (en écarts-types) à partir duquel une mesure est signalée.
const SEUIL: f32 = 1.6;

/// Frappe d'un message dans le champ de saisie (mesurée par la page).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Frappe {
    /// Du premier caractère tapé à l'envoi (ms).
    pub duree_ms: u64,
    /// Caractères tapés (effacés compris).
    pub tapes: u32,
    /// Pauses de plus de 2 s pendant la frappe.
    pub pauses: u32,
    /// Plus longue pause (ms).
    pub plus_longue_pause_ms: u64,
    /// Caractères effacés.
    pub effaces: u32,
    /// Passages tapés puis effacés (reformulations, idées abandonnées).
    pub fragments: Vec<String>,
}

/// Moyenne et variance glissantes d'une mesure.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
struct Moyenne {
    n: u32,
    m: f32,
    v: f32,
}

impl Moyenne {
    fn ajouter(&mut self, x: f32) {
        if !x.is_finite() {
            return;
        }
        self.n = self.n.saturating_add(1);
        let a = (1.0 / self.n as f32).max(0.05);
        let d = x - self.m;
        self.m += a * d;
        self.v = (1.0 - a) * (self.v + a * d * d);
    }

    /// Écart à l'habitude, en écarts-types (None tant que l'habitude n'est pas connue).
    fn ecart(&self, x: f32, plancher: f32) -> Option<f32> {
        (self.n >= MIN_MESURES && x.is_finite()).then(|| (x - self.m) / self.v.sqrt().max(plancher))
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Habitudes {
    mots: Moyenne,
    exclamations: Moyenne,
    emojis: Moyenne,
    majuscules: Moyenne,
    vitesse: Moyenne,
    hesitation: Moyenne,
    effacement: Moyenne,
    delai: Moyenne,
    hauteur: Moyenne,
    variation: Moyenne,
    volume: Moyenne,
    debit: Moyenne,
}

/// Compare `x` à l'habitude `h`, l'ajoute, et décrit l'écart s'il est net.
fn comparer(
    h: &mut Moyenne,
    x: f32,
    plancher: f32,
    plus: &str,
    moins: &str,
    out: &mut Vec<String>,
) {
    if let Some(z) = h.ecart(x, plancher) {
        let d = if z >= SEUIL {
            plus
        } else if z <= -SEUIL {
            moins
        } else {
            ""
        };
        if !d.is_empty() {
            out.push(d.to_string());
        }
    }
    h.ajouter(x);
}

fn est_emoji(c: char) -> bool {
    matches!(c as u32, 0x1F300..=0x1FAFF | 0x2600..=0x27BF)
}

pub struct Humeur {
    habitudes: Mutex<Habitudes>,
    /// Fin de la dernière réponse d'Embryon (pour le temps de réaction).
    derniere_reponse: Mutex<Option<Instant>>,
    /// Ton de la phrase dite qui précède la demande vocale.
    ton: Mutex<Option<Prosodie>>,
    agent: Mutex<Option<AgentHandle>>,
}

impl Humeur {
    pub fn new() -> Self {
        Self {
            habitudes: Mutex::new(Habitudes::default()),
            derniere_reponse: Mutex::new(None),
            ton: Mutex::new(None),
            agent: Mutex::new(None),
        }
    }

    pub fn set_agent(&self, a: AgentHandle) {
        *self.agent.lock().unwrap() = Some(a);
    }

    /// Suit les événements de l'agent : charge les habitudes après le déverrouillage,
    /// note la fin des réponses. Renvoie `false` pour un événement à ne pas montrer.
    pub fn evenement_agent(&self, ev: &Event) -> bool {
        match ev {
            Event::Ready { .. } => {
                if let Some(a) = self.agent.lock().unwrap().as_ref() {
                    a.send(Request::Meta { key: CLE.into() });
                }
            }
            Event::Meta { key, value } if key == CLE => {
                if let Some(h) = value.as_deref().and_then(|v| serde_json::from_str(v).ok()) {
                    *self.habitudes.lock().unwrap() = h;
                }
                return false;
            }
            Event::Answer { .. } => *self.derniere_reponse.lock().unwrap() = Some(Instant::now()),
            _ => {}
        }
        true
    }

    fn sauver(&self, h: &Habitudes) {
        if let (Some(a), Ok(v)) = (
            self.agent.lock().unwrap().as_ref(),
            serde_json::to_string(h),
        ) {
            a.send(Request::SetMeta {
                key: CLE.into(),
                value: v,
            });
        }
    }

    fn delai(&self) -> Option<f32> {
        self.derniere_reponse
            .lock()
            .unwrap()
            .take()
            .map(|t| t.elapsed().as_secs_f32())
            .filter(|s| *s < 30.0 * 60.0)
    }

    /// Indices tirés d'un message écrit et de sa frappe.
    pub fn indices_ecrit(&self, texte: &str, frappe: Option<&Frappe>) -> Vec<String> {
        let delai = self.delai();
        let mut h = self.habitudes.lock().unwrap();
        let out = indices_ecrit(&mut h, texte, frappe, delai);
        self.sauver(&h);
        out
    }

    pub fn ton_entendu(&self, p: Prosodie) {
        *self.ton.lock().unwrap() = Some(p);
    }

    /// Indices tirés du ton de la dernière phrase dite.
    pub fn indices_voix(&self) -> Vec<String> {
        let Some(p) = self.ton.lock().unwrap().take() else {
            return Vec::new();
        };
        let delai = self.delai();
        let mut h = self.habitudes.lock().unwrap();
        let mut out = indices_voix(&mut h, &p);
        if let Some(d) = delai {
            comparer(
                &mut h.delai,
                d.max(0.5).ln(),
                0.3,
                "répond plus lentement que d'habitude",
                "répond plus vite que d'habitude",
                &mut out,
            );
        }
        self.sauver(&h);
        out
    }
}

/// Note pour cette réponse seulement : elle ne se mélange jamais au message de Jérémie, qui
/// est gardé et appris tel qu'il l'a écrit (rien s'il n'y a pas d'indice).
pub fn note(indices: &[String]) -> Option<String> {
    if indices.is_empty() {
        return None;
    }
    Some(format!(
        "(Indices sur l'état de Jérémie, mesurés par rapport à ses habitudes, à \
         interpréter avec prudence et à ne pas lui répéter tels quels : {}.)",
        indices.join(" ; ")
    ))
}

/// Réunit les notes jointes à un message.
pub fn reunir(notes: impl IntoIterator<Item = Option<String>>) -> Option<String> {
    let v: Vec<String> = notes.into_iter().flatten().collect();
    (!v.is_empty()).then(|| v.join("\n"))
}

fn indices_ecrit(
    h: &mut Habitudes,
    texte: &str,
    f: Option<&Frappe>,
    delai: Option<f32>,
) -> Vec<String> {
    let mut out = Vec::new();
    let mots = texte.split_whitespace().count() as f32;
    let lettres: Vec<char> = texte.chars().filter(|c| c.is_alphabetic()).collect();
    let majuscules = if lettres.len() >= 12 {
        lettres.iter().filter(|c| c.is_uppercase()).count() as f32 / lettres.len() as f32
    } else {
        f32::NAN
    };
    comparer(
        &mut h.mots,
        (mots + 1.0).ln(),
        0.3,
        "message bien plus long que d'habitude",
        "message bien plus court que d'habitude",
        &mut out,
    );
    comparer(
        &mut h.exclamations,
        texte.matches('!').count() as f32,
        0.5,
        "plus de points d'exclamation que d'habitude",
        "",
        &mut out,
    );
    comparer(
        &mut h.emojis,
        texte.chars().filter(|c| est_emoji(*c)).count() as f32,
        0.5,
        "plus d'émojis que d'habitude",
        "",
        &mut out,
    );
    comparer(
        &mut h.majuscules,
        majuscules,
        0.05,
        "beaucoup de majuscules",
        "",
        &mut out,
    );
    if texte.trim_end().ends_with("...") || texte.trim_end().ends_with('…') {
        out.push("le message finit en points de suspension".into());
    }
    if let Some(d) = delai {
        comparer(
            &mut h.delai,
            d.max(0.5).ln(),
            0.3,
            "répond plus lentement que d'habitude",
            "répond plus vite que d'habitude",
            &mut out,
        );
    }
    if let Some(f) = f {
        if f.duree_ms >= 1500 && f.tapes >= 5 {
            let s = f.duree_ms as f32 / 1000.0;
            comparer(
                &mut h.vitesse,
                f.tapes as f32 / s,
                0.5,
                "tape plus vite que d'habitude",
                "tape plus lentement que d'habitude",
                &mut out,
            );
            let hesitation = f.pauses as f32 / (f.tapes as f32 / 100.0).max(0.2);
            comparer(
                &mut h.hesitation,
                hesitation,
                0.5,
                "plus d'hésitations que d'habitude pendant la frappe",
                "",
                &mut out,
            );
            comparer(
                &mut h.effacement,
                f.effaces as f32 / f.tapes as f32,
                0.05,
                "a beaucoup effacé et réécrit",
                "",
                &mut out,
            );
        }
        if f.pauses > 0 && f.plus_longue_pause_ms >= 8000 {
            out.push(format!(
                "{} pause(s) en écrivant, la plus longue de {} s",
                f.pauses,
                f.plus_longue_pause_ms / 1000
            ));
        }
        let fragments: Vec<String> = f
            .fragments
            .iter()
            .map(|x| x.trim().chars().take(80).collect::<String>())
            .filter(|x| x.chars().filter(|c| c.is_alphanumeric()).count() >= 3)
            .take(8)
            .map(|x| format!("« {x} »"))
            .collect();
        if !fragments.is_empty() {
            out.push(format!(
                "passages tapés puis effacés : {}",
                fragments.join(", ")
            ));
        }
    }
    out
}

fn indices_voix(h: &mut Habitudes, p: &Prosodie) -> Vec<String> {
    let mut out = Vec::new();
    if p.secondes < 1.0 {
        return out;
    }
    if p.hauteur_hz > 0.0 {
        comparer(
            &mut h.hauteur,
            12.0 * (p.hauteur_hz / 100.0).log2(),
            1.0,
            "voix plus aiguë que d'habitude",
            "voix plus grave que d'habitude",
            &mut out,
        );
        comparer(
            &mut h.variation,
            p.variation_dt,
            0.4,
            "intonation plus animée que d'habitude",
            "voix plus monotone que d'habitude",
            &mut out,
        );
    }
    comparer(
        &mut h.volume,
        p.volume_db,
        2.0,
        "parle plus fort que d'habitude",
        "parle plus bas que d'habitude",
        &mut out,
    );
    if p.debit > 0.0 {
        comparer(
            &mut h.debit,
            p.debit,
            0.4,
            "parle plus vite que d'habitude",
            "parle plus lentement que d'habitude",
            &mut out,
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn habitue(h: &mut Habitudes) {
        for i in 0..12 {
            let t = if i % 2 == 0 {
                "Salut, tu peux regarder ce fichier pour moi ?"
            } else {
                "Merci, c'est parfait, on continue demain."
            };
            let f = Frappe {
                duree_ms: 10_000,
                tapes: 45,
                pauses: 0,
                effaces: 2,
                ..Default::default()
            };
            indices_ecrit(h, t, Some(&f), Some(20.0 + i as f32));
        }
    }

    #[test]
    fn rien_avant_de_connaitre_ses_habitudes() {
        let mut h = Habitudes::default();
        let f = Frappe {
            duree_ms: 3_000,
            tapes: 10,
            ..Default::default()
        };
        assert!(indices_ecrit(&mut h, "NON !!!", Some(&f), Some(1.0)).is_empty());
    }

    #[test]
    fn ecarts_nets_signales() {
        let mut h = Habitudes::default();
        habitue(&mut h);
        let f = Frappe {
            duree_ms: 60_000,
            tapes: 120,
            pauses: 6,
            plus_longue_pause_ms: 15_000,
            effaces: 70,
            fragments: vec!["je crois que je vais".into(), "x".into()],
        };
        let i = indices_ecrit(&mut h, "Bon... j'arrive pas !!! 😩😩", Some(&f), Some(1.0));
        let tout = i.join(" | ");
        for attendu in [
            "exclamation",
            "émojis",
            "lentement",
            "hésitations",
            "effacé",
            "la plus longue de 15 s",
            "« je crois que je vais »",
            "répond plus vite",
        ] {
            assert!(tout.contains(attendu), "« {attendu} » manque dans : {tout}");
        }
        assert!(!tout.contains("« x »"));
        // Un message dans ses habitudes ne déclenche rien.
        let f = Frappe {
            duree_ms: 10_000,
            tapes: 45,
            effaces: 2,
            ..Default::default()
        };
        assert!(indices_ecrit(
            &mut h,
            "Merci, tu peux regarder ça demain ?",
            Some(&f),
            Some(22.0)
        )
        .is_empty());
    }

    #[test]
    fn voix_comparee_a_l_habitude() {
        let mut h = Habitudes::default();
        for i in 0..10 {
            let p = Prosodie {
                hauteur_hz: 120.0 + i as f32,
                variation_dt: 2.0,
                volume_db: -25.0,
                debit: 5.0,
                secondes: 3.0,
            };
            assert!(indices_voix(&mut h, &p).is_empty());
        }
        let p = Prosodie {
            hauteur_hz: 170.0,
            variation_dt: 2.0,
            volume_db: -12.0,
            debit: 7.5,
            secondes: 3.0,
        };
        let t = indices_voix(&mut h, &p).join(" | ");
        assert!(
            t.contains("aiguë") && t.contains("plus fort") && t.contains("plus vite"),
            "{t}"
        );
        assert!(!t.contains("monotone"));
    }

    #[test]
    fn annotation() {
        assert_eq!(note(&[]), None);
        assert_eq!(reunir([None, None]), None);
        assert_eq!(
            reunir([Some("a".into()), None, Some("b".into())]).as_deref(),
            Some("a\nb")
        );
        assert!(note(&["a".into(), "b".into()])
            .unwrap()
            .ends_with("prudence et à ne pas lui répéter tels quels : a ; b.)"));
    }
}
