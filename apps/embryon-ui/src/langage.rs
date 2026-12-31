//! Son langage sonore : le carnet des sons qu'elle invente, rangé dans le coffre, et ceux
//! qu'elle réserve aux moments où il faut réagir sans attendre le modèle.
//!
//! Aucun son n'est fourni ici : tant qu'elle n'en a pas inventé pour un moment, elle se tait.

use std::collections::BTreeMap;

use embryon_llm::{ParamType, ToolParam, ToolSpec};
use embryon_voice::sons::{self, Creation, Geste};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

/// Clé du coffre.
pub const CLE: &str = "sons_carnet";
pub const OUTIL: &str = embryon_runtime::contexte::OUTIL_SON;
/// Créations gardées : au-delà, les plus anciennes sans réaction partent d'abord.
const CREATIONS_MAX: usize = 80;
/// Créations relues au début d'une conversation.
const RELUES: usize = 8;

/// Moments où un geste part tout seul, et ce qu'ils veulent dire.
pub const MOMENTS: [(&str, &str); 7] = [
    ("reveil", "il t'appelle"),
    ("veille", "tu t'endors"),
    ("reflexion", "tu commences à réfléchir ou à chercher"),
    ("attente", "un travail dure"),
    ("accord", "tu as besoin de son accord dans la fenêtre"),
    ("echec", "tu n'as pas réussi à répondre"),
    ("intervention", "tu veux intervenir pendant qu'il parle"),
];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Carnet {
    pub creations: Vec<Creation>,
    pub reflexes: BTreeMap<String, Geste>,
    /// Empreinte du son qui attend sa réaction.
    #[serde(skip)]
    en_attente: Option<String>,
    /// Déjà relu dans cette conversation.
    #[serde(skip)]
    relu: bool,
}

impl Carnet {
    pub fn lire(json: Option<&str>) -> Self {
        json.and_then(|j| match serde_json::from_str(j) {
            Ok(c) => Some(c),
            Err(e) => {
                tracing::warn!("carnet des sons illisible : {e}");
                None
            }
        })
        .unwrap_or_default()
    }

    /// Range un son qu'elle vient d'inventer ; `moment` : il servira aussi de réflexe.
    pub fn ajouter(
        &mut self,
        intention: &str,
        geste: Geste,
        moment: Option<&str>,
    ) -> anyhow::Result<()> {
        if let Some(m) = moment {
            self.pour_moment(m, geste.clone())?;
        }
        self.creations.push(Creation {
            quand: chrono::Local::now().format("%d/%m/%Y %H:%M").to_string(),
            intention: intention.chars().take(200).collect(),
            geste,
            reaction: None,
        });
        while self.creations.len() > CREATIONS_MAX {
            // Ce à quoi il a réagi est ce qui la fait évoluer : gardé plus longtemps.
            let i = self.creations[..CREATIONS_MAX / 2]
                .iter()
                .position(|c| c.reaction.is_none())
                .unwrap_or(0);
            self.creations.remove(i);
        }
        self.en_attente = self.creations.last().map(|c| sons::empreinte(&c.geste));
        Ok(())
    }

    /// Un son du carnet est rejoué : il ne devient pas une création de plus, et ce que
    /// Jérémie dira ensuite sera sa réaction à celui-là.
    pub fn rejoue(
        &mut self,
        intention: &str,
        geste: Geste,
        moment: Option<&str>,
    ) -> anyhow::Result<()> {
        let cle = sons::empreinte(&geste);
        if sons::retrouver(&self.creations, &cle).is_none() {
            return self.ajouter(intention, geste, moment);
        }
        if let Some(m) = moment {
            self.pour_moment(m, geste)?;
        }
        self.en_attente = Some(cle);
        Ok(())
    }

    fn pour_moment(&mut self, moment: &str, geste: Geste) -> anyhow::Result<()> {
        anyhow::ensure!(
            MOMENTS.iter().any(|(n, _)| *n == moment),
            "moment « {moment} » inconnu"
        );
        self.reflexes.insert(moment.into(), geste);
        Ok(())
    }

    /// Un son gardé : par son empreinte (carnet ou moments), « dernier », le nom d'un moment, ou
    /// des mots de son intention.
    pub fn retrouver(&self, cle: &str) -> Option<&Geste> {
        let nu = cle.trim().trim_start_matches('#').to_lowercase();
        if nu.is_empty() {
            return None;
        }
        if nu.starts_with("dernier") {
            return self.creations.last().map(|c| &c.geste);
        }
        let par_empreinte = sons::retrouver(&self.creations, cle).or_else(|| {
            self.reflexes
                .values()
                .find(|g| sons::empreinte(g).trim_start_matches('#') == nu)
        });
        par_empreinte
            .or_else(|| self.reflexes.get(&nu))
            .or_else(|| {
                let c = self.creations.iter().rev();
                c.clone()
                    .find(|c| c.intention.to_lowercase() == nu)
                    .or_else(|| {
                        c.clone()
                            .find(|c| nu.len() > 2 && c.intention.to_lowercase().contains(&nu))
                    })
                    .map(|c| &c.geste)
            })
    }

