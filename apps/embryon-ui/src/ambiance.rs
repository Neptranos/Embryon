//! Écoute de ce qui l'entoure, tant que le micro est allumé (Jérémie, 29/12 : « elle est
//! curieuse, s'il y a un bruit bizarre pour elle… elle voudra peut-être le connaître »).
//!
//! Un second flux du micro (WASAPI partagé) suit le niveau de la pièce : le fond permanent
//! est appris et ignoré ; un son qui en sort est analysé une fois, sur le processeur :
//! - catégorie par le modèle de sons (CED, 527 catégories) ;
//! - empreinte, comparée aux sons déjà entendus chez lui : nouveau, rare ou habituel. Un son
//!   absent des catégories est retenu quand même, et reconnu ensuite ; Jérémie ou elle
//!   peuvent lui donner un nom ;
//! - si c'est de la parole, empreinte vocale pour compter les voix, sans savoir qui c'est.
//!
//! Ce que joue le PC (sa voix, la musique, une vidéo) est écouté à part : un son de la
//! pièce entendu pendant ce temps et qui ressemble à de la musique ou à de la parole est
//! attribué au PC. Aucun audio n'est gardé : seuls l'empreinte (des nombres), la catégorie
//! et l'heure le sont, dans le coffre. Micro coupé : plus rien n'est écouté.
//!
//! Elle choisit seule si et quand en parler : ce qu'elle a remarqué part avec le message
//! suivant de Jérémie, et un son marquant est signalé à son état d'esprit.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use embryon_llm::{ParamType, ToolParam, ToolSpec};
use embryon_perception::ambiance::{
    empreinte, niveau_db, Detecteur, Familiarite, Repertoire, Segment, Voix, FREQUENCE,
};
use embryon_perception::{Capteur, Capteurs};
use embryon_runtime::agent::{AgentHandle, Event, Request};
use embryon_voice::voiceprint::{VoiceEncoder, VoicePrint};
use embryon_voice::VoiceConfig;
use tauri::{AppHandle, Emitter};

/// Clé du répertoire des sons dans le coffre.
pub const CLE: &str = "habitudes_sons";
/// Remarques gardées entre deux messages.
const MAX_REMARQUES: usize = 10;
/// Deux analyses au moins à cet intervalle (le processeur sert aussi au reste).
const ENTRE_ANALYSES: Duration = Duration::from_millis(1200);
/// La sortie du PC est « active » au-dessus de ce niveau (dB).
const SORTIE_ACTIVE_DB: f32 = -50.0;
/// Deux signalements à son état d'esprit au moins à cet intervalle : les premiers jours, tout
/// est nouveau.
const ENTRE_SIGNAUX: Duration = Duration::from_secs(120);
/// Après la fin de ses sons, l'écho dans la pièce est encore d'elle.
const ECHO: Duration = Duration::from_millis(1500);

/// Une écoute dont aucun instant ne dépasse ce niveau (dB) n'a rien entendu.
const ECOUTE_MUETTE_DB: f32 = -60.0;

/// Catégories qui ne disent rien d'un son précis.
const VAGUES: &[&str] = &[
    "Silence",
    "Inside, small room",
    "Inside, large room or hall",
    "Inside, public space",
    "Outside, urban or manmade",
    "Outside, rural or natural",
    "Noise",
    "Environmental noise",
    "Static",
    "Hum",
    "Mains hum",
    "White noise",
    "Pink noise",
];

/// Catégorie donnée au son, seulement si le modèle est sûr ; sinon il reste « inconnu »
/// (mieux vaut ne pas nommer qu'inventer).
fn categorie_sure<'a>(categories: &'a [(String, f32)], seg: &Segment) -> Option<&'a str> {
    let (top, prob) = categories.first().map(|(n, p)| (n.as_str(), *p))?;
    let second = categories.get(1).map(|(_, p)| *p).unwrap_or(0.0);
    if VAGUES.contains(&top) || prob < 0.4 {
        return None;
    }
    // La musique, ses instruments et ses genres : le modèle en voit dans bien des bruits
    // brefs (claquement, éternuement). Il faut qu'elle dure et qu'il en soit très sûr.
    if est_musique(top) && (!seg.durable || prob < 0.6) {
        return None;
    }
    // Deux catégories presque aussi probables : il hésite, sauf si elles vont ensemble.
    if prob - second < 0.1 && !proches(top, &categories[1].0) {
        return None;
    }
    Some(top)
}

