//! Courtier matériel : les seules portes par lesquelles Embryon touche un appareil.
//!
//! Embryon *voit* les appareils dès le départ (voir [`crate::decouverte`]), mais elle
//! n'agit sur eux qu'à la demande de Jérémie, et uniquement par les primitives d'ici :
//!
//! - **réseau local** : requêtes HTTP vers des adresses privées seulement (jamais
//!   Internet, jamais la machine elle-même, où tournent ses propres services) ;
//! - **ports série** : envoyer des octets puis lire la réponse ;
//! - **clés USB et disques amovibles** : lister, lire, et ranger par un *plan* de
//!   déplacements vérifié puis appliqué, toujours annulable. Rien n'est jamais supprimé
//!   ni écrasé.
//!
//! Les validations (autorisation par appareil, confirmation de chaque action qui
//! modifie quelque chose) sont demandées par l'appelant, avant d'entrer ici. Le code
//! qu'Embryon écrit elle-même tourne dans le bac à sable et n'a pas d'autre accès.

use std::collections::HashSet;
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------- réseau local

/// Vrai pour une adresse du réseau local : privée (RFC 1918, ULA fc00::/7) ou
/// lien-local. La boucle locale est exclue : la machine elle-même héberge le
/// pilotage du navigateur et d'autres services qu'Embryon ne doit pas atteindre.
pub fn adresse_locale(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return adresse_locale(IpAddr::V4(v4));
            }
            let s = v6.segments()[0];
            (s & 0xfe00) == 0xfc00 || (s & 0xffc0) == 0xfe80
        }
    }
}

/// Réponse HTTP d'un appareil du réseau local.
#[derive(Debug, Clone, Serialize)]
pub struct ReponseHttp {
    pub statut: u16,
    pub entetes: Vec<(String, String)>,
    pub corps: String,
}

/// Taille maximale lue d'une réponse.
const MAX_REPONSE: usize = 512 * 1024;

/// Découpe `http://hote[:port]/chemin`. HTTPS n'est pas géré : les appareils du réseau
/// local parlent presque tous en clair, et le chiffrement n'apporterait rien ici
/// sans vérification de certificat.
pub fn decouper_url(url: &str) -> Result<(String, u16, String)> {
    let reste = url
        .strip_prefix("http://")
        .ok_or_else(|| anyhow!("seules les adresses http:// du réseau local sont permises"))?;
    let (hote_port, chemin) = match reste.find('/') {
        Some(i) => (&reste[..i], &reste[i..]),
        None => (reste, "/"),
    };
    if hote_port.contains('@') {
        bail!("identifiants dans l'adresse refusés");
    }
    let (hote, port) = if let Some(h) = hote_port.strip_prefix('[') {
        let fin = h
            .find(']')
            .ok_or_else(|| anyhow!("adresse IPv6 mal formée"))?;
        let port = h[fin + 1..].strip_prefix(':').map(str::parse).transpose()?;
        (h[..fin].to_string(), port.unwrap_or(80))
    } else {
        match hote_port.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p.parse().context("port invalide")?),
            None => (hote_port.to_string(), 80),
        }
    };
    if hote.is_empty() {
        bail!("hôte manquant");
    }
    Ok((hote, port, chemin.to_string()))
}

/// Requête HTTP vers un appareil du réseau local. Toutes les adresses de l'hôte
/// doivent être locales (un nom qui pointe aussi vers Internet est refusé).
pub fn http_local(
    methode: &str,
    url: &str,
    entetes: &[(String, String)],
    corps: Option<&str>,
    delai: Duration,
) -> Result<ReponseHttp> {
    let (hote, port, chemin) = decouper_url(url)?;
    let adresses: Vec<SocketAddr> = (hote.as_str(), port)
        .to_socket_addrs()
        .with_context(|| format!("« {hote} » introuvable sur le réseau local"))?
        .collect();
    if adresses.is_empty() {
        bail!("« {hote} » introuvable sur le réseau local");
    }
    if let Some(a) = adresses.iter().find(|a| !adresse_locale(a.ip())) {
        bail!("{} n'est pas une adresse du réseau local : refusé", a.ip());
    }
    http_vers(adresses[0], &hote, methode, &chemin, entetes, corps, delai)
}