    /// Ses derniers sons, pour en retrouver un : empreinte, date et intention.
    pub fn liste(&self) -> String {
        if self.creations.is_empty() {
            return "Il est encore vide.".into();
        }
        let l: Vec<String> = self
            .creations
            .iter()
            .rev()
            .take(20)
            .map(|c| {
                format!(
                    "{} {} « {} »",
                    sons::empreinte(&c.geste),
                    c.quand,
                    c.intention
                )
            })
            .collect();
        format!(
            "Tes sons, du plus récent au plus ancien : {}",
            l.join(" ; ")
        )
    }

    /// Ce que Jérémie dit juste après un son est sa réaction. `true` : à ranger.
    pub fn reaction(&mut self, texte: &str) -> bool {
        let Some(cle) = self.en_attente.take() else {
            return false;
        };
        let Some(c) = self
            .creations
            .iter_mut()
            .rev()
            .find(|c| sons::empreinte(&c.geste) == cle)
        else {
            return false;
        };
        let nouvelle: String = texte.chars().take(160).collect();
        c.reaction = Some(match c.reaction.take() {
            // Rejoué : la première réaction compte encore.
            Some(a) => format!(
                "{} ; puis {nouvelle}",
                a.chars().take(160).collect::<String>()
            ),
            None => nouvelle,
        });
        true
    }

    /// Moments encore sans son.
    fn sans_son(&self) -> Vec<String> {
        MOMENTS
            .iter()
            .filter(|(m, _)| !self.reflexes.contains_key(*m))
            .map(|(m, quoi)| format!("{m} ({quoi})"))
            .collect()
    }

    /// Ses derniers sons et ses moments muets, une fois par conversation.
    pub fn relire(&mut self) -> Option<String> {
        if std::mem::replace(&mut self.relu, true) {
            return None;
        }
        let mut s = if self.creations.is_empty() {
            "Tu n'as encore inventé aucun son : ton langage commence ici.".to_owned()
        } else {
            format!(
                "Tes derniers sons et ses réactions, pour faire évoluer ton langage :\n{}",
                sons::resume(&self.creations, RELUES)
            )
        };
        let vides = self.sans_son();
        if !vides.is_empty() {
            s.push_str(&format!(
                "\nMoments pour lesquels tu n'as pas encore de son : {}.",
                vides.join(", ")
            ));
        }
        Some(s)
    }

    /// Nouvelle conversation : elle devra relire son carnet.
    pub fn oublier_lecture(&mut self) {
        self.relu = false;
    }
}

/// Réglages d'une note, d'un timbre et d'un geste, avec les autres noms qu'elle leur donne.
const NOMS: [(&str, &[&str]); 9] = [
    (
        "duree",
        &["duration", "duree_s", "dur", "seconds", "secondes", "temps"],
    ),
    (
        "hz",
        &["frequence", "frequency", "freq", "hauteur", "pitch", "f0"],
    ),
    ("vers_hz", &["to_hz", "hz_fin", "glisse", "vers"]),
    ("silence_apres", &["silence", "pause", "silence_apres_s"]),
    ("force", &["volume", "intensite", "amplitude"]),
    ("attaque", &["attack"]),
    ("relache", &["release", "relachement"]),
    ("harmoniques", &["harmonics"]),
    ("notes", &["sons", "sequence"]),
];
const CONNUS: [&str; 20] = [
    "notes",
    "echo",
    "hz",
    "vers_hz",
    "duree",
    "courbe",
    "vibrato",
    "vibrato_hz",
    "timbre",
    "attaque",
    "relache",
    "force",
    "silence_apres",
    "harmoniques",
    "fm",
    "fm_rapport",
    "souffle",
    "formants",
    "extinction",
    "geste",
];

