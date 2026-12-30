//! Curiosité et programme : Embryon fixe elle-même ses limites, selon sa journée et ce qu'elle
//! prévoit pour la nuit (recherches, entraînement, rangement de la mémoire). Le seul maximum est
//! celui du matériel, mesuré pour de vrai : mémoire de la carte, RAM, disque, température,
//! temps disponible.
//!
//! Ce qui ne change pas : lecture seule sur Internet, arrêt dès que Jérémie revient, accord pour
//! les actions sensibles, respect des sites visités (une requête par site toutes les
//! `politesse_ms`), et un filtre qui refuse toute recherche contenant une information
//! personnelle. Ce qu'elle lit va dans sa mémoire, jamais dans l'entraînement, qui reste réservé
//! à ce qui est vérifié.

use std::collections::HashMap;
use std::time::{Duration as Std, Instant};

use chrono::{DateTime, FixedOffset};
use serde::{Deserialize, Serialize};

use crate::etat::objet_json;
use crate::facteurs::couper;

/// État du matériel, mesuré juste avant de décider.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Materiel {
    /// Mémoire libre de la carte graphique (Mo), si connue.
    pub vram_libre_mo: Option<u64>,
    /// Mémoire vive libre (Mo).
    pub ram_libre_mo: Option<u64>,
    /// Place libre sur le disque d'Embryon (Mo).
    pub disque_libre_mo: Option<u64>,
    /// Température la plus haute relevée (°C), si le système la donne.
    pub temperature_c: Option<f32>,
    /// Minutes disponibles avant le retour probable de Jérémie (fin de la nuit, ou inconnu).
    pub minutes_disponibles: Option<u32>,
}

/// Bornes matérielles (section `[esprit]`) : ce que le PC supporte, pas une limite de curiosité.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Bornes {
    /// Au-delà, tout s'arrête le temps de refroidir.
    pub temperature_max_c: f32,
    /// En dessous, plus rien n'est écrit sur le disque.
    pub disque_min_mo: u64,
    /// En dessous, rien ne démarre.
    pub ram_min_mo: u64,
}

impl Default for Bornes {
    fn default() -> Self {
        Bornes {
            temperature_max_c: 85.0,
            disque_min_mo: 5_000,
            ram_min_mo: 1_000,
        }
    }
}

impl Materiel {
    /// Raison pour laquelle le matériel empêche de travailler, s'il y en a une.
    pub fn bloque(&self, b: &Bornes) -> Option<String> {
        if let Some(t) = self.temperature_c.filter(|t| *t >= b.temperature_max_c) {
            return Some(format!("trop chaud ({t:.0} °C)"));
        }
        if let Some(d) = self.disque_libre_mo.filter(|d| *d < b.disque_min_mo) {
            return Some(format!("disque presque plein ({d} Mo libres)"));
        }
        if let Some(r) = self.ram_libre_mo.filter(|r| *r < b.ram_min_mo) {
            return Some(format!("mémoire vive presque pleine ({r} Mo libres)"));
        }
        None
    }

    /// En clair, pour l'invite.
    pub fn texte(&self) -> String {
        let mut s = Vec::new();
        if let Some(v) = self.vram_libre_mo {
            s.push(format!("carte graphique : {v} Mo libres"));
        }
        if let Some(r) = self.ram_libre_mo {
            s.push(format!("mémoire vive : {r} Mo libres"));
        }
        if let Some(d) = self.disque_libre_mo {
            s.push(format!("disque : {} Go libres", d / 1000));
        }
        if let Some(t) = self.temperature_c {
            s.push(format!("température : {t:.0} °C"));
        }
        s.push(match self.minutes_disponibles {
            Some(m) => format!("temps disponible : {m} min"),
            None => "temps disponible : jusqu'à son retour (inconnu)".into(),
        });
        s.join(" ; ")
    }
}

/// Mesure la mémoire vive, la place sur le disque de `dossier` et la plus haute température : point
/// chaud de la carte AMD, et capteurs du système quand il les donne. La mémoire de la carte
/// vient du moteur (`Engine::gpu_free_memory`), à poser par l'appelant.
pub fn mesurer(dossier: &std::path::Path) -> Materiel {
    use sysinfo::{Components, Disks, System};
    let mut sys = System::new();
    sys.refresh_memory();
    let disques = Disks::new_with_refreshed_list();
    let disque = disques
        .list()
        .iter()
        .filter(|d| dossier.starts_with(d.mount_point()))
        .max_by_key(|d| d.mount_point().as_os_str().len())
        .map(|d| d.available_space() / 1_000_000);
    let temperature = Components::new_with_refreshed_list()
        .list()
        .iter()
        .filter_map(|c| c.temperature())
        .chain(embryon_core::adl::point_chaud().map(|t| t as f32))
        .filter(|t| t.is_finite() && *t > 0.0)
        .reduce(f32::max);
    Materiel {
        vram_libre_mo: None,
        ram_libre_mo: Some(sys.available_memory() / 1_000_000),
        disque_libre_mo: disque,
        temperature_c: temperature,
        minutes_disponibles: None,
    }
}

