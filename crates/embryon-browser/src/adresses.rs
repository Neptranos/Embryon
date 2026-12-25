//! Adresses du réseau de la maison : la box, l'imprimante, les services du PC lui-même.
//!
//! Embryon n'a rien à y faire quand elle navigue seule : une page web piégée pourrait
//! l'y envoyer (réglages de la box, port de pilotage du navigateur…). Jérémie, lui, peut
//! y aller depuis le panneau.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};

/// Interfaces de box jointes par une adresse publique (la box répond à la place du site).
const BOX_PUBLIQUES: &[&str] = &["mafreebox.freebox.fr", "mafreebox.free.fr", "fritz.box"];

/// Fins de noms réservées aux réseaux locaux.
const FINS_LOCALES: &[&str] = &[
    ".localhost",
    ".local",
    ".lan",
    ".home",
    ".internal",
    ".intranet",
    ".home.arpa",
];

fn v4_locale(a: Ipv4Addr) -> bool {
    let [x, y, z, _] = a.octets();
    a.is_loopback()
        || a.is_private()
        || a.is_link_local()
        || a.is_broadcast()
        || a.is_multicast()
        || x == 0
        || (x == 100 && (64..128).contains(&y))
        || (x == 192 && y == 0 && z == 0)
        || (x == 198 && (18..20).contains(&y))
        || x >= 240
}

fn v6_locale(a: Ipv6Addr) -> bool {
    if let Some(v4) = a.to_ipv4() {
        // ::1, ::, ::a.b.c.d et ::ffff:a.b.c.d
        return a.is_loopback() || v4_locale(v4);
    }
    let s = a.segments();
    // 64:ff9b::/96 (NAT64) et 2002::/16 (6to4) transportent une adresse IPv4.
    let v4 = |h: u16, b: u16| Ipv4Addr::from((u32::from(h) << 16) | u32::from(b));
    (s[0] & 0xfe00) == 0xfc00
        || (s[0] & 0xffc0) == 0xfe80
        || a.is_multicast()
        || (s[0] == 0x64 && s[1] == 0xff9b && v4_locale(v4(s[6], s[7])))
        || (s[0] == 0x2002 && v4_locale(v4(s[1], s[2])))
}

/// Cette adresse IP est-elle sur le PC ou le réseau local ?
pub fn ip_locale(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => v4_locale(a),
        IpAddr::V6(a) => v6_locale(a),
    }
}

/// IPv4 sous toutes les formes acceptées par les navigateurs : `127.1`, `2130706433`,
/// `0x7f.0.0.1`, `0177.0.0.1`…
fn ipv4_large(hote: &str) -> Option<Ipv4Addr> {
    let parties: Vec<&str> = hote.split('.').collect();
    if parties.len() > 4 {
        return None;
    }
    let mut n = Vec::new();
    for p in &parties {
        let v = if let Some(h) = p.strip_prefix("0x") {
            if h.is_empty() {
                0
            } else {
                u64::from_str_radix(h, 16).ok()?
            }
        } else if p.len() > 1 && p.starts_with('0') {
            u64::from_str_radix(p, 8).ok()?
        } else {
            p.parse::<u64>().ok()?
        };
        n.push(v);
    }
    let (derniere, debut) = n.split_last()?;
    if debut.iter().any(|v| *v > 255) || *derniere >= 1u64 << (8 * (4 - debut.len())) {
        return None;
    }
    let haut = debut
        .iter()
        .enumerate()
        .fold(0u64, |a, (i, v)| a | (v << (24 - 8 * i)));
    Some(Ipv4Addr::from((haut | derniere) as u32))
}

/// Hôte d'une adresse web, en minuscules, sans port ni crochets ni point final.
pub fn hote(url: &str) -> Option<String> {
    let l = url.trim().to_lowercase();
    let (schema, reste) = l.split_once("://")?;
    if !matches!(schema, "http" | "https" | "ws" | "wss") {
        return None;
    }
    let autorite = reste.split(['/', '\\', '?', '#']).next()?;
    let h = autorite.rsplit('@').next()?;
    let h = match h.strip_prefix('[') {
        Some(v6) => v6.split(']').next()?,
        None => h.split(':').next()?,
    };
    Some(h.trim_end_matches('.').to_owned())
}

/// L'adresse vise-t-elle le PC ou le réseau local, d'après son nom seul ? (immédiat)
pub fn nom_local(url: &str) -> bool {
    let Some(h) = hote(url) else { return false };
    if let Ok(a) = h.parse::<Ipv6Addr>() {
        return v6_locale(a);
    }
    if let Some(a) = ipv4_large(&h) {
        return v4_locale(a);
    }
    // Un nom sans point (« livebox », « nas ») ne peut exister que sur le réseau local.
    !h.contains('.')
        || BOX_PUBLIQUES.contains(&h.as_str())
        || FINS_LOCALES.iter().any(|f| h.ends_with(f))
}

/// Comme [`nom_local`], en demandant aussi au système où mène le nom : certaines box ont
/// un nom public qui pointe vers 192.168.x.x. Peut prendre du temps (DNS).
pub fn mene_au_reseau_local(url: &str) -> bool {
    if nom_local(url) {
        return true;
    }
    let Some(h) = hote(url) else { return false };
    (h.as_str(), 443u16)
        .to_socket_addrs()
        .is_ok_and(|mut l| l.any(|a| ip_locale(a.ip())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reseau_local_reconnu() {
        for u in [
            "http://192.168.1.1/",
            "http://192.168.1.254:8080/admin",
            "http://10.0.0.5",
            "http://172.16.3.4/",
            "http://127.0.0.1:9222/json",
            "http://127.1/",
            "http://2130706433/",
            "http://0x7f.0.0.1/",
            "http://0177.0.0.1/",
            "http://0.0.0.0:80",
            "http://169.254.1.1/",
            "http://100.64.0.1/",
            "http://[::1]:3000/",
            "http://[::ffff:192.168.1.1]/",
            "http://[fe80::1]/",
            "http://[fd00::1]/",
            "http://localhost:11434/",
            "http://LOCALHOST./",
            "http://livebox/",
            "http://nas.local/",
            "http://routeur.lan/",
            "http://mafreebox.freebox.fr/",
            "https://quelquun@192.168.0.1/",
            "wss://192.168.1.1/x",
        ] {
            assert!(nom_local(u), "{u}");
        }
    }

    #[test]
    fn web_public_permis() {
        for u in [
            "https://fr.wikipedia.org/wiki/192.168.1.1",
            "https://search.brave.com/search?q=localhost",
            "http://8.8.8.8/",
            "http://172.32.0.1/",
            "http://[2606:4700::1111]/",
            "https://192.168.1.1.exemple.com/",
            "about:blank",
            "data:text/html,x",
        ] {
            assert!(!nom_local(u), "{u}");
        }
    }
}