/// Remet les noms de l'instrument (sans accent, « duration » → « duree »), et note dans `ignores`
/// ce qu'il ne connaît pas : un réglage perdu en silence donnait un son sans rapport avec ce
/// qu'elle annonçait.
fn ranger_noms(v: Value, ignores: &mut Vec<String>) -> Value {
    match v {
        Value::Object(m) => {
            let mut o = Map::new();
            for (k, v) in m {
                let nu: String = k
                    .trim()
                    .to_lowercase()
                    .replace(['é', 'è', 'ê'], "e")
                    .replace('â', "a")
                    .replace([' ', '-'], "_");
                let nom = NOMS
                    .iter()
                    .find(|(_, autres)| autres.contains(&nu.as_str()))
                    .map_or(nu.as_str(), |(n, _)| n);
                if CONNUS.contains(&nom) {
                    // Le vrai nom l'emporte s'il est là aussi.
                    if nom == nu || !o.contains_key(nom) {
                        o.insert(nom.into(), ranger_noms(v, ignores));
                    }
                } else if !ignores.contains(&k) {
                    ignores.push(k);
                }
            }
            Value::Object(o)
        }
        Value::Array(a) => a.into_iter().map(|v| ranger_noms(v, ignores)).collect(),
        // « 3 », « 3 s », « 440 Hz » : le nombre.
        Value::String(s) => s
            .trim()
            .trim_end_matches(|c: char| c.is_alphabetic() || c == ' ')
            .replace(',', ".")
            .parse::<f64>()
            .map_or(Value::String(s), |n| json!(n)),
        v => v,
    }
}

/// Le geste d'un appel : dans « geste », ou ses notes posées directement dans l'appel. Rend
/// aussi les réglages inconnus, laissés de côté.
pub fn geste_de(args: &Map<String, Value>) -> anyhow::Result<(Geste, Vec<String>)> {
    let mut ignores = Vec::new();
    let v = match args.get("geste") {
        Some(Value::String(s)) => embryon_core::json::lire(s)
            .map_err(|e| anyhow::anyhow!("« geste » n'est pas un JSON lisible ({e}) : {FORME}"))?,
        Some(v) => v.clone(),
        None => {
            let mut m = args.clone();
            for k in ["intention", "moment", "rejouer"] {
                m.remove(k);
            }
            anyhow::ensure!(!m.is_empty(), "il manque « geste » : {FORME}");
            Value::Object(m)
        }
    };
    let v = match ranger_noms(v, &mut ignores) {
        // Une liste de notes, ou une seule note.
        Value::Array(a) => json!({ "notes": a }),
        Value::Object(m) if !m.contains_key("notes") && m.contains_key("hz") => {
            json!({ "notes": [m] })
        }
        v => v,
    };
    let g: Geste = serde_json::from_value(v)
        .map_err(|e| anyhow::anyhow!("geste mal formé ({e}) : {FORME}"))?;
    anyhow::ensure!(
        !g.notes.is_empty(),
        "un geste a au moins une note : {FORME}"
    );
    Ok((g, ignores))
}

/// Le son du carnet que désigne l'appel : « rejouer », ou un « geste » qui n'est pas du JSON.
pub fn reference(args: &Map<String, Value>) -> Option<&str> {
    let texte = |k: &str| {
        args.get(k)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|t| !t.is_empty())
    };
    texte("rejouer").or_else(|| texte("geste").filter(|t| !t.starts_with(['{', '['])))
}

/// Rappel de la forme d'un geste, sans proposer de son.
const FORME: &str = "écris {\"notes\": [{\"hz\": …, \"duree\": …}, …]}, avec tes valeurs";