/// Ce qu'une écoute de quelques secondes a reconnu : les sons sûrs, puis les possibles. La
/// musique n'est jamais donnée comme possible : le modèle en voit partout dans le silence.
pub fn tri(categories: &[(String, f32)], echantillons: &[f32]) -> (Vec<String>, Vec<String>) {
    let fort = echantillons
        .chunks(FREQUENCE / 10)
        .map(niveau_db)
        .fold(f32::MIN, f32::max);
    if fort < ECOUTE_MUETTE_DB {
        return (Vec::new(), Vec::new());
    }
    let ligne = |(n, p): &(String, f32)| format!("{n} ({:.0} %)", p * 100.0);
    let nets = || {
        categories
            .iter()
            .filter(|(n, _)| !VAGUES.contains(&n.as_str()))
    };
    let seuil = |n: &str| if est_musique(n) { 0.6 } else { 0.4 };
    (
        nets().filter(|(n, p)| *p >= seuil(n)).map(ligne).collect(),
        nets()
            .filter(|(n, p)| !est_musique(n) && (0.2..0.4).contains(p))
            .map(ligne)
            .collect(),
    )
}

fn est_musique(c: &str) -> bool {
    let c = c.to_lowercase();
    [
        "music",
        "musical",
        "song",
        "singing",
        "guitar",
        "piano",
        "drum",
        "synthesizer",
        "beatboxing",
        "orchestra",
        "violin",
        "bass",
        "techno",
        "rock",
        "pop",
        "jazz",
        "hip hop",
        "electronic",
        "keyboard (musical)",
        "percussion",
        "strum",
        "choir",
    ]
    .iter()
    .any(|m| c.contains(m))
}

/// Deux catégories voisines (« Clapping » et « Applause », « Bell » et « Church bell »).
fn proches(a: &str, b: &str) -> bool {
    let (a, b) = (a.to_lowercase(), b.to_lowercase());
    a.contains(&b) || b.contains(&a) || {
        const GROUPES: &[&[&str]] = &[
            &["clapping", "applause"],
            &["tick", "tick-tock", "clock"],
            &["typing", "computer keyboard"],
            &["knock", "wood block"],
        ];
        GROUPES
            .iter()
            .any(|g| g.contains(&a.as_str()) && g.contains(&b.as_str()))
    }
}

fn est_parole(c: &str) -> bool {
    let c = c.to_lowercase();
    c.contains("speech") || c == "conversation" || c.starts_with("narration") || c == "babbling"
}

/// Ce que le PC lui-même peut jouer.
fn peut_venir_du_pc(c: &str) -> bool {
    let c = c.to_lowercase();
    est_parole(&c) || c.contains("music") || c.contains("singing") || c.contains("song")
}

#[derive(Debug, Clone, serde::Serialize)]
struct Remarque {
    heure: String,
    /// Nom donné, sinon catégorie (en anglais, celle du modèle), sinon « son inconnu ».
    quoi: String,
    id: u32,
    familiarite: Familiarite,
    /// Au-dessus du fond (dB).
    saillance: f32,
    durable: bool,
}

#[derive(Default)]
struct Etat {
    remarques: VecDeque<Remarque>,
    /// (voix, dont Jérémie ?) au dernier comptage.
    voix: (usize, bool),
    /// Son durable en cours (musique dans la pièce, aspirateur…) et son début.
    durable: Option<(String, Instant)>,
    repertoire_change: bool,
    /// Dernier son signalé à son état d'esprit.
    signale: Option<Instant>,
}