/// Programme qu'Embryon compose elle-même pour un moment libre (le soir, la nuit).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Programme {
    /// Quand il a été composé.
    pub quand: DateTime<FixedOffset>,
    /// Minutes de recherche par curiosité.
    pub curiosite_min: u32,
    /// Sujets qu'elle veut creuser (autant qu'elle le juge utile).
    pub sujets: Vec<String>,
    /// Minutes d'entraînement de ses experts.
    pub entrainement_min: u32,
    /// Minutes de rangement de la mémoire (compactage, carnet, leçons).
    pub rangement_min: u32,
    /// Pourquoi ce programme.
    pub pourquoi: String,
}

#[derive(Debug, Default, Deserialize)]
struct ProgrammeBrut {
    #[serde(default)]
    curiosite_min: f64,
    #[serde(default)]
    sujets: Vec<String>,
    #[serde(default)]
    entrainement_min: f64,
    #[serde(default)]
    rangement_min: f64,
    #[serde(default)]
    pourquoi: String,
}

fn minutes(x: f64) -> u32 {
    if x.is_finite() {
        x.round().clamp(0.0, 24.0 * 60.0) as u32
    } else {
        0
    }
}

/// Lit le programme écrit par le modèle. Seul le temps disponible le borne : si la somme le
/// dépasse, chaque part est réduite dans la même proportion.
pub fn lire_programme(
    reponse: &str,
    materiel: &Materiel,
    quand: DateTime<FixedOffset>,
) -> Option<Programme> {
    let b: ProgrammeBrut = serde_json::from_str(objet_json(reponse)?).ok()?;
    let mut p = Programme {
        quand,
        curiosite_min: minutes(b.curiosite_min),
        sujets: b
            .sujets
            .iter()
            .map(|s| couper(s, 120))
            .filter(|s| !s.is_empty())
            .collect(),
        entrainement_min: minutes(b.entrainement_min),
        rangement_min: minutes(b.rangement_min),
        pourquoi: couper(&b.pourquoi, 300),
    };
    if let Some(dispo) = materiel.minutes_disponibles {
        let total = p.curiosite_min + p.entrainement_min + p.rangement_min;
        if total > dispo {
            let f = dispo as f64 / total as f64;
            p.curiosite_min = (p.curiosite_min as f64 * f).floor() as u32;
            p.entrainement_min = (p.entrainement_min as f64 * f).floor() as u32;
            p.rangement_min = (p.rangement_min as f64 * f).floor() as u32;
        }
    }
    Some(p)
}

/// Respect des sites visités : une requête par site toutes les `ecart`, quelle que soit la
/// curiosité. Ce n'est pas une limite de ce qu'elle apprend, seulement du rythme.
#[derive(Debug)]
pub struct Politesse {
    ecart: Std,
    derniers: HashMap<String, Instant>,
}

impl Politesse {
    /// Nouvelle politesse : `ecart_ms` entre deux requêtes au même site.
    pub fn new(ecart_ms: u64) -> Self {
        Politesse {
            ecart: Std::from_millis(ecart_ms),
            derniers: HashMap::new(),
        }
    }

    /// Site d'une adresse (`https://fr.wikipedia.org/wiki/…` → `fr.wikipedia.org`).
    pub fn site(url: &str) -> String {
        let sans = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
        sans.split(['/', '?', '#'])
            .next()
            .unwrap_or("")
            .to_lowercase()
    }

    /// Temps à attendre avant d'interroger `url`, puis réserve ce créneau.
    pub fn attendre(&mut self, url: &str, maintenant: Instant) -> Std {
        let site = Self::site(url);
        let attente = self
            .derniers
            .get(&site)
            .map(|d| (*d + self.ecart).saturating_duration_since(maintenant))
            .unwrap_or_default();
        self.derniers.insert(site, maintenant + attente);
        attente
    }
}

/// Pourquoi une recherche est refusée.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refus {
    /// Adresse mail.
    Mail,
    /// Suite de chiffres (téléphone, adresse, carte, identifiant).
    Numero,
    /// Lien avec des paramètres (peut porter un identifiant).
    Lien,
    /// Nom, lieu ou détail privé connu.
    Prive(String),
}

impl std::fmt::Display for Refus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refus::Mail => write!(f, "la recherche contient une adresse mail"),
            Refus::Numero => write!(f, "la recherche contient un numéro"),
            Refus::Lien => write!(f, "la recherche contient un lien avec des paramètres"),
            Refus::Prive(_) => write!(f, "la recherche contient un détail personnel"),
        }
    }
}

fn plier(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'â' | 'ä' | 'á' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' | 'í' => 'i',
            'ô' | 'ö' | 'ó' => 'o',
            'ù' | 'û' | 'ü' | 'ú' => 'u',
            'ç' => 'c',
            c if c.is_alphanumeric() => c,
            _ => ' ',
        })
        .collect()
}

