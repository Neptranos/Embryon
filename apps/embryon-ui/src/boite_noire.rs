//! Boîte noire : ce qui s'est passé, en chiffres, pour chercher après coup une lenteur, une
//! chauffe ou une panne.
//!
//! `journaux/boite-noire.jsonl`, une ligne par fait, lisible par Jérémie avant de le donner.
//! **Jamais de texte venu d'ailleurs** : ni message, ni souvenir, ni page, ni nom de fichier, ni
//! message d'erreur (il peut en citer). Tout ce qui est écrit ici est un nombre, un mot choisi
//! dans ce fichier, ou un lieu du code. Rien ne part tout seul.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use embryon_core::adl::PointChaud;
use embryon_runtime::agent::Event;
use serde_json::{json, Value};

/// Au-delà, le fichier précédent est remplacé. Un mois sans aucun repos (43 200 relevés de 250
/// octets, 500 réponses par jour) fait 15 Mo : le fichier plein, toujours gardé, le couvre seul.
const TAILLE_MAX: u64 = 20 << 20;
/// La même alerte, au même endroit, ne revient pas avant ce temps : une panne en boucle
/// chasserait tout le reste.
const REDITE: Duration = Duration::from_secs(60);
/// Entre deux relevés des capteurs.
const PAS: Duration = Duration::from_secs(10);
/// Relevés par ligne quand elle travaille (une minute), et au repos (dix minutes).
const ACTIVE: u32 = 6;
const REPOS: u32 = 60;
const MO: usize = 1 << 20;

static BOITE: OnceLock<Boite> = OnceLock::new();

struct Boite {
    fichier: Mutex<Ouvert>,
    etat: Mutex<Suivi>,
}

struct Ouvert {
    chemin: PathBuf,
    f: File,
    taille: u64,
}

#[derive(Default)]
struct Suivi {
    /// Message en cours, et son premier mot.
    debut: Option<Instant>,
    premier: Option<f64>,
    /// Elle a travaillé depuis la dernière ligne.
    active: bool,
    /// Dernière fois de chaque alerte, par son lieu.
    alertes: HashMap<String, Instant>,
}

impl Suivi {
    fn neuve(&mut self, lieu: &str) -> bool {
        if (self.alertes.get(lieu)).is_some_and(|t| t.elapsed() < REDITE) {
            return false;
        }
        self.alertes.insert(lieu.to_owned(), Instant::now());
        true
    }
}

pub fn fichier(home: &Path) -> PathBuf {
    home.join("journaux").join("boite-noire.jsonl")
}

impl Ouvert {
    fn new(home: &Path) -> std::io::Result<Self> {
        let chemin = fichier(home);
        if let Some(d) = chemin.parent() {
            fs::create_dir_all(d)?;
        }
        let f = OpenOptions::new().create(true).append(true).open(&chemin)?;
        let taille = f.metadata()?.len();
        Ok(Self { chemin, f, taille })
    }

    /// Une ligne, d'un seul coup et sans tampon : une panne ne coupe que la dernière.
    fn ecrire(&mut self, ligne: &Value) -> std::io::Result<()> {
        if self.taille > TAILLE_MAX {
            fs::rename(&self.chemin, self.chemin.with_extension("ancien.jsonl"))?;
            self.f = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.chemin)?;
            self.taille = 0;
        }
        let l = format!("{ligne}\n");
        self.taille += l.len() as u64;
        self.f.write_all(l.as_bytes())
    }
}

/// La dernière fois s'est-elle terminée normalement ? Vrai aussi s'il n'y en a pas eu.
fn bien_fermee(chemin: &Path) -> bool {
    let lire = || -> std::io::Result<String> {
        let mut f = File::open(chemin)?;
        let debut = f.metadata()?.len().saturating_sub(200);
        f.seek(SeekFrom::Start(debut))?;
        let mut v = Vec::new();
        f.read_to_end(&mut v)?;
        Ok(String::from_utf8_lossy(&v).into_owned())
    };
    match lire() {
        Ok(t) => t
            .trim_end()
            .lines()
            .last()
            .is_none_or(|l| l.contains("\"quoi\":\"fin\"")),
        Err(_) => true,
    }
}

fn noter(quoi: &'static str, mut valeurs: Value) {
    let Some(b) = BOITE.get() else { return };
    valeurs["t"] = chrono::Local::now()
        .format("%Y-%m-%dT%H:%M:%S")
        .to_string()
        .into();
    valeurs["quoi"] = quoi.into();
    let mut f = b.fichier.lock().unwrap_or_else(|e| e.into_inner());
    let _ = f.ecrire(&valeurs);
}

