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
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use serde_json::{json, Value};

use crate::banque::Famille;
use crate::examen::{Conditions, Modele, Reponse};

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
    /// Couches sur la carte ; `None` : llama.cpp répartit au mieux ce qui tient.
    pub couches: Option<u32>,
    /// Temps permis pour charger le modèle.
    pub chargement: Duration,
}

/// Un modèle servi par `llama-server`, arrêté quand cette valeur disparaît.
pub struct Serveur {
    processus: Child,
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
            .args(["--jinja", "--reasoning-format", "auto"])
            .args(["--reasoning-budget", &reglages.reflexion.to_string()])
            .args([
                "--reasoning",
                if reglages.reflexion > 0 { "on" } else { "off" },
            ]);
        if let Some(n) = reglages.couches {
            c.args(["--n-gpu-layers", &n.to_string()]);
        }
        let processus = c
            .stdin(Stdio::null())
            .stdout(sortie.try_clone()?)
            .stderr(sortie)
            .spawn()
            .with_context(|| format!("démarrage de {}", programme.display()))?;
        let mut s = Self {
            processus,
            adresse: SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
            modele: modele.to_path_buf(),
            reglages,
            journal: journal.to_path_buf(),
            version: String::new(),
        };
        let debut = Instant::now();
        loop {
            if let Some(code) = s.processus.try_wait()? {
                bail!(
                    "llama-server s'est arrêté ({code}) :\n{}",
                    s.fin_du_journal()
                );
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
        Ok(s)
    }

    fn fin_du_journal(&self) -> String {
        let t = std::fs::read(&self.journal).unwrap_or_default();
        let t = String::from_utf8_lossy(&t);
        let lignes: Vec<&str> = t.lines().collect();
        lignes[lignes.len().saturating_sub(15)..].join("\n")
    }

    fn requete(&self, methode: &str, chemin: &str, corps: Option<&Value>) -> Result<(u16, Value)> {
        let mut flux = TcpStream::connect_timeout(&self.adresse, Duration::from_secs(5))?;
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

impl Drop for Serveur {
    fn drop(&mut self) {
        let _ = self.processus.kill();
        let _ = self.processus.wait();
    }
}

impl Modele for Serveur {
    fn nom(&self) -> String {
        self.modele
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }

    fn conditions(&self) -> Conditions {
        Conditions {
            moteur: format!("llama-server {}", self.version),
            reflexion: self.reglages.reflexion,
            contexte: self.reglages.contexte,
            temperature: self.reglages.temperature,
        }
    }

    fn repondre(&mut self, famille: Famille, consigne: &str) -> Result<Reponse> {
        let debut = Instant::now();
        let (code, r) = self
            .requete(
                "POST",
                "/v1/chat/completions",
                Some(&json!({
                    "messages": [
                        {"role": "system", "content": famille.systeme()},
                        {"role": "user", "content": consigne},
                    ],
                    "max_tokens": famille.max_tokens() + self.reglages.reflexion,
                    "temperature": self.reglages.temperature,
                    "top_p": 0.95,
                    "seed": 42,
                    "cache_prompt": false,
                    "stream": false,
                })),
            )
            .with_context(|| format!("llama-server ne répond plus :\n{}", self.fin_du_journal()))?;
        if code != 200 {
            bail!("{}", r["error"]["message"].as_str().unwrap_or("refus"));
        }
        let choix = &r["choices"][0];
        Ok(Reponse {
            texte: choix["message"]["content"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            jetons: r["usage"]["completion_tokens"].as_u64().unwrap_or(0) as usize,
            duree: debut.elapsed().as_secs_f64(),
            coupee: choix["finish_reason"] == "length",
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