/// Vérifie qu'une recherche web ne laisse partir aucune information personnelle.
/// `prives` : noms, lieux, employeur… connus de la mémoire (tirés du coffre, jamais envoyés).
pub fn recherche_sure(requete: &str, prives: &[String]) -> Result<(), Refus> {
    if requete.split_whitespace().any(|m| {
        let m = m.trim_matches(|c: char| !c.is_alphanumeric());
        m.split_once('@')
            .is_some_and(|(a, b)| !a.is_empty() && b.contains('.'))
    }) {
        return Err(Refus::Mail);
    }
    if requete.contains("://") && (requete.contains('?') || requete.contains('#')) {
        return Err(Refus::Lien);
    }
    // Plus de 5 chiffres d'affilée (espaces, points et tirets compris) : téléphone, adresse,
    // carte, identifiant. Les années et les versions (« 2026 », « 3.12 ») passent.
    let mut chiffres = 0;
    for c in requete.chars() {
        if c.is_ascii_digit() {
            chiffres += 1;
            if chiffres > 5 {
                return Err(Refus::Numero);
            }
        } else if !matches!(c, ' ' | '.' | '-' | '/') {
            chiffres = 0;
        }
    }
    let texte = format!(
        " {} ",
        plier(requete)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    );
    for p in prives {
        let p = plier(p).split_whitespace().collect::<Vec<_>>().join(" ");
        if p.chars().count() >= 3 && texte.contains(&format!(" {p} ")) {
            return Err(Refus::Prive(p));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t() -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339("2026-12-26T01:00:00+01:00").unwrap()
    }

    #[test]
    fn materiel_seule_borne() {
        let b = Bornes::default();
        let ok = Materiel {
            ram_libre_mo: Some(4000),
            disque_libre_mo: Some(80_000),
            ..Default::default()
        };
        assert_eq!(ok.bloque(&b), None);
        assert!(Materiel {
            temperature_c: Some(91.0),
            ..ok
        }
        .bloque(&b)
        .unwrap()
        .contains("chaud"));
        assert!(Materiel {
            disque_libre_mo: Some(900),
            ..ok
        }
        .bloque(&b)
        .unwrap()
        .contains("disque"));
        assert!(ok.texte().contains("inconnu"));
    }

    #[test]
    fn mesure_reelle() {
        let dir = std::env::temp_dir();
        let m = mesurer(&dir);
        assert!(m.ram_libre_mo.unwrap() > 0);
    }

    #[test]
    fn programme_libre_borne_par_le_temps() {
        let m = Materiel {
            minutes_disponibles: Some(300),
            ..Default::default()
        };
        let p = lire_programme(
            r#"{"curiosite_min":200,"sujets":["Vulkan","fermentation","", "Wan 2.2"],"entrainement_min":300,"rangement_min":100,"pourquoi":"journée chargée en code"}"#,
            &m,
            t(),
        )
        .unwrap();
        assert_eq!(p.sujets.len(), 3, "aucun nombre de sujets imposé");
        assert!(p.curiosite_min + p.entrainement_min + p.rangement_min <= 300);
        assert_eq!(p.curiosite_min, 100);
        // Sans temps connu, rien n'est réduit.
        let p = lire_programme(r#"{"curiosite_min":500}"#, &Materiel::default(), t()).unwrap();
        assert_eq!(p.curiosite_min, 500);
        assert!(lire_programme("rien", &m, t()).is_none());
    }

    #[test]
    fn politesse_par_site() {
        let mut p = Politesse::new(2000);
        let t0 = Instant::now();
        assert_eq!(p.attendre("https://fr.wikipedia.org/wiki/A", t0), Std::ZERO);
        assert_eq!(p.attendre("https://docs.rs/x", t0), Std::ZERO);
        assert_eq!(
            p.attendre("https://FR.wikipedia.org/wiki/B?x=1", t0),
            Std::from_millis(2000)
        );
        assert_eq!(
            p.attendre("https://fr.wikipedia.org/", t0 + Std::from_millis(500)),
            Std::from_millis(3500)
        );
    }

    #[test]
    fn filtre_personnel() {
        let prives = vec!["Jérémie".to_string(), "Rue des Lilas".to_string()];
        assert_eq!(recherche_sure("nouveautés Rust 2026", &prives), Ok(()));
        assert_eq!(recherche_sure("python 3.12 asyncio", &prives), Ok(()));
        assert_eq!(
            recherche_sure("écrire à jean.dupont@exemple.fr", &prives),
            Err(Refus::Mail)
        );
        assert_eq!(
            recherche_sure("06 12 34 56 78 opérateur", &prives),
            Err(Refus::Numero)
        );
        assert!(matches!(
            recherche_sure("anniversaire de jeremie", &prives),
            Err(Refus::Prive(_))
        ));
        assert!(matches!(
            recherche_sure("travaux rue des lilas", &prives),
            Err(Refus::Prive(_))
        ));
        assert_eq!(recherche_sure("lilas en hiver", &prives), Ok(()));
        assert_eq!(
            recherche_sure("https://site.fr/page?id=42", &prives),
            Err(Refus::Lien)
        );
    }
}