pub struct Ambiance {
    home: PathBuf,
    cfg_voix: VoiceConfig,
    capteurs: Arc<Capteurs>,
    app: AppHandle,
    agent: Mutex<Option<AgentHandle>>,
    marche: AtomicBool,
    etat: Mutex<Etat>,
    repertoire: Mutex<Repertoire>,
    jeremie: Mutex<Option<VoicePrint>>,
}

/// L'écoute de la fenêtre (une seule), pour joindre sa note depuis l'écrit comme depuis la voix.
static ECOUTE: std::sync::OnceLock<Arc<Ambiance>> = std::sync::OnceLock::new();

/// Elle parle ou joue un son ; ou bien l'instant où elle a fini.
static SES_SONS: Mutex<(bool, Option<Instant>)> = Mutex::new((false, None));

/// Début (`true`) ou fin de ses propres sons : elle ne les prend pas pour un bruit de la pièce.
pub fn elle_joue(oui: bool) {
    *SES_SONS.lock().unwrap() = (oui, Some(Instant::now()));
}

fn vient_d_elle() -> bool {
    let (joue, quand) = *SES_SONS.lock().unwrap();
    joue || quand.is_some_and(|t| t.elapsed() < ECHO)
}

/// Outils : ses sons connus, à nommer ou à oublier.
pub fn specs() -> Vec<ToolSpec> {
    let numero = || {
        ToolParam::required(
            "numero",
            ParamType::Integer,
            "Numéro du son, donné par ton écoute ou par sons_connus",
        )
    };
    vec![
        ToolSpec::new(
            "sons_connus",
            "Les bruits que tu as retenus chez Jérémie, avec leur numéro et leur nom.",
            vec![],
        ),
        ToolSpec::new(
            "nommer_son",
            "Donne son nom à un bruit retenu, quand Jérémie te dit ce que c'était ou que tu l'as \
             compris : tu le reconnaîtras.",
            vec![
                numero(),
                ToolParam::required("nom", ParamType::String, "Ce que c'est, en français"),
            ],
        ),
        ToolSpec::new("oublier_son", "Oublie un bruit retenu.", vec![numero()]),
    ]
}

/// Note de l'écoute à joindre au message qui part, s'il y a quelque chose à dire.
pub fn note() -> Option<String> {
    ECOUTE.get().and_then(|a| a.note())
}

/// L'écoute de la fenêtre, une fois créée.
pub fn ecoute() -> Option<&'static Arc<Ambiance>> {
    ECOUTE.get()
}

fn maintenant() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M").to_string()
}

fn heure() -> String {
    chrono::Local::now().format("%H:%M:%S").to_string()
}

impl Ambiance {
    pub fn new(
        home: PathBuf,
        cfg_voix: VoiceConfig,
        capteurs: Arc<Capteurs>,
        app: AppHandle,
    ) -> Arc<Self> {
        let a = Arc::new(Self {
            home,
            cfg_voix,
            capteurs,
            app,
            agent: Mutex::new(None),
            marche: AtomicBool::new(false),
            etat: Mutex::new(Etat::default()),
            repertoire: Mutex::new(Repertoire::default()),
            jeremie: Mutex::new(None),
        });
        let _ = ECOUTE.set(a.clone());
        a
    }

    pub fn set_agent(&self, a: AgentHandle) {
        *self.agent.lock().unwrap() = Some(a);
    }

    /// Démarre ou arrête l'écoute selon l'interrupteur du micro.
    pub fn suivre_interrupteur(self: &Arc<Self>) {
        let allume = self.capteurs.est_allume(Capteur::Micro);
        if allume && !self.marche.swap(true, Ordering::SeqCst) {
            let s = self.clone();
            std::thread::Builder::new()
                .name("ambiance".into())
                .spawn(move || {
                    if let Err(e) = s.boucle() {
                        tracing::warn!("écoute de l'ambiance arrêtée : {e:#}");
                    }
                    s.marche.store(false, Ordering::SeqCst);
                })
                .ok();
        } else if !allume {
            self.marche.store(false, Ordering::SeqCst);
        }
    }

