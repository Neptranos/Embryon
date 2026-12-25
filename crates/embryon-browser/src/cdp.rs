//! Client minimal du protocole DevTools de Chromium (CDP), synchrone.
//!
//! Un fil d'entrée-sortie possède la connexion WebSocket (locale, 127.0.0.1) :
//! il envoie les commandes en attente puis lit les messages, avec un délai de
//! lecture court. Les réponses sont rendues à l'appelant par identifiant ; les
//! événements sont diffusés aux abonnés.
//!
//! Écrit à la main plutôt qu'avec `chromiumoxide` : quelques commandes suffisent,
//! sans moteur asynchrone ni des milliers de types générés à compiler.

use std::collections::HashMap;
use std::net::TcpStream;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use tungstenite::{Message, WebSocket};

/// Événement CDP.
#[derive(Debug, Clone)]
pub struct CdpEvent {
    /// Nom, par exemple `Page.loadEventFired`.
    pub method: String,
    /// Paramètres.
    pub params: Value,
    /// Session (onglet) d'origine.
    pub session_id: Option<String>,
}

type Pending = Arc<Mutex<HashMap<u64, Sender<Result<Value>>>>>;
type Subscribers = Arc<Mutex<Vec<Sender<CdpEvent>>>>;

/// Connexion CDP au navigateur.
pub struct Cdp {
    out: Sender<String>,
    next_id: AtomicU64,
    pending: Pending,
    subscribers: Subscribers,
    closed: Arc<std::sync::atomic::AtomicBool>,
    timeout: Duration,
}

impl Cdp {
    /// Se connecte à l'adresse `ws://127.0.0.1:PORT/devtools/browser/…`.
    pub fn connect(ws_url: &str) -> Result<Self> {
        let rest = ws_url
            .strip_prefix("ws://")
            .ok_or_else(|| anyhow!("adresse DevTools inattendue : {ws_url}"))?;
        let host = rest.split('/').next().unwrap_or_default();
        if !(host.starts_with("127.0.0.1:") || host.starts_with("localhost:")) {
            bail!("le pilotage du navigateur doit rester local : {ws_url}");
        }
        let stream = TcpStream::connect(host).with_context(|| format!("connexion à {host}"))?;
        stream.set_nodelay(true).ok();
        let (ws, _) = tungstenite::client::client(ws_url, stream)
            .map_err(|e| anyhow!("poignée de main WebSocket : {e}"))?;
        ws.get_ref()
            .set_read_timeout(Some(Duration::from_millis(20)))
            .context("délai de lecture")?;

        let (out_tx, out_rx) = channel::<String>();
        let pending: Pending = Arc::default();
        let subscribers: Subscribers = Arc::default();
        let closed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        {
            let pending = pending.clone();
            let subscribers = subscribers.clone();
            let closed = closed.clone();
            std::thread::Builder::new()
                .name("embryon-cdp".into())
                .spawn(move || io_loop(ws, out_rx, pending, subscribers, closed))
                .context("fil CDP")?;
        }
        Ok(Self {
            out: out_tx,
            next_id: AtomicU64::new(1),
            pending,
            subscribers,
            closed,
            timeout: Duration::from_secs(30),
        })
    }

    /// La connexion est-elle fermée (navigateur quitté) ?
    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    /// Reçoit désormais tous les événements.
    pub fn subscribe(&self) -> Receiver<CdpEvent> {
        let (tx, rx) = channel();
        self.subscribers.lock().expect("abonnés").push(tx);
        rx
    }

    /// Envoie une commande et attend sa réponse.
    pub fn call(&self, method: &str, params: Value, session: Option<&str>) -> Result<Value> {
        self.call_timeout(method, params, session, self.timeout)
    }

    /// Comme [`call`](Self::call), avec un délai donné.
    pub fn call_timeout(
        &self,
        method: &str,
        params: Value,
        session: Option<&str>,
        timeout: Duration,
    ) -> Result<Value> {
        if self.is_closed() {
            bail!("le navigateur est fermé");
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let mut msg = json!({"id": id, "method": method, "params": params});
        if let Some(s) = session {
            msg["sessionId"] = json!(s);
        }
        let (tx, rx) = channel();
        self.pending.lock().expect("attente").insert(id, tx);
        self.out
            .send(msg.to_string())
            .map_err(|_| anyhow!("le navigateur est fermé"))?;
        match rx.recv_timeout(timeout) {
            Ok(r) => r.with_context(|| method.to_owned()),
            Err(RecvTimeoutError::Timeout) => {
                self.pending.lock().expect("attente").remove(&id);
                bail!("{method} : pas de réponse du navigateur en {timeout:?}")
            }
            Err(RecvTimeoutError::Disconnected) => bail!("le navigateur est fermé"),
        }
    }

    /// Envoie une commande sans attendre la réponse (accusés de réception…).
    pub fn send(&self, method: &str, params: Value, session: Option<&str>) {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let mut msg = json!({"id": id, "method": method, "params": params});
        if let Some(s) = session {
            msg["sessionId"] = json!(s);
        }
        let _ = self.out.send(msg.to_string());
    }
}

fn io_loop(
    mut ws: WebSocket<TcpStream>,
    out_rx: Receiver<String>,
    pending: Pending,
    subscribers: Subscribers,
    closed: Arc<std::sync::atomic::AtomicBool>,
) {
    loop {
        // 1. Envoyer ce qui attend.
        loop {
            match out_rx.try_recv() {
                Ok(text) => {
                    if ws.send(Message::text(text)).is_err() {
                        return finish(&pending, &subscribers, &closed);
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    let _ = ws.close(None);
                    return finish(&pending, &subscribers, &closed);
                }
            }
        }
        // 2. Lire (délai court).
        match ws.read() {
            Ok(Message::Text(text)) => dispatch(text.as_str(), &pending, &subscribers),
            Ok(Message::Close(_)) => return finish(&pending, &subscribers, &closed),
            Ok(_) => {}
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => return finish(&pending, &subscribers, &closed),
        }
    }
}

fn finish(pending: &Pending, subscribers: &Subscribers, closed: &std::sync::atomic::AtomicBool) {
    closed.store(true, Ordering::SeqCst);
    // Les abonnés voient la fin du flux d'événements.
    subscribers.lock().expect("abonnés").clear();
    for (_, tx) in pending.lock().expect("attente").drain() {
        let _ = tx.send(Err(anyhow!("le navigateur est fermé")));
    }
}

fn dispatch(text: &str, pending: &Pending, subscribers: &Subscribers) {
    let Ok(v) = serde_json::from_str::<Value>(text) else {
        return;
    };
    if let Some(id) = v.get("id").and_then(Value::as_u64) {
        if let Some(tx) = pending.lock().expect("attente").remove(&id) {
            let r = match v.get("error") {
                Some(err) => Err(anyhow!(
                    "erreur du navigateur : {}",
                    err.get("message").and_then(Value::as_str).unwrap_or("?")
                )),
                None => Ok(v.get("result").cloned().unwrap_or(Value::Null)),
            };
            let _ = tx.send(r);
        }
        return;
    }
    if let Some(method) = v.get("method").and_then(Value::as_str) {
        let ev = CdpEvent {
            method: method.to_owned(),
            params: v.get("params").cloned().unwrap_or(Value::Null),
            session_id: v
                .get("sessionId")
                .and_then(Value::as_str)
                .map(str::to_owned),
        };
        subscribers
            .lock()
            .expect("abonnés")
            .retain(|tx| tx.send(ev.clone()).is_ok());
    }
}