/// Commence la boîte noire, et note si la dernière fois a fini par une panne.
pub fn demarrer(home: &Path) {
    let bien = bien_fermee(&fichier(home));
    let Ok(f) = Ouvert::new(home) else { return };
    let boite = Boite {
        fichier: Mutex::new(f),
        etat: Mutex::default(),
    };
    if BOITE.set(boite).is_err() {
        return;
    }
    noter(
        "demarrage",
        json!({ "version": env!("CARGO_PKG_VERSION"), "derniere_fois_bien_fermee": bien }),
    );
    let _ = std::thread::Builder::new()
        .name("embryon-boite-noire".into())
        .spawn(relever);
}

/// Plus haut et plus bas d'un capteur entre deux lignes.
#[derive(Default, Clone, Copy)]
struct Bornes(Option<(i64, i64)>);

impl Bornes {
    fn voir(&mut self, v: Option<i64>) {
        if let Some(v) = v {
            let (a, b) = self.0.unwrap_or((v, v));
            self.0 = Some((a.min(v), b.max(v)));
        }
    }

    fn valeur(self) -> Value {
        self.0.map_or(Value::Null, |(a, b)| json!([a, b]))
    }
}

fn relever() {
    let carte = PointChaud::ouvrir();
    let mut b = [Bornes::default(); 6];
    let mut n = 0;
    loop {
        std::thread::sleep(PAS);
        let m = carte.as_ref().map(|c| c.mesurer()).unwrap_or_default();
        let mo = |o: Option<usize>| o.map(|o| (o / MO) as i64);
        let lus = [
            m.point_chaud.map(i64::from),
            m.watts.map(i64::from),
            m.frequence.map(i64::from),
            m.ventilateurs.map(i64::from),
            mo(embryon_core::carte::occupee()),
            mo(embryon_llm::ram_libre()),
        ];
        for (b, v) in b.iter_mut().zip(lus) {
            b.voir(v);
        }
        // Un pic dure moins d'une seconde : la garde de chaleur, elle, l'a vu.
        b[0].voir(embryon_llm::chaleur::pic_recent().map(i64::from));
        n += 1;
        let active = {
            let Some(boite) = BOITE.get() else { return };
            let mut e = boite.etat.lock().unwrap_or_else(|e| e.into_inner());
            let active = e.active || e.debut.is_some();
            if n >= ACTIVE {
                e.active = false;
            }
            active
        };
        if n >= REPOS || (n >= ACTIVE && active) {
            noter(
                "releve",
                json!({
                    "secondes": n as u64 * PAS.as_secs(),
                    "active": active,
                    "point_chaud": b[0].valeur(),
                    "watts": b[1].valeur(),
                    "mhz": b[2].valeur(),
                    "ventilateurs": b[3].valeur(),
                    "carte_mo": b[4].valeur(),
                    "ram_libre_mo": b[5].valeur(),
                }),
            );
            b = Default::default();
            n = 0;
        }
    }
}

/// Un nom d'outil est pris dans une liste ; un nom inventé par le modèle pourrait dire autre chose.
fn outil(nom: &str, ok: bool) -> &str {
    if ok {
        nom
    } else {
        "?"
    }
}

/// Ce qu'un fait de l'agent laisse ici : des chiffres, jamais ses textes.
fn resumer(e: &Event, s: &mut Suivi) -> Option<(&'static str, Value)> {
    let depuis = |s: &Suivi| {
        s.debut
            .map(|d| (d.elapsed().as_secs_f64() * 10.0).round() / 10.0)
    };
    match e {
        Event::Debut { .. } | Event::Suite { .. } => {
            (s.debut, s.premier, s.active) = (Some(Instant::now()), None, true);
            None
        }
        Event::Token { .. } => {
            if s.premier.is_none() {
                s.premier = depuis(s);
            }
            None
        }
        Event::Answer {
            prompt_tokens,
            prompt_tps,
            gen_tps,
            ctx_used,
            ctx_max,
            memories_used,
            interrompue,
            ..
        } => {
            let v = json!({
                "secondes": depuis(s),
                "premier_mot_s": s.premier,
                "tokens_lus": prompt_tokens,
                "lecture_tps": prompt_tps.round(),
                "ecriture_tps": gen_tps.round(),
                "contexte": [ctx_used, ctx_max],
                "souvenirs": memories_used,
                "interrompue": interrompue,
            });
            s.debut = None;
            Some(("reponse", v))
        }
        Event::Echec { .. } => {
            let v = json!({ "secondes": depuis(s) });
            s.debut = None;
            Some(("echec", v))
        }
        Event::Error { .. } => Some(("erreur", json!({}))),
        Event::ToolDone { name, ok, .. } => {
            s.active = true;
            Some(("outil", json!({ "nom": outil(name, *ok), "ok": ok })))
        }
        Event::Chaleur { etat } => Some(("chaleur", json!({ "etat": etat }))),
        Event::Closed { .. } => Some(("fin", json!({}))),
        _ => None,
    }
}