    /// Événements de l'agent : charge le répertoire et l'empreinte de Jérémie après le
    /// déverrouillage. Ne cache aucun événement aux autres.
    pub fn evenement_agent(&self, ev: &Event) -> bool {
        match ev {
            Event::Ready { .. } => {
                if let Some(a) = self.agent.lock().unwrap().as_ref() {
                    a.send(Request::Meta { key: CLE.into() });
                }
            }
            Event::Meta { key, value } if key == CLE => {
                if let Some(r) = value.as_deref().and_then(|v| serde_json::from_str(v).ok()) {
                    *self.repertoire.lock().unwrap() = r;
                }
                return false;
            }
            Event::Meta { key, value } if key == crate::voix::CLE_EMPREINTE => {
                *self.jeremie.lock().unwrap() =
                    value.as_deref().and_then(|v| VoicePrint::from_json(v).ok());
            }
            _ => {}
        }
        true
    }

    fn boucle(self: &Arc<Self>) -> anyhow::Result<()> {
        let micro = embryon_voice::micro::open(FREQUENCE as u32)?;
        elle_joue(false);
        // Ce que joue le PC : la sortie par défaut (musique, vidéos) et, si elle est autre,
        // celle de sa voix et de ses sons (`[voix] output_device`, un casque par exemple).
        let mut sorties = Vec::new();
        let voulues: Vec<Option<&str>> = match self.cfg_voix.output_device.as_deref() {
            Some(d) => vec![None, Some(d)],
            None => vec![None],
        };
        for v in voulues {
            match embryon_voice::micro::open_sortie(v, FREQUENCE as u32) {
                Ok(s)
                    if !sorties
                        .iter()
                        .any(|x: &embryon_voice::micro::Micro| x.name == s.name) =>
                {
                    sorties.push(s)
                }
                Ok(_) => {}
                Err(e) => tracing::info!("ambiance : sortie du PC non écoutée ({e:#})"),
            }
        }
        tracing::info!("ambiance : écoute de « {} »", micro.name);
        let dossier_sons = crate::sons::dossier(&self.home);
        let mut detecteur = Detecteur::default();
        let mut voix = Voix::default();
        let mut encodeur: Option<VoiceEncoder> = None;
        let mut sortie_active: Option<Instant> = None;
        let mut derniere_analyse = Instant::now() - ENTRE_ANALYSES;
        let mut derniere_sauvegarde = Instant::now();
        let t0 = Instant::now();
        while self.marche.load(Ordering::SeqCst) && self.capteurs.est_allume(Capteur::Micro) {
            for s in &sorties {
                while let Ok(b) = s.rx.try_recv() {
                    if niveau_db(&b) > SORTIE_ACTIVE_DB {
                        sortie_active = Some(Instant::now());
                    }
                }
            }
            let bloc = match micro.rx.recv_timeout(Duration::from_millis(300)) {
                Ok(b) => b,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => anyhow::bail!("le micro s'est fermé"),
            };
            for seg in detecteur.nourrir(&bloc) {
                // Un son très marquant passe même juste après une autre analyse.
                if derniere_analyse.elapsed() < ENTRE_ANALYSES && seg.saillance < 20.0 {
                    continue;
                }
                derniere_analyse = Instant::now();
                let pc = sortie_active.is_some_and(|t| t.elapsed() < Duration::from_millis(1500));
                let t = t0.elapsed().as_secs_f64();
                self.analyser(&seg, pc, &dossier_sons, &mut voix, &mut encodeur, t);
            }
            if derniere_sauvegarde.elapsed() > Duration::from_secs(60) {
                derniere_sauvegarde = Instant::now();
                self.sauver();
            }
        }
        self.sauver();
        tracing::info!("ambiance : écoute arrêtée (micro coupé)");
        Ok(())
    }

