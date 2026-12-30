//! N'importe quel modèle GGUF, par le serveur officiel de llama.cpp (`llama-server`).
//!
//! Le moteur d'Embryon écrit les conversations au format de Gemma 4 : un autre modèle y
//! serait désavantagé. Ici, chaque modèle reçoit **son propre** format, lu dans son fichier
//! GGUF, et les deux passent par le même programme, avec les mêmes questions, le même
//! budget de réflexion et le même contexte.
//!
//! Le serveur n'écoute que sur ce PC (127.0.0.1) et s'arrête avec l'examen. Le dialogue
//! HTTP est écrit à la main : Embryon n'embarque aucune bibliothèque capable d'aller sur
//! Internet.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use serde_json::{json, Value};

use crate::banque::Epreuve;
use crate::examen::{Conditions, Modele, Panne, Reponse};
use crate::juge;

/// Nom du programme sur ce système.
pub const PROGRAMME: &str = if cfg!(windows) {
    "llama-server.exe"
} else {
    "llama-server"
};

/// Réglages communs aux modèles comparés.
#[derive(Debug, Clone)]
pub struct Reglages {
    pub contexte: u32,
    pub reflexion: usize,
    pub temperature: f32,
    /// Où ranger le modèle.
    pub placement: Placement,
    /// Lecteur d'images du modèle (`mmproj`). Il reste en mémoire vive : à côté du modèle,
    /// il ne tient pas toujours sur la carte.
    pub images: Option<PathBuf>,
    /// Le serveur est arrêté si la mémoire vive libre de Windows descend sous ce seuil
    /// (octets) : le PC se figerait.
    pub ram_min: u64,
    /// Temps permis pour charger le modèle.
    pub chargement: Duration,
}

/// Où ranger un modèle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    /// llama.cpp répartit au mieux ce qui tient sur la carte.
    Auto,
    /// Tout sur la carte, sauf les experts des N premières couches, en mémoire vive.
    ExpertsEnRam(u32),
    /// Sans carte graphique.
    Processeur,
}

/// Un modèle servi par `llama-server`, arrêté quand cette valeur disparaît.
pub struct Serveur {
    processus: Arc<Mutex<Child>>,
    /// Levé pour arrêter la surveillance de la mémoire.
    fini: Arc<AtomicBool>,
    /// La surveillance a arrêté le serveur.
    ram_epuisee: Arc<AtomicBool>,
    /// Millisecondes passées à l'arrêt depuis le démarrage.
    arrets: Arc<AtomicU64>,
    adresse: SocketAddr,
    modele: PathBuf,
    reglages: Reglages,
    journal: PathBuf,
    version: String,
}

