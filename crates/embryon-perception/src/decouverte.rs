//! Découverte des appareils autour du PC, sans rien piloter : Bluetooth basse
//! consommation, réseau local (mDNS/DNS-SD et SSDP/UPnP), ports série, USB.
//! Embryon s'en sert pour savoir à quoi elle pourrait se connecter.
//! Rien ne sort du réseau local.

use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::time::{Duration, Instant};

use serde::Serialize;

/// Un appareil découvert.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Appareil {
    /// `bluetooth`, `reseau`, `serie`, `usb`.
    pub famille: String,
    /// Nom lisible.
    pub nom: String,
    /// Identifiant stable (adresse Bluetooth, hôte:port, port série, vid:pid…).
    pub id: String,
    /// Détails utiles pour s'y connecter (services, fabricant…).
    pub detail: String,
}

/// Types de services mDNS courants en domotique et multimédia.
const SERVICES_MDNS: &[&str] = &[
    "_http._tcp.local.",
    "_hap._tcp.local.",
    "_googlecast._tcp.local.",
    "_airplay._tcp.local.",
    "_raop._tcp.local.",
    "_spotify-connect._tcp.local.",
    "_ipp._tcp.local.",
    "_printer._tcp.local.",
    "_mqtt._tcp.local.",
    "_hue._tcp.local.",
    "_esphomelib._tcp.local.",
    "_home-assistant._tcp.local.",
    "_matter._tcp.local.",
    "_matterc._udp.local.",
    "_shelly._tcp.local.",
    "_sonos._tcp.local.",
    "_elg._tcp.local.",
    "_wled._tcp.local.",
    "_arduino._tcp.local.",
    "_ssh._tcp.local.",
    "_smb._tcp.local.",
];

/// Cherche les appareils pendant `duree` (Bluetooth et réseau en parallèle).
pub fn decouvrir(duree: Duration) -> Vec<Appareil> {
    let bt = std::thread::spawn(move || bluetooth(duree));
    let md = std::thread::spawn(move || mdns(duree));
    let ss = std::thread::spawn(move || ssdp(duree));
    let mut tous = serie();
    tous.extend(
        crate::accessoires::lister()
            .into_iter()
            .filter(|a| a.famille == "usb")
            .map(|a| Appareil {
                famille: a.famille,
                id: a.detail.clone(),
                nom: a.nom,
                detail: a.detail,
            }),
    );
    for h in [bt, md, ss] {
        tous.extend(h.join().unwrap_or_default());
    }
    tous.sort();
    tous.dedup();
    tous
}

fn serie() -> Vec<Appareil> {
    serialport::available_ports()
        .unwrap_or_default()
        .into_iter()
        .map(|p| {
            let (nom, detail) = match &p.port_type {
                serialport::SerialPortType::UsbPort(u) => (
                    u.product.clone().unwrap_or_else(|| "Port série USB".into()),
                    format!(
                        "USB {:04x}:{:04x} {}",
                        u.vid,
                        u.pid,
                        u.manufacturer.clone().unwrap_or_default()
                    ),
                ),
                serialport::SerialPortType::BluetoothPort => {
                    ("Port série Bluetooth".into(), String::new())
                }
                _ => ("Port série".into(), String::new()),
            };
            Appareil {
                famille: "serie".into(),
                nom,
                id: p.port_name,
                detail,
            }
        })
        .collect()
}