    fn analyser(
        &self,
        seg: &Segment,
        pc: bool,
        dossier_sons: &std::path::Path,
        voix: &mut Voix,
        encodeur: &mut Option<VoiceEncoder>,
        t: f64,
    ) {
        let debut = Instant::now();
        let categories = crate::sons::profil(dossier_sons, &seg.echantillons).unwrap_or_default();
        let top = categories.first().map(|(n, _)| n.as_str()).unwrap_or("");
        if vient_d_elle() {
            return;
        }
        // Le PC joue du son et ce son lui ressemble : c'est le PC (ou sa propre voix).
        if pc && (peut_venir_du_pc(top) || seg.saillance < 18.0) {
            return;
        }
        if categories.iter().any(|(n, p)| est_parole(n) && *p >= 0.3) {
            if encodeur.is_none() {
                *encodeur = VoiceEncoder::load(&self.cfg_voix)
                    .map_err(|e| tracing::info!("ambiance : voix non comptées ({e:#})"))
                    .ok();
            }
            if let Some(e) = encodeur
                .as_ref()
                .and_then(|enc| enc.embed(&seg.echantillons))
            {
                let jeremie = self.jeremie.lock().unwrap().as_ref().map(|p| p.score(&e));
                voix.entendre(&e, seg.duree, t, jeremie);
                self.etat.lock().unwrap().voix = voix.compter(t);
            }
            return;
        }
        let categorie = categorie_sure(&categories, seg);
        let quand = maintenant();
        let (id, familiarite, nom) = {
            let mut r = self.repertoire.lock().unwrap();
            let (id, f) = r.entendre(
                empreinte(&seg.echantillons, seg.duree),
                categories.clone(),
                categorie,
                &quand,
            );
            // Le nom vient de Jérémie (ou d'elle) ; sinon de ce que le modèle est sûr
            // d'entendre maintenant ; sinon le son reste inconnu. Jamais la catégorie d'un
            // ancien son qui lui ressemble : c'est ainsi qu'un claquement devenait « Music ».
            let nom = r
                .son(id)
                .and_then(|s| s.nom.clone())
                .or(categorie.map(str::to_owned))
                .unwrap_or_else(|| "son inconnu".into());
            (id, f, nom)
        };
        let mut e = self.etat.lock().unwrap();
        e.repertoire_change = true;
        // Un son durable n'est remarqué qu'à son début.
        if seg.durable {
            if e.durable.as_ref().is_some_and(|(n, _)| *n == nom) {
                return;
            }
            e.durable = Some((nom.clone(), Instant::now()));
        } else if e
            .durable
            .as_ref()
            .is_some_and(|(_, t)| t.elapsed() > Duration::from_secs(10))
        {
            e.durable = None;
        }
        // Habituel : elle ne le remarque plus, comme on n'entend plus son frigo.
        if familiarite == Familiarite::Habituel && seg.saillance < 25.0 {
            return;
        }
        let r = Remarque {
            heure: heure(),
            quoi: nom,
            id,
            familiarite,
            saillance: seg.saillance,
            durable: seg.durable,
        };
        tracing::debug!("ambiance : {:?} en {} ms", r, debut.elapsed().as_millis());
        let _ = self.app.emit("ambiance", &r);
        if e.signale.is_none_or(|t| t.elapsed() > ENTRE_SIGNAUX) {
            e.signale = Some(Instant::now());
            if let Some(a) = self.agent.lock().unwrap().as_ref() {
                a.send(Request::Facteur {
                    source: "sons autour de moi".into(),
                    texte: format!(
                        "à {}, tu as entendu « {} » (son n° {})",
                        r.heure, r.quoi, r.id
                    ),
                    valable_min: 10,
                    evenement: true,
                });
            }
        }
        e.remarques.push_back(r);
        while e.remarques.len() > MAX_REMARQUES {
            e.remarques.pop_front();
        }
    }

    fn sauver(&self) {
        let change = std::mem::take(&mut self.etat.lock().unwrap().repertoire_change);
        if !change {
            return;
        }
        let v = serde_json::to_string(&*self.repertoire.lock().unwrap());
        if let (Some(a), Ok(v)) = (self.agent.lock().unwrap().as_ref(), v) {
            a.send(Request::SetMeta {
                key: CLE.into(),
                value: v,
            });
        }
    }