impl Serveur {
    /// Démarre le serveur et attend que le modèle soit chargé. `journal` reçoit ses messages.
    pub fn demarrer(
        programme: &Path,
        modele: &Path,
        reglages: Reglages,
        journal: &Path,
    ) -> Result<Self> {
        if !modele.is_file() {
            bail!("modèle introuvable : {}", modele.display());
        }
        // Port libre choisi par le système.
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?
            .local_addr()?
            .port();
        let sortie = std::fs::File::create(journal)
            .with_context(|| format!("création de {}", journal.display()))?;
        let mut c = Command::new(programme);
        c.arg("--model")
            .arg(modele)
            .args(["--host", "127.0.0.1", "--port", &port.to_string()])
            .args(["--ctx-size", &reglages.contexte.to_string()])
            .args([
                "--parallel",
                "1",
                "--cache-ram",
                "0",
                "--no-ui",
                "--offline",
            ])
            // Des copies du contexte gardées en mémoire vive ne servent à rien ici.
            .args(["--ctx-checkpoints", "0", "--load-mode", "none"])
            // Réglages mesurés sur la 6900 XT (16 Go) : le contexte y tient à côté du modèle.
            .args(["--batch-size", "256", "--ubatch-size", "256"])
            .args(["--flash-attn", "on"])
            .args(["--cache-type-k", "q8_0", "--cache-type-v", "q8_0"])
            .args(["--jinja", "--reasoning-format", "auto"])
            .args(["--reasoning-budget", &reglages.reflexion.to_string()])
            .args([
                "--reasoning",
                if reglages.reflexion > 0 { "on" } else { "off" },
            ]);
        if let Some(f) = &reglages.images {
            // Par défaut, llama.cpp réduit les images bien plus pour Gemma (280 morceaux) que
            // pour Qwen (2 116) : même finesse pour tous.
            c.arg("--mmproj")
                .arg(f)
                .args(["--no-mmproj-offload", "--image-max-tokens", "1120"]);
        }
        match reglages.placement {
            Placement::Auto => {}
            Placement::ExpertsEnRam(n) => {
                c.args(["--fit", "off", "--n-gpu-layers", "all"])
                    .args(["--n-cpu-moe", &n.to_string()]);
            }
            Placement::Processeur => {
                c.args(["--n-gpu-layers", "0"]);
            }
        }
        let processus = c
            .stdin(Stdio::null())
            .stdout(sortie.try_clone()?)
            .stderr(sortie)
            .spawn()
            .with_context(|| format!("démarrage de {}", programme.display()))?;
        let mut s = Self {
            processus: Arc::new(Mutex::new(processus)),
            fini: Arc::default(),
            ram_epuisee: Arc::default(),
            arrets: Arc::default(),
            adresse: SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
            modele: modele.to_path_buf(),
            reglages,
            journal: journal.to_path_buf(),
            version: String::new(),
        };
        s.surveiller_ram();
        let debut = Instant::now();
        loop {
            let arret = verrou(&s.processus).try_wait()?;
            if let Some(code) = arret {
                bail!("llama-server s'est arrêté ({code}) : {}", s.cause());
            }
            // 503 pendant le chargement, puis 200.
            if matches!(s.requete("GET", "/health", None), Ok((200, _))) {
                break;
            }
            if debut.elapsed() > s.reglages.chargement {
                bail!("modèle toujours pas chargé :\n{}", s.fin_du_journal());
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        let (_, infos) = s.requete("GET", "/props", None)?;
        s.version = infos["build_info"].as_str().unwrap_or("?").to_owned();
        s.surveiller_arrets();
        Ok(s)
    }

    /// Arrête le serveur avant que la mémoire vive ne soit épuisée.
    fn surveiller_ram(&self) {
        let (processus, fini, epuisee) = (
            Arc::clone(&self.processus),
            Arc::clone(&self.fini),
            Arc::clone(&self.ram_epuisee),
        );
        let minimum = self.reglages.ram_min;
        std::thread::spawn(move || {
            let mut s = sysinfo::System::new();
            while !fini.load(Ordering::SeqCst) {
                s.refresh_memory();
                if s.available_memory() < minimum {
                    epuisee.store(true, Ordering::SeqCst);
                    let _ = verrou(&processus).kill();
                    return;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        });
    }

    /// Mesure le temps où le serveur est suspendu (pause pour refroidir la carte). En marche, il
    /// répond à /health en quelques millisecondes, même en plein calcul.
    fn surveiller_arrets(&self) {
        let (fini, arrets, adresse) = (
            Arc::clone(&self.fini),
            Arc::clone(&self.arrets),
            self.adresse,
        );
        const PAS: Duration = Duration::from_millis(100);
        std::thread::spawn(move || {
            while !fini.load(Ordering::SeqCst) {
                let debut = Instant::now();
                std::thread::sleep(PAS);
                if echanger(adresse, "GET", "/health", None).is_err() {
                    continue;
                }
                let retard = debut.elapsed().saturating_sub(PAS);
                // Les pauses durent environ deux secondes.
                if retard > Duration::from_millis(500) {
                    arrets.fetch_add(retard.as_millis() as u64, Ordering::SeqCst);
                }
            }
        });
    }

    /// Pourquoi le serveur ne répond plus.
    fn cause(&self) -> String {
        if self.ram_epuisee.load(Ordering::SeqCst) {
            format!(
                "arrêté car il restait moins de {:.1} Go de mémoire vive libre",
                self.reglages.ram_min as f64 / f64::from(1 << 30)
            )
        } else {
            format!(
                "dernières lignes de son journal :\n{}",
                self.fin_du_journal()
            )
        }
    }

    fn fin_du_journal(&self) -> String {
        let t = std::fs::read(&self.journal).unwrap_or_default();
        let t = String::from_utf8_lossy(&t);
        let lignes: Vec<&str> = t.lines().collect();
        lignes[lignes.len().saturating_sub(15)..].join("\n")
    }

    fn requete(&self, methode: &str, chemin: &str, corps: Option<&Value>) -> Result<(u16, Value)> {
        echanger(self.adresse, methode, chemin, corps)
    }
}

fn echanger(
    adresse: SocketAddr,
    methode: &str,
    chemin: &str,
    corps: Option<&Value>,
) -> Result<(u16, Value)> {
    let mut flux = TcpStream::connect_timeout(&adresse, Duration::from_secs(5))?;
    flux.set_read_timeout(Some(Duration::from_secs(3600)))?;
    let corps = corps.map(Value::to_string).unwrap_or_default();
    write!(
        flux,
        "{methode} {chemin} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{corps}",
        corps.len()
    )?;
    let mut reponse = Vec::new();
    flux.read_to_end(&mut reponse)?;
    lire_reponse(&reponse)
}

/// Sépare le code et le corps JSON d'une réponse HTTP complète.
fn lire_reponse(octets: &[u8]) -> Result<(u16, Value)> {
    let fin = octets
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .context("réponse HTTP incomplète")?;
    let entete = String::from_utf8_lossy(&octets[..fin]).to_ascii_lowercase();
    let code = entete
        .split_whitespace()
        .nth(1)
        .and_then(|c| c.parse().ok())
        .context("réponse HTTP illisible")?;
    if entete.contains("transfer-encoding: chunked") {
        bail!("réponse HTTP en morceaux, non prévue");
    }
    let corps = &octets[fin + 4..];
    let json = serde_json::from_slice(corps).with_context(|| {
        let debut: String = String::from_utf8_lossy(corps).chars().take(200).collect();
        format!("réponse {code} inattendue : {debut}")
    })?;
    Ok((code, json))
}

fn verrou(p: &Mutex<Child>) -> MutexGuard<'_, Child> {
    p.lock().unwrap_or_else(|e| e.into_inner())
}

impl Drop for Serveur {
    fn drop(&mut self) {
        self.fini.store(true, Ordering::SeqCst);
        let mut p = verrou(&self.processus);
        let _ = p.kill();
        let _ = p.wait();
    }
}

impl Modele for Serveur {
    fn nom(&self) -> String {
        let f = self
            .modele
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        // Ne change que la vitesse, donc ne compte pas parmi les conditions.
        match self.reglages.placement {
            Placement::ExpertsEnRam(n) if n > 0 => format!("{f} ({n} couches d'experts en RAM)"),
            _ => f.into_owned(),
        }
    }

    fn conditions(&self) -> Conditions {
        Conditions {
            moteur: format!("llama-server {}", self.version),
            reflexion: self.reglages.reflexion,
            contexte: self.reglages.contexte,
            temperature: self.reglages.temperature,
            ..Conditions::default()
        }
    }

    fn repondre(&mut self, e: &Epreuve) -> Result<Reponse> {
        let contenu = if e.images.is_empty() {
            json!(e.consigne)
        } else {
            let mut v = Vec::new();
            for i in &e.images {
                if !i.legende.is_empty() {
                    v.push(json!({"type": "text", "text": i.legende}));
                }
                let url = format!("data:image/jpeg;base64,{}", i.jpeg);
                v.push(json!({"type": "image_url", "image_url": {"url": url}}));
            }
            v.push(json!({"type": "text", "text": e.consigne}));
            Value::Array(v)
        };
        let mut demande = json!({
            "messages": [
                {"role": "system", "content": e.famille.systeme()},
                {"role": "user", "content": contenu},
            ],
            "max_tokens": e.famille.max_tokens() + self.reglages.reflexion,
            "temperature": self.reglages.temperature,
            "top_p": 0.95,
            "seed": 42,
            "cache_prompt": false,
            "stream": false,
        });
        if !e.outils.is_empty() {
            demande["tools"] = json!(e.outils);
            demande["parallel_tool_calls"] = json!(true);
        }
        let debut = Instant::now();
        let arrets = self.arrets.load(Ordering::SeqCst);
        let (code, r) = self
            .requete("POST", "/v1/chat/completions", Some(&demande))
            .map_err(|e| {
                Panne(format!(
                    "llama-server ne répond plus ({e:#}) : {}",
                    self.cause()
                ))
            })?;
        if code != 200 {
            let m = r["error"]["message"].as_str().unwrap_or("refus");
            // 4xx : cette question est refusée (trop longue). 5xx : le calcul lui-même échoue.
            if code >= 500 {
                return Err(Panne(format!("llama-server : {m}. {}", self.cause())).into());
            }
            bail!("{m}");
        }
        let choix = &r["choices"][0];
        let mut texte = choix["message"]["content"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        if !e.outils.is_empty() {
            let appels: Vec<(String, Value)> = choix["message"]["tool_calls"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|a| {
                    let f = &a["function"];
                    // Les arguments arrivent en texte JSON ; illisibles, ils seront refusés.
                    let args = f["arguments"].as_str().unwrap_or("");
                    (
                        f["name"].as_str().unwrap_or_default().to_owned(),
                        serde_json::from_str(args).unwrap_or(Value::Null),
                    )
                })
                .collect();
            texte = juge::ecrire_appels(&appels, &texte);
        }
        let arrets = self.arrets.load(Ordering::SeqCst) - arrets;
        Ok(Reponse {
            texte,
            jetons: r["usage"]["completion_tokens"].as_u64().unwrap_or(0) as usize,
            duree: debut.elapsed().as_secs_f64(),
            lecture: r["timings"]["prompt_ms"].as_f64().unwrap_or(0.0) / 1000.0,
            pause: arrets as f64 / 1000.0,
            coupee: choix["finish_reason"] == "length",
            ..Reponse::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reponses_http() {
        let (c, v) =
            lire_reponse(b"HTTP/1.1 200 OK\r\nContent-Length: 12\r\n\r\n{\"ok\": true}").unwrap();
        assert_eq!((c, &v["ok"]), (200, &Value::Bool(true)));
        assert!(lire_reponse(b"HTTP/1.1 200 OK\r\n").is_err());
        assert!(
            lire_reponse(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\n{}").is_err()
        );
    }
}