/// Envoie la requête à une adresse déjà vérifiée.
fn http_vers(
    adresse: SocketAddr,
    hote: &str,
    methode: &str,
    chemin: &str,
    entetes: &[(String, String)],
    corps: Option<&str>,
    delai: Duration,
) -> Result<ReponseHttp> {
    let methode = methode.to_ascii_uppercase();
    if !["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE"].contains(&methode.as_str()) {
        bail!("méthode {methode} non permise");
    }
    let propre = |s: &str| !s.contains(['\r', '\n']);
    if !propre(chemin)
        || !entetes
            .iter()
            .all(|(n, v)| propre(n) && propre(v) && !n.contains(':'))
    {
        bail!("en-têtes ou chemin invalides");
    }
    let mut flux = TcpStream::connect_timeout(&adresse, delai)?;
    flux.set_read_timeout(Some(delai))?;
    flux.set_write_timeout(Some(delai))?;
    let mut req = format!("{methode} {chemin} HTTP/1.1\r\nHost: {hote}\r\nConnection: close\r\nUser-Agent: Embryon\r\n");
    for (n, v) in entetes {
        let bas = n.to_ascii_lowercase();
        if ["host", "connection", "content-length", "transfer-encoding"].contains(&bas.as_str()) {
            continue;
        }
        req.push_str(&format!("{n}: {v}\r\n"));
    }
    let corps = corps.unwrap_or("");
    if !corps.is_empty() || ["POST", "PUT", "PATCH"].contains(&methode.as_str()) {
        req.push_str(&format!("Content-Length: {}\r\n", corps.len()));
    }
    req.push_str("\r\n");
    req.push_str(corps);
    flux.write_all(req.as_bytes())?;

    let debut = Instant::now();
    let mut brut = Vec::new();
    let mut tampon = [0u8; 8192];
    loop {
        match flux.read(&mut tampon) {
            Ok(0) => break,
            Ok(n) => {
                brut.extend_from_slice(&tampon[..n]);
                if brut.len() > MAX_REPONSE {
                    brut.truncate(MAX_REPONSE);
                    break;
                }
            }
            Err(e) if brut.is_empty() || debut.elapsed() < delai => return Err(e.into()),
            Err(_) => break,
        }
    }
    analyser_reponse(&brut)
}

fn analyser_reponse(brut: &[u8]) -> Result<ReponseHttp> {
    let fin = brut
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| anyhow!("réponse HTTP incomplète"))?;
    let tete = String::from_utf8_lossy(&brut[..fin]);
    let mut lignes = tete.split("\r\n");
    let statut = lignes
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| anyhow!("ligne de statut HTTP invalide"))?;
    let entetes: Vec<(String, String)> = lignes
        .filter_map(|l| l.split_once(':'))
        .map(|(n, v)| (n.trim().to_string(), v.trim().to_string()))
        .collect();
    let mut corps = brut[fin + 4..].to_vec();
    let morcele = entetes.iter().any(|(n, v)| {
        n.eq_ignore_ascii_case("transfer-encoding") && v.to_ascii_lowercase().contains("chunked")
    });
    if morcele {
        corps = recoller(&corps);
    }
    Ok(ReponseHttp {
        statut,
        entetes,
        corps: String::from_utf8_lossy(&corps).into_owned(),
    })
}

/// Recolle un corps « chunked ».
fn recoller(mut d: &[u8]) -> Vec<u8> {
    let mut sortie = Vec::new();
    while let Some(i) = d.windows(2).position(|w| w == b"\r\n") {
        let taille = String::from_utf8_lossy(&d[..i]);
        let Ok(n) = usize::from_str_radix(taille.split(';').next().unwrap_or("").trim(), 16) else {
            break;
        };
        d = &d[i + 2..];
        if n == 0 || d.len() < n {
            sortie.extend_from_slice(&d[..n.min(d.len())]);
            break;
        }
        sortie.extend_from_slice(&d[..n]);
        d = d.get(n + 2..).unwrap_or(&[]);
    }
    sortie
}