    /// Note à joindre au message de Jérémie : ce qu'elle a remarqué depuis le précédent,
    /// et combien de voix elle entend. `None` s'il n'y a rien à dire.
    pub fn note(&self) -> Option<String> {
        if !self.marche.load(Ordering::SeqCst) {
            return None;
        }
        let mut e = self.etat.lock().unwrap();
        let remarques: Vec<Remarque> = e.remarques.drain(..).collect();
        let mut parts: Vec<String> = remarques
            .iter()
            .map(|r| {
                let f = match r.familiarite {
                    Familiarite::Nouveau => "nouveau pour toi",
                    Familiarite::Rare => "rare chez lui",
                    Familiarite::Habituel => "habituel mais fort",
                };
                format!(
                    "{} « {} » (son n° {}, {f}{}, {:.0} dB au-dessus du fond)",
                    r.heure,
                    r.quoi,
                    r.id,
                    if r.durable { ", durable" } else { "" },
                    r.saillance
                )
            })
            .collect();
        if let Some((n, t)) = &e.durable {
            parts.push(format!(
                "son durable en cours : « {n} » depuis {} s",
                t.elapsed().as_secs()
            ));
        }
        let (voix, jeremie) = e.voix;
        if voix >= 2 || (voix == 1 && !jeremie) {
            parts.push(format!(
                "voix différentes entendues ces 3 dernières minutes : {voix}{}",
                if jeremie {
                    ", dont celle de Jérémie"
                } else {
                    ""
                }
            ));
        }
        if parts.is_empty() {
            return None;
        }
        Some(format!(
            "(Autour de Jérémie, d'après ton écoute (micro allumé) : {}. À toi de voir si \
             cela vaut d'en parler, et quand.)",
            parts.join(" ; ")
        ))
    }

    // Outils nommer_son, oublier_son et sons_connus.

    /// Donne un nom à un son retenu (ce que Jérémie a dit, ou ce qu'elle a trouvé).
    pub fn nommer(&self, id: u32, nom: &str) -> anyhow::Result<String> {
        let ok = self.repertoire.lock().unwrap().nommer(id, nom);
        if !ok {
            anyhow::bail!("aucun son n° {id} retenu");
        }
        self.etat.lock().unwrap().repertoire_change = true;
        self.sauver();
        Ok(format!(
            "Le son n° {id} s'appelle maintenant « {} ».",
            nom.trim()
        ))
    }

    /// Oublie un son retenu.
    pub fn oublier(&self, id: u32) -> anyhow::Result<String> {
        if !self.repertoire.lock().unwrap().oublier(id) {
            anyhow::bail!("aucun son n° {id} retenu");
        }
        self.etat.lock().unwrap().repertoire_change = true;
        self.sauver();
        Ok(format!("Son n° {id} oublié."))
    }