/// À appeler pour chaque fait de l'agent.
pub fn evenement(e: &Event) {
    let Some(b) = BOITE.get() else { return };
    let r = resumer(e, &mut b.etat.lock().unwrap_or_else(|e| e.into_inner()));
    if let Some((quoi, v)) = r {
        noter(quoi, v);
    }
}

/// Fin de chemin d'un fichier source : le début dirait où le programme a été compilé.
fn lieu(fichier: &str, ligne: u32) -> String {
    let v: Vec<&str> = fichier.rsplit(['/', '\\']).take(2).collect();
    let v: Vec<&str> = v.into_iter().rev().collect();
    format!("{}:{ligne}", v.join("/"))
}

pub fn panne(fichier: &str, ligne: u32) {
    noter("panne", json!({ "lieu": lieu(fichier, ligne) }));
}

/// Chaque alerte du programme laisse son lieu dans le code, sans son message.
pub struct Alertes;

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Alertes {
    fn on_event(&self, e: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        let m = e.metadata();
        if *m.level() <= tracing::Level::WARN {
            let lieu = lieu(m.file().unwrap_or("?"), m.line().unwrap_or(0));
            let Some(b) = BOITE.get() else { return };
            // Une alerte émise pendant que l'état est tenu ne doit pas bloquer le programme.
            let neuve = b.etat.try_lock().map_or(true, |mut s| s.neuve(&lieu));
            if !neuve {
                return;
            }
            noter(
                "alerte",
                json!({
                    "niveau": m.level().as_str(),
                    "lieu": lieu,
                }),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rien_de_ses_mots() {
        let secret = "SECRET";
        let mut s = Suivi::default();
        let faits = [
            Event::Debut { id: 1 },
            Event::Token {
                text: secret.into(),
            },
            Event::ToolDone {
                name: secret.into(),
                ok: false,
                resume: secret.into(),
            },
            Event::ToolDone {
                name: "chercher_web".into(),
                ok: true,
                resume: secret.into(),
            },
            Event::Answer {
                text: secret.into(),
                prompt_tokens: 12,
                prompt_tps: 800.0,
                gen_tps: 60.4,
                ctx_used: 900,
                ctx_max: 32_768,
                memories_used: 2,
                extracts_used: 0,
                question: secret.into(),
                expert: Some(secret.into()),
                id: 1,
                interrompue: false,
            },
            Event::Error {
                message: secret.into(),
            },
            Event::Echec {
                id: 1,
                message: secret.into(),
            },
            Event::Closed {
                retained: vec![secret.into()],
            },
        ];
        let v: Vec<_> = faits.iter().filter_map(|e| resumer(e, &mut s)).collect();
        let quoi: Vec<_> = v.iter().map(|(q, _)| *q).collect();
        assert_eq!(
            quoi,
            ["outil", "outil", "reponse", "erreur", "echec", "fin"]
        );
        assert!(!format!("{v:?}").contains(secret));
        assert_eq!(v[1].1["nom"], "chercher_web");
        assert_eq!(v[2].1["ecriture_tps"], 60.0);
        assert!(v[2].1["premier_mot_s"].is_number());
        assert!(s.neuve("a:1") && !s.neuve("a:1") && s.neuve("a:2"));
        assert_eq!(lieu(r"C:\Users\moi\x\src\a.rs", 3), "src/a.rs:3");
    }

    #[test]
    fn bornee_et_lisible_apres_une_panne() {
        let d = std::env::temp_dir().join(format!("embryon-boite-{}", std::process::id()));
        let c = fichier(&d);
        assert!(bien_fermee(&c));
        let mut o = Ouvert::new(&d).unwrap();
        o.ecrire(&json!({ "quoi": "fin" })).unwrap();
        assert!(bien_fermee(&c));
        o.ecrire(&json!({ "quoi": "releve" })).unwrap();
        assert!(!bien_fermee(&c));
        o.taille = TAILLE_MAX + 1;
        o.ecrire(&json!({ "quoi": "releve" })).unwrap();
        assert!(c.with_extension("ancien.jsonl").is_file());
        assert_eq!(fs::read_to_string(&c).unwrap().lines().count(), 1);
        drop(o);
        let _ = fs::remove_dir_all(d);
    }
}