pub fn outil() -> ToolSpec {
    ToolSpec::new(
        OUTIL,
        &format!(
            "{} Joué tout de suite. Avec « moment », il est aussi gardé et partira tout seul à \
             ce moment-là, jusqu'à ce que tu en inventes un autre.",
            sons::DESCRIPTION
        ),
        vec![
            ToolParam::required(
                "intention",
                ParamType::String,
                "Ce que tu veux exprimer, en quelques mots",
            ),
            ToolParam::required(
                "geste",
                ParamType::String,
                "Le son : un geste nouveau en JSON, ou, pour rejouer à l'identique un son de ton \
                 carnet, son #, « dernier » (le dernier inventé) ou des mots de son intention. \
                 Ton carnet est gardé d'une conversation à l'autre et après un redémarrage",
            ),
            ToolParam {
                choices: MOMENTS.iter().map(|(m, _)| m.to_string()).collect(),
                ..ToolParam::optional(
                    "moment",
                    ParamType::String,
                    "À remplir quand ce son est pour un moment précis (« reveil » : quand \
                     Jérémie t'appelle) ; sinon il n'est joué que maintenant",
                )
            },
        ],
    )
    // Un son prend 100 à 500 octets ; 64 notes, le maximum joué, environ 2 000.
    .au_plus(2_600)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn geste(v: Value) -> anyhow::Result<Geste> {
        geste_de(json!({"intention": "x", "geste": v}).as_object().unwrap()).map(|g| g.0)
    }

    fn un_geste() -> Geste {
        geste(json!({"notes": [{"hz": 300, "vers_hz": 500, "duree": 0.2}]})).unwrap()
    }

    #[test]
    fn le_carnet_retient_les_sons_et_les_reactions() {
        let mut c = Carnet::default();
        assert!(!c.reaction("bonjour"), "aucun son : rien à noter");
        assert!(c.relire().unwrap().contains("aucun son"));
        assert!(c.relire().is_none(), "une fois par conversation");
        c.ajouter("la joie de le revoir", un_geste(), Some("reveil"))
            .unwrap();
        assert!(c.reaction("oh c'est joli"));
        assert!(!c.reaction("et sinon ?"), "une seule réaction par son");
        assert!(c.ajouter("x", un_geste(), Some("n'importe")).is_err());

        let relu = Carnet::lire(Some(&serde_json::to_string(&c).unwrap()));
        assert_eq!(relu.creations, c.creations);
        assert!(relu.reflexes.contains_key("reveil"));
        c.oublier_lecture();
        let r = c.relire().unwrap();
        assert!(r.contains("oh c'est joli") && r.contains("veille (") && !r.contains("reveil ("));
        let cle = sons::empreinte(&un_geste());
        assert!(r.contains(&cle));
        assert_eq!(c.retrouver(&cle), Some(&un_geste()));
        assert!(c.retrouver("#000000").is_none());
        assert!(Carnet::lire(Some("abîmé")).creations.is_empty());
    }

    #[test]
    fn les_sons_sans_reaction_partent_d_abord() {
        let mut c = Carnet::default();
        c.ajouter("aimé", un_geste(), None).unwrap();
        c.reaction("j'aime beaucoup");
        for i in 0..CREATIONS_MAX + 20 {
            c.ajouter(&format!("essai {i}"), un_geste(), None).unwrap();
        }
        assert_eq!(c.creations.len(), CREATIONS_MAX);
        assert_eq!(c.creations[0].intention, "aimé");
    }

    #[test]
    fn un_geste_se_lit_en_objet_ou_en_texte() {
        assert!(geste(json!("{\"notes\": [{\"hz\": 400}]}")).is_ok());
        assert!(geste(json!("la la la")).is_err());
        assert!(geste(json!({"notes": []})).is_err());
        assert!(geste_de(json!({"intention": "x"}).as_object().unwrap()).is_err());
    }

    /// Vu sur le PC : « deux notes de trois secondes » jouées en 0,49 s.
    #[test]
    fn les_autres_noms_de_reglages_sont_compris() {
        let g = geste(json!({"notes": [
            {"fréquence": "440 Hz", "durée": 3}, {"freq": 300, "duration": "3 s"}]}))
        .unwrap();
        assert_eq!((g.notes[0].hz, g.notes[0].duree), (440.0, 3.0));
        assert_eq!((g.notes[1].hz, g.notes[1].duree), (300.0, 3.0));
        assert!((sons::duree_rendue(&g) - 6.0).abs() < 0.1);

        // Notes posées dans l'appel, sans « geste » ; réglage inconnu signalé.
        let a = json!({"intention": "x", "notes": [{"hz": 200, "couleur": "bleu"}]});
        let (g, ignores) = geste_de(a.as_object().unwrap()).unwrap();
        assert_eq!((g.notes.len(), ignores), (1, vec!["couleur".to_owned()]));
    }

    #[test]
    fn un_son_se_retrouve_apres_un_redemarrage() {
        let mut c = Carnet::default();
        c.ajouter("la joie de le revoir", un_geste(), Some("reveil"))
            .unwrap();
        let c = Carnet::lire(Some(&serde_json::to_string(&c).unwrap()));
        for cle in ["dernier", "La joie", "reveil"] {
            assert_eq!(c.retrouver(cle), Some(&un_geste()), "{cle}");
        }
        // « dernier » : le dernier inventé, même si un autre vient d'être rejoué.
        let mut c = c;
        let autre = geste(json!([{"hz": 250, "duree": 1}])).unwrap();
        c.ajouter("un salut", autre.clone(), None).unwrap();
        c.rejoue("encore", un_geste(), None).unwrap();
        assert_eq!(
            (c.creations.len(), c.retrouver("dernier")),
            (2, Some(&autre))
        );
        assert!(c.reaction("celui-là, oui"));
        assert!(c.creations[0].reaction.is_some() && c.creations[1].reaction.is_none());
        let a = json!({"intention": "x", "geste": "#5cb169"});
        assert_eq!(reference(a.as_object().unwrap()), Some("#5cb169"));
        let a = json!({"intention": "x", "geste": "{\"notes\": []}"});
        assert_eq!(reference(a.as_object().unwrap()), None);
        assert!(c.retrouver("#").is_none() && c.retrouver("tristesse").is_none());
        assert!(c.liste().contains(&sons::empreinte(&un_geste())));
    }
}