    /// Sons retenus, les plus entendus d'abord.
    pub fn sons_connus(&self) -> String {
        let r = self.repertoire.lock().unwrap();
        let mut v: Vec<_> = r.sons.iter().collect();
        v.sort_by_key(|s| std::cmp::Reverse(s.fois));
        if v.is_empty() {
            return "Aucun son retenu pour l'instant.".into();
        }
        v.iter()
            .take(40)
            .map(|s| {
                format!(
                    "n° {} : {} ; catégorie : {} ; entendu {} fois, dernière fois {}",
                    s.id,
                    s.nom.as_deref().unwrap_or("sans nom"),
                    s.categorie.as_deref().unwrap_or("aucune sûre"),
                    s.fois,
                    s.dernier
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Vu sur le PC : « un peu de musique au loin » dans le silence.
    #[test]
    fn une_ecoute_n_invente_pas_de_musique() {
        let c = |l: &[(&str, f32)]| -> Vec<(String, f32)> {
            l.iter().map(|(n, p)| (n.to_string(), *p)).collect()
        };
        let fort: Vec<f32> = (0..16_000).map(|i| (i as f32 * 0.2).sin() * 0.1).collect();
        let (surs, peut) = tri(&c(&[("Music", 0.5), ("Hum", 0.7), ("Dog", 0.3)]), &fort);
        assert!(surs.is_empty());
        assert_eq!(peut, ["Dog (30 %)"]);
        assert_eq!(tri(&c(&[("Music", 0.8)]), &fort).0, ["Music (80 %)"]);
        assert!(tri(&c(&[("Music", 0.9)]), &vec![0.0; 16_000]).0.is_empty());
    }

    #[test]
    fn ses_propres_sons_ne_sont_pas_des_bruits() {
        elle_joue(true);
        assert!(vient_d_elle());
        elle_joue(false);
        assert!(vient_d_elle(), "l'écho est encore d'elle");
        std::thread::sleep(ECHO + Duration::from_millis(50));
        assert!(!vient_d_elle());
    }
}

#[cfg(test)]
mod essais_reels {
    /// Essai sur de vrais enregistrements si `EMBRYON_SONS` (modèle) et
    /// `EMBRYON_SONS_ESSAIS` (dossier de WAV 16 kHz mono) sont donnés.
    #[test]
    fn enregistrements_libres() {
        let (Ok(m), Ok(d)) = (
            std::env::var("EMBRYON_SONS"),
            std::env::var("EMBRYON_SONS_ESSAIS"),
        ) else {
            return;
        };
        let m = std::path::PathBuf::from(m);
        let mut fichiers: Vec<_> = std::fs::read_dir(d).unwrap().flatten().collect();
        fichiers.sort_by_key(|f| f.file_name());
        let mut empreintes: Vec<(String, Vec<f32>, embryon_perception::ambiance::Profil)> =
            Vec::new();
        for f in fichiers {
            let o = std::fs::read(f.path()).unwrap();
            let i = o.windows(4).position(|w| w == b"data").unwrap() + 8;
            let clip: Vec<f32> = o[i..]
                .chunks_exact(2)
                .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0)
                .collect();
            // 4 s de souffle de micro avant, pour apprendre le fond.
            let mut g = 5u32;
            let mut x: Vec<f32> = (0..64_000)
                .map(|_| {
                    g = g.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (g as f32 / u32::MAX as f32 - 0.5) * 0.004
                })
                .collect();
            x.extend(&clip);
            x.extend(vec![0.0005; 16_000]);
            let mut det = embryon_perception::ambiance::Detecteur::default();
            let segs = det.nourrir(&x);
            let nom = f.file_name().to_string_lossy().into_owned();
            if segs.is_empty() {
                println!("{nom} : rien remarqué");
            }
            for s in segs {
                let c = crate::sons::profil(&m, &s.echantillons).unwrap();
                empreintes.push((
                    nom.split('-').next().unwrap_or("").to_owned(),
                    embryon_perception::ambiance::empreinte(&s.echantillons, s.duree),
                    c.clone(),
                ));
                let top: Vec<String> = c
                    .iter()
                    .take(3)
                    .map(|(n, p)| format!("{n} {:.0} %", p * 100.0))
                    .collect();
                println!(
                    "{nom} : {:.1} s, +{:.0} dB{} → {:?} ; retenu : {:?}",
                    s.duree,
                    s.saillance,
                    if s.durable { ", durable" } else { "" },
                    top,
                    super::categorie_sure(&c, &s)
                );
            }
        }
        // Deux sons de natures différentes ne doivent pas passer pour le même ; deux sons
        // de même nature, si possible, si.
        let mut confusions = 0;
        let mut reconnus = (0, 0);
        for (i, (a, ea, pa)) in empreintes.iter().enumerate() {
            for (b, eb, pb) in &empreintes[i + 1..] {
                let mut r = embryon_perception::ambiance::Repertoire::default();
                r.entendre(ea.clone(), pa.clone(), None, "t");
                let meme = r.meme_son(eb, pb).is_some();
                if a == b {
                    reconnus.1 += 1;
                    reconnus.0 += meme as usize;
                } else if meme {
                    confusions += 1;
                    println!("confusion {a} / {b}");
                }
            }
        }
        println!(
            "même nature reconnue : {} sur {} paires",
            reconnus.0, reconnus.1
        );
        println!("{confusions} confusions sur {} sons", empreintes.len());
        assert!(
            confusions * 20 <= empreintes.len() * empreintes.len() / 2,
            "trop de confusions"
        );
    }
}