// ---------------------------------------------------------------- ports série

/// Envoie `envoi` sur un port série puis lit ce qui revient pendant `attente`.
pub fn serie_echange(port: &str, debit: u32, envoi: &[u8], attente: Duration) -> Result<Vec<u8>> {
    let mut p = serialport::new(port, debit)
        .timeout(Duration::from_millis(100))
        .open()
        .with_context(|| format!("impossible d'ouvrir {port}"))?;
    if !envoi.is_empty() {
        p.write_all(envoi)?;
        p.flush()?;
    }
    let fin = Instant::now() + attente.min(Duration::from_secs(30));
    let mut recu = Vec::new();
    let mut tampon = [0u8; 1024];
    while Instant::now() < fin && recu.len() < 64 * 1024 {
        match p.read(&mut tampon) {
            Ok(n) => recu.extend_from_slice(&tampon[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(recu)
}

// ---------------------------------------------------------------- clés USB

/// Clé USB ou disque amovible.
#[derive(Debug, Clone, Serialize)]
pub struct Volume {
    pub racine: PathBuf,
    pub nom: String,
    pub total: u64,
    pub libre: u64,
}

/// Clés USB et disques amovibles branchés.
#[cfg(windows)]
pub fn volumes_amovibles() -> Vec<Volume> {
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
    };
    const DRIVE_REMOVABLE: u32 = 2;
    let masque = unsafe { GetLogicalDrives() };
    let mut v = Vec::new();
    for i in 0..26u32 {
        if masque & (1 << i) == 0 {
            continue;
        }
        let lettre = (b'A' + i as u8) as char;
        let racine = format!("{lettre}:\\");
        let large: Vec<u16> = racine.encode_utf16().chain([0]).collect();
        let p = PCWSTR(large.as_ptr());
        if unsafe { GetDriveTypeW(p) } != DRIVE_REMOVABLE {
            continue;
        }
        let mut nom = [0u16; 261];
        let _ = unsafe { GetVolumeInformationW(p, Some(&mut nom), None, None, None, None) };
        let nom = String::from_utf16_lossy(&nom[..nom.iter().position(|&c| c == 0).unwrap_or(0)]);
        let (mut libre, mut total) = (0u64, 0u64);
        if unsafe { GetDiskFreeSpaceExW(p, Some(&mut libre), Some(&mut total), None) }.is_err() {
            continue; // lecteur sans support (carte retirée)
        }
        v.push(Volume {
            racine: PathBuf::from(racine),
            nom: if nom.is_empty() {
                format!("Clé {lettre}:")
            } else {
                nom
            },
            total,
            libre,
        });
    }
    v
}

#[cfg(not(windows))]
pub fn volumes_amovibles() -> Vec<Volume> {
    Vec::new()
}

/// Entrée d'un dossier.
#[derive(Debug, Clone, Serialize)]
pub struct Entree {
    /// Chemin relatif à la racine, avec des `/`.
    pub chemin: String,
    pub dossier: bool,
    pub taille: u64,
}

/// Un déplacement ou renommage, en chemins relatifs à la racine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deplacement {
    pub de: String,
    pub vers: String,
}

/// Accès borné à un dossier (racine d'une clé USB) : rien n'en sort, rien n'est
/// supprimé ni écrasé.
pub struct Dossier {
    racine: PathBuf,
}

/// Nombre maximal de déplacements d'un plan.
pub const MAX_PLAN: usize = 5000;

impl Dossier {
    pub fn new(racine: impl AsRef<Path>) -> Result<Self> {
        let racine = racine
            .as_ref()
            .canonicalize()
            .context("dossier introuvable")?;
        Ok(Self { racine })
    }

    pub fn racine(&self) -> &Path {
        &self.racine
    }

    /// Chemin absolu d'un chemin relatif, sans `..` ni chemin absolu, et sans sortir
    /// de la racine par un lien.
    pub fn chemin(&self, rel: &str) -> Result<PathBuf> {
        let rel = rel.trim().trim_start_matches(['/', '\\']);
        let mut p = self.racine.clone();
        for c in Path::new(&rel.replace('\\', "/")).components() {
            match c {
                Component::Normal(n) => p.push(n),
                Component::CurDir => {}
                _ => bail!("chemin « {rel} » refusé (il doit rester dans la clé)"),
            }
        }
        // Le plus long ancêtre existant doit rester dans la racine (liens).
        let mut existant = p.as_path();
        while !existant.exists() {
            existant = existant.parent().unwrap_or(&self.racine);
        }
        if !existant.canonicalize()?.starts_with(&self.racine) {
            bail!("chemin « {rel} » refusé (il sort de la clé)");
        }
        Ok(p)
    }

    fn relatif(&self, p: &Path) -> String {
        p.strip_prefix(&self.racine)
            .unwrap_or(p)
            .to_string_lossy()
            .replace('\\', "/")
    }

    /// Liste un dossier (sous-dossiers jusqu'à `profondeur`, au plus `max` entrées).
    pub fn lister(&self, rel: &str, profondeur: usize, max: usize) -> Result<Vec<Entree>> {
        let depart = self.chemin(rel)?;
        let mut sortie = Vec::new();
        let mut pile = vec![(depart, 0usize)];
        while let Some((d, niveau)) = pile.pop() {
            let mut lus: Vec<_> = std::fs::read_dir(&d)?.flatten().collect();
            lus.sort_by_key(|e| e.file_name());
            for e in lus {
                if sortie.len() >= max {
                    return Ok(sortie);
                }
                let Ok(m) = e.metadata() else { continue };
                let p = e.path();
                sortie.push(Entree {
                    chemin: self.relatif(&p),
                    dossier: m.is_dir(),
                    taille: if m.is_dir() { 0 } else { m.len() },
                });
                if m.is_dir() && !m.file_type().is_symlink() && niveau + 1 < profondeur {
                    pile.push((p, niveau + 1));
                }
            }
        }
        Ok(sortie)
    }

    /// Lit un fichier texte (au plus `max` octets).
    pub fn lire(&self, rel: &str, max: usize) -> Result<Vec<u8>> {
        let p = self.chemin(rel)?;
        let mut f = std::fs::File::open(&p).with_context(|| format!("« {rel} » illisible"))?;
        let mut v = Vec::new();
        Read::by_ref(&mut f).take(max as u64).read_to_end(&mut v)?;
        Ok(v)
    }

    /// Vérifie un plan sans rien toucher : sources existantes, destinations libres et
    /// distinctes, tout reste dans la racine.
    pub fn verifier(&self, plan: &[Deplacement]) -> Result<()> {
        if plan.is_empty() {
            bail!("plan vide");
        }
        if plan.len() > MAX_PLAN {
            bail!(
                "plan trop long ({} déplacements, {MAX_PLAN} au plus)",
                plan.len()
            );
        }
        let mut sources = HashSet::new();
        let mut destinations = HashSet::new();
        for d in plan {
            let de = self.chemin(&d.de)?;
            let vers = self.chemin(&d.vers)?;
            if de == self.racine || vers == self.racine {
                bail!("la racine de la clé ne se déplace pas");
            }
            if !de.exists() {
                bail!("« {} » n'existe pas", d.de);
            }
            if vers.exists() {
                bail!("« {} » existe déjà : rien n'est jamais écrasé", d.vers);
            }
            if vers.starts_with(&de) {
                bail!("« {} » ne peut pas aller dans lui-même", d.de);
            }
            if !sources.insert(de.clone()) {
                bail!("« {} » apparaît deux fois", d.de);
            }
            if !destinations.insert(vers.to_string_lossy().to_lowercase()) {
                bail!("deux éléments iraient vers « {} »", d.vers);
            }
        }
        Ok(())
    }

    /// Applique un plan vérifié. Chaque déplacement fait est noté dans `journal`
    /// (JSON) dès qu'il est fait, pour pouvoir tout annuler même après une coupure.
    pub fn appliquer(&self, plan: &[Deplacement], journal: &Path) -> Result<usize> {
        self.verifier(plan)?;
        let mut faits: Vec<Deplacement> = Vec::new();
        for d in plan {
            let de = self.chemin(&d.de)?;
            let vers = self.chemin(&d.vers)?;
            if vers.exists() {
                bail!(
                    "« {} » est apparu entre-temps : arrêt ({} faits)",
                    d.vers,
                    faits.len()
                );
            }
            if let Some(parent) = vers.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::rename(&de, &vers).with_context(|| {
                format!(
                    "déplacement de « {} » impossible ({} faits)",
                    d.de,
                    faits.len()
                )
            })?;
            faits.push(d.clone());
            std::fs::write(journal, serde_json::to_vec_pretty(&faits)?)?;
        }
        Ok(faits.len())
    }

    /// Défait, dans l'ordre inverse, les déplacements notés dans `journal`.
    pub fn annuler(&self, journal: &Path) -> Result<usize> {
        let faits: Vec<Deplacement> = serde_json::from_slice(&std::fs::read(journal)?)?;
        let mut n = 0;
        for d in faits.iter().rev() {
            let vers = self.chemin(&d.vers)?;
            let de = self.chemin(&d.de)?;
            if !vers.exists() || de.exists() {
                continue; // déjà défait, ou la place a été reprise : on n'écrase rien
            }
            if let Some(parent) = de.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::rename(&vers, &de)?;
            n += 1;
        }
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn adresses() {
        for ok in [
            "192.168.1.20",
            "10.0.0.5",
            "172.20.1.1",
            "169.254.3.4",
            "fd00::1",
            "fe80::1",
        ] {
            assert!(adresse_locale(ok.parse().unwrap()), "{ok}");
        }
        for non in [
            "127.0.0.1",
            "::1",
            "8.8.8.8",
            "0.0.0.0",
            "2a00:1450::1",
            "::ffff:8.8.8.8",
        ] {
            assert!(!adresse_locale(non.parse().unwrap()), "{non}");
        }
    }

    #[test]
    fn urls() {
        assert_eq!(
            decouper_url("http://homeassistant.local:8123/api/states").unwrap(),
            ("homeassistant.local".into(), 8123, "/api/states".into())
        );
        assert_eq!(decouper_url("http://192.168.1.2").unwrap().2, "/");
        assert_eq!(
            decouper_url("http://[fd00::2]:81/x").unwrap(),
            ("fd00::2".into(), 81, "/x".into())
        );
        assert!(decouper_url("https://exemple.fr").is_err());
        assert!(decouper_url("http://a:b@192.168.1.2/").is_err());
    }

    #[test]
    fn internet_et_boucle_refuses() {
        let e = http_local(
            "GET",
            "http://127.0.0.1:9/",
            &[],
            None,
            Duration::from_secs(1),
        )
        .unwrap_err();
        assert!(e.to_string().contains("réseau local"), "{e}");
        let e =
            http_local("GET", "http://8.8.8.8/", &[], None, Duration::from_secs(1)).unwrap_err();
        assert!(e.to_string().contains("réseau local"), "{e}");
    }

    #[test]
    fn requete_et_reponse_morcelee() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let a = l.local_addr().unwrap();
        let t = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut b = [0u8; 4096];
            let n = s.read(&mut b).unwrap();
            let req = String::from_utf8_lossy(&b[..n]).to_string();
            s.write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nWiki\r\n5\r\npedia\r\n0\r\n\r\n")
                .unwrap();
            req
        });
        let entetes = vec![("Authorization".to_string(), "Bearer x".to_string())];
        let r = http_vers(
            a,
            "lampe",
            "post",
            "/api",
            &entetes,
            Some("{}"),
            Duration::from_secs(5),
        )
        .unwrap();
        assert_eq!(r.statut, 200);
        assert_eq!(r.corps, "Wikipedia");
        let req = t.join().unwrap();
        assert!(
            req.starts_with("POST /api HTTP/1.1\r\nHost: lampe\r\n"),
            "{req}"
        );
        assert!(req.contains("Authorization: Bearer x\r\n") && req.ends_with("\r\n\r\n{}"));
        let e = http_vers(
            a,
            "x",
            "GET",
            "/a\r\nX: y",
            &[],
            None,
            Duration::from_secs(1),
        )
        .unwrap_err();
        assert!(e.to_string().contains("invalides"));
    }

    fn cle() -> (PathBuf, Dossier) {
        let d = std::env::temp_dir().join(format!(
            "embryon-cle-{}-{}",
            std::process::id(),
            rand_suffix()
        ));
        std::fs::create_dir_all(d.join("DCIM")).unwrap();
        std::fs::write(d.join("DCIM/IMG_1.jpg"), b"a").unwrap();
        std::fs::write(d.join("DCIM/IMG_2.jpg"), b"b").unwrap();
        std::fs::write(d.join("notes.txt"), b"bonjour").unwrap();
        let dos = Dossier::new(&d).unwrap();
        (d, dos)
    }

    fn rand_suffix() -> u128 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    }

    #[test]
    fn chemins_bornes() {
        let (d, c) = cle();
        assert!(c.chemin("../etc/passwd").is_err());
        assert!(c.chemin("DCIM/../../x").is_err());
        assert!(c.chemin("/DCIM/IMG_1.jpg").unwrap().starts_with(c.racine()));
        assert_eq!(c.lire("notes.txt", 100).unwrap(), b"bonjour");
        let l = c.lister("", 2, 100).unwrap();
        assert!(l
            .iter()
            .any(|e| e.chemin == "DCIM/IMG_2.jpg" && e.taille == 1));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/etc", d.join("lien")).unwrap();
            assert!(c.chemin("lien/passwd").is_err());
        }
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn plan_verifie_applique_annule() {
        let (d, c) = cle();
        let mv = |a: &str, b: &str| Deplacement {
            de: a.into(),
            vers: b.into(),
        };
        // Écrasement, doublon et source absente refusés, sans rien toucher.
        assert!(c.verifier(&[mv("DCIM/IMG_1.jpg", "notes.txt")]).is_err());
        assert!(c
            .verifier(&[mv("DCIM/IMG_1.jpg", "a.jpg"), mv("DCIM/IMG_2.jpg", "A.jpg")])
            .is_err());
        assert!(c.verifier(&[mv("absent", "b")]).is_err());
        assert!(c.verifier(&[mv("DCIM", "DCIM/sous")]).is_err());
        assert!(d.join("DCIM/IMG_1.jpg").exists());

        let plan = [
            mv("DCIM/IMG_1.jpg", "Photos/2026/vacances-1.jpg"),
            mv("DCIM/IMG_2.jpg", "Photos/2026/vacances-2.jpg"),
            mv("notes.txt", "Documents/notes.txt"),
        ];
        let journal = d.with_extension("journal.json");
        assert_eq!(c.appliquer(&plan, &journal).unwrap(), 3);
        assert_eq!(
            std::fs::read(d.join("Photos/2026/vacances-2.jpg")).unwrap(),
            b"b"
        );
        assert!(!d.join("notes.txt").exists());

        assert_eq!(c.annuler(&journal).unwrap(), 3);
        assert_eq!(std::fs::read(d.join("DCIM/IMG_1.jpg")).unwrap(), b"a");
        assert_eq!(std::fs::read(d.join("notes.txt")).unwrap(), b"bonjour");
        std::fs::remove_dir_all(&d).unwrap();
        std::fs::remove_file(journal).unwrap();
    }
}