fn mdns(duree: Duration) -> Vec<Appareil> {
    let Ok(d) = mdns_sd::ServiceDaemon::new() else {
        return Vec::new();
    };
    let recepteurs: Vec<_> = SERVICES_MDNS
        .iter()
        .filter_map(|t| d.browse(t).ok().map(|r| (*t, r)))
        .collect();
    let fin = Instant::now() + duree;
    let mut vus: BTreeMap<String, Appareil> = BTreeMap::new();
    while Instant::now() < fin {
        let mut rien = true;
        for (t, r) in &recepteurs {
            while let Ok(ev) = r.try_recv() {
                rien = false;
                if let mdns_sd::ServiceEvent::ServiceResolved(info) = ev {
                    let adresse = info
                        .get_addresses()
                        .iter()
                        .next()
                        .map(|a| a.to_string())
                        .unwrap_or_default();
                    let id = format!("{adresse}:{}", info.get_port());
                    let proprietes: Vec<String> = info
                        .get_properties()
                        .iter()
                        .take(6)
                        .map(|p| p.to_string())
                        .collect();
                    let nom = info
                        .get_fullname()
                        .trim_end_matches(t)
                        .trim_end_matches('.')
                        .to_string();
                    vus.entry(id.clone()).or_insert(Appareil {
                        famille: "reseau".into(),
                        nom,
                        id,
                        detail: format!(
                            "service {} ; {}",
                            t.trim_end_matches(".local."),
                            proprietes.join(" ")
                        ),
                    });
                }
            }
        }
        if rien {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    let _ = d.shutdown();
    vus.into_values().collect()
}

fn ssdp(duree: Duration) -> Vec<Appareil> {
    let Ok(s) = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0)) else {
        return Vec::new();
    };
    let _ = s.set_read_timeout(Some(Duration::from_millis(200)));
    let requete = "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: ssdp:all\r\n\r\n";
    let _ = s.send_to(requete.as_bytes(), "239.255.255.250:1900");
    let fin = Instant::now() + duree;
    let mut vus: BTreeMap<String, Appareil> = BTreeMap::new();
    let mut buf = [0u8; 2048];
    while Instant::now() < fin {
        let Ok((n, de)) = s.recv_from(&mut buf) else {
            continue;
        };
        let texte = String::from_utf8_lossy(&buf[..n]);
        let entete = |nom: &str| {
            texte.lines().find_map(|l| {
                let (k, v) = l.split_once(':')?;
                k.trim()
                    .eq_ignore_ascii_case(nom)
                    .then(|| v.trim().to_string())
            })
        };
        let ip = de.ip().to_string();
        let a = vus.entry(ip.clone()).or_insert(Appareil {
            famille: "reseau".into(),
            nom: entete("SERVER").unwrap_or_else(|| "Appareil UPnP".into()),
            id: ip,
            detail: String::new(),
        });
        if let Some(st) = entete("ST") {
            if !a.detail.contains(&st) && a.detail.len() < 400 {
                if !a.detail.is_empty() {
                    a.detail.push_str(" ; ");
                }
                a.detail.push_str(&st);
            }
        }
        if let Some(l) = entete("LOCATION") {
            if !a.detail.contains("description ") {
                a.detail = format!("description {l} ; {}", a.detail);
            }
        }
    }
    vus.into_values().collect()
}

#[cfg(windows)]
fn bluetooth(duree: Duration) -> Vec<Appareil> {
    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
    {
        Ok(r) => r,
        Err(_) => return Vec::new(),
    };
    rt.block_on(async move {
        use btleplug::api::{Central, Manager as _, Peripheral as _, ScanFilter};
        let Ok(m) = btleplug::platform::Manager::new().await else {
            return Vec::new();
        };
        let Some(adaptateur) = m.adapters().await.ok().and_then(|a| a.into_iter().next()) else {
            return Vec::new();
        };
        if adaptateur.start_scan(ScanFilter::default()).await.is_err() {
            return Vec::new();
        }
        tokio::time::sleep(duree).await;
        let _ = adaptateur.stop_scan().await;
        let mut out = Vec::new();
        for p in adaptateur.peripherals().await.unwrap_or_default() {
            let Ok(Some(props)) = p.properties().await else {
                continue;
            };
            let services: Vec<String> = props
                .services
                .iter()
                .take(4)
                .map(|u| u.to_string())
                .collect();
            out.push(Appareil {
                famille: "bluetooth".into(),
                nom: props
                    .local_name
                    .clone()
                    .unwrap_or_else(|| "Appareil Bluetooth sans nom".into()),
                id: props.address.to_string(),
                detail: format!(
                    "signal {} dBm ; services {} ; fabricants {:?}",
                    props
                        .rssi
                        .map(|r| r.to_string())
                        .unwrap_or_else(|| "?".into()),
                    services.join(", "),
                    props.manufacturer_data.keys().collect::<Vec<_>>()
                ),
            });
        }
        out
    })
}

#[cfg(not(windows))]
fn bluetooth(_duree: Duration) -> Vec<Appareil> {
    Vec::new()
}
