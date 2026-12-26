//! Apparence choisie par Embryon elle-même.
//!
//! Par l'outil `changer_apparence` (et ses gestes), elle règle sa lumière en direct :
//! couleur (et celle de sa voix), éclat, taille, couronne, rayons (longueur, nombre,
//! finesse, irrégularité, sens), vivacité, étincelles (nombre, portée), pulsation,
//! cœur (taille, ondulations), rythme, opacité, douceur des bords, ovale, ampleur de
//! ses réactions à sa voix, vitesse de ses transitions. Chaque réglage absent reste
//! automatique (humeur, effort, moment, météo). Nos valeurs ne sont qu'un point de
//! départ : elle est libre (Jérémie, 26/12).
//!
//! **Le cadre** (appliqué ici, pas par le modèle) garde seulement :
//! - une forme cohérente et reconnaissable : une lumière ronde (ovale léger permis),
//!   qui reste dans sa fenêtre ; la forme pourra évoluer plus tard, par elle-même ;
//! - une couleur lumineuse (clarté 60 à 88 %) : jamais sombre ni noire ;
//! - aucun clignotement rapide (3 battements par seconde au plus) ;
//! - un choix dure au plus 8 heures, puis tout redevient automatique.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub mod cadre {
    //! Le cadre ne fixe pas son apparence : nos valeurs ne sont qu'un point de départ
    //! (Jérémie, 26/12). Il garde seulement une forme cohérente et reconnaissable (une
    //! lumière ronde, qui reste dans sa fenêtre) et rien de dangereux (pas de
    //! clignotement rapide : 3 Hz au plus, seuil des crises photosensibles).
    pub const ECLAT: (f32, f32) = (0.15, 1.0);
    pub const TAILLE: (f32, f32) = (0.75, 1.3);
    pub const COURONNE: (f32, f32) = (0.3, 2.5);
    pub const RAYONS: (f32, f32) = (0.0, 2.5);
    pub const NOMBRE_RAYONS: (u32, u32) = (0, 48);
    pub const FINESSE: (f32, f32) = (0.25, 4.0);
    pub const VIVACITE: (f32, f32) = (0.0, 5.0);
    pub const ETINCELLES: (f32, f32) = (0.0, 1.0);
    pub const PULSATION: (f32, f32) = (0.0, 1.0);
    /// Taille du cœur blanc (1 = départ).
    pub const COEUR: (f32, f32) = (0.4, 2.5);
    /// Ondulations du cœur (vagues qui le traversent ; 1 = départ, à peine).
    pub const ONDULATION: (f32, f32) = (0.0, 4.0);
    /// Rythme de ses pulsations et ondulations (battements par seconde).
    pub const RYTHME: (f32, f32) = (0.1, 3.0);
    /// Opacité d'ensemble (transparence).
    pub const OPACITE: (f32, f32) = (0.3, 1.0);
    /// Douceur des bords de la lumière (petit = net, grand = vaporeux).
    pub const DOUCEUR: (f32, f32) = (0.4, 2.5);
    /// Irrégularité des rayons (0 = tous pareils).
    pub const IRREGULARITE: (f32, f32) = (0.0, 1.0);
    /// Sens de rotation (-1 à 1 : négatif = sens inverse).
    pub const SENS: (f32, f32) = (-1.0, 1.0);
    /// Ampleur de ses réactions à sa voix (battement, jets de rayons).
    pub const AMPLEUR_VOIX: (f32, f32) = (0.0, 2.5);
    /// Ovale (1 = ronde ; reste une lumière ronde reconnaissable).
    pub const OVALE: (f32, f32) = (0.85, 1.15);
    /// Vitesse de ses transitions entre deux états (1 = départ, ~1,5 s).
    pub const TRANSITION: (f32, f32) = (0.2, 6.0);
    /// Éloignement de ses étincelles (1 = départ).
    pub const PORTEE_ETINCELLES: (f32, f32) = (0.5, 2.0);
    pub const CLARTE: (f32, f32) = (0.60, 0.88);
    pub const DUREE_MIN: (f64, f64) = (1.0, 480.0);
}

/// Réglages choisis (absent = automatique).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Apparence {
    pub couleur: Option<[u8; 3]>,
    /// Couleur de sa voix (quand elle parle à voix haute), choisie par elle.
    #[serde(default)]
    pub couleur_voix: Option<[u8; 3]>,
    pub eclat: Option<f32>,
    pub taille: Option<f32>,
    pub couronne: Option<f32>,
    pub rayons: Option<f32>,
    pub nombre_rayons: Option<u32>,
    pub finesse: Option<f32>,
    pub vivacite: Option<f32>,
    pub etincelles: Option<f32>,
    pub pulsation: Option<f32>,
    #[serde(default)]
    pub coeur: Option<f32>,
    #[serde(default)]
    pub ondulation: Option<f32>,
    #[serde(default)]
    pub rythme: Option<f32>,
    #[serde(default)]
    pub opacite: Option<f32>,
    #[serde(default)]
    pub douceur: Option<f32>,
    #[serde(default)]
    pub irregularite: Option<f32>,
    #[serde(default)]
    pub sens: Option<f32>,
    #[serde(default)]
    pub ampleur_voix: Option<f32>,
    #[serde(default)]
    pub ovale: Option<f32>,
    #[serde(default)]
    pub transition: Option<f32>,
    #[serde(default)]
    pub portee_etincelles: Option<f32>,
}

impl Apparence {
    pub fn est_vide(&self) -> bool {
        *self == Apparence::default()
    }
}

/// Couleurs nommées (en français) : teinte (degrés) et saturation.
const NOMS: &[(&str, f32, f32)] = &[
    ("blanc", 45.0, 0.15),
    ("argent", 215.0, 0.2),
    ("or", 40.0, 1.0),
    ("doré", 40.0, 1.0),
    ("ambre", 32.0, 1.0),
    ("orange", 25.0, 1.0),
    ("corail", 10.0, 0.9),
    ("rouge", 0.0, 0.95),
    ("rose", 335.0, 0.85),
    ("magenta", 305.0, 0.9),
    ("violet", 275.0, 0.85),
    ("lavande", 255.0, 0.7),
    ("indigo", 240.0, 0.85),
    ("bleu", 215.0, 1.0),
    ("azur", 200.0, 1.0),
    ("cyan", 185.0, 1.0),
    ("turquoise", 172.0, 0.9),
    ("menthe", 150.0, 0.7),
    ("vert", 125.0, 0.85),
    ("jaune", 52.0, 1.0),
];

fn hsl_vers_rgb(h: f32, s: f32, l: f32) -> [u8; 3] {
    let h = h.rem_euclid(360.0) / 360.0;
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let f = |mut t: f32| {
        t = t.rem_euclid(1.0);
        let v = if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        };
        (v * 255.0).round().clamp(0.0, 255.0) as u8
    };
    [f(h + 1.0 / 3.0), f(h), f(h - 1.0 / 3.0)]
}

fn rgb_vers_hsl(c: [u8; 3]) -> (f32, f32, f32) {
    let [r, g, b] = c.map(|v| v as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    if (max - min).abs() < 1e-6 {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let h = if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h * 60.0, s, l)
}

/// Lit une couleur : nom (« bleu », « or pâle », « rose vif »), « #rrggbb » ou teinte
/// en degrés (« 200 »). Toujours ramenée dans le cadre (lumineuse).
pub fn lire_couleur(texte: &str) -> Option<[u8; 3]> {
    let t = texte.trim().to_lowercase();
    let (mut h, mut s, mut l) = if let Some(hex) = t.strip_prefix('#') {
        if hex.len() != 6 {
            return None;
        }
        let v = u32::from_str_radix(hex, 16).ok()?;
        rgb_vers_hsl([(v >> 16) as u8, (v >> 8) as u8, v as u8])
    } else if let Ok(deg) = t.parse::<f32>() {
        (deg, 1.0, 0.74)
    } else {
        let (_, h, s) = NOMS.iter().find(|(n, _, _)| {
            t.split(|c: char| !c.is_alphanumeric() && c != 'é')
                .any(|m| m == *n)
        })?;
        (*h, *s, 0.74)
    };
    if t.contains("pâle") || t.contains("doux") || t.contains("douce") {
        s *= 0.55;
        l += 0.08;
    }
    if t.contains("vif") || t.contains("vive") || t.contains("intense") {
        s = 1.0;
        l -= 0.06;
    }
    h = h.rem_euclid(360.0);
    s = s.clamp(0.0, 1.0);
    l = l.clamp(cadre::CLARTE.0, cadre::CLARTE.1);
    Some(hsl_vers_rgb(h, s, l))
}

fn nombre(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().replace(',', ".").parse().ok(),
        _ => None,
    }
}

/// Lit les arguments de l'outil. Renvoie l'apparence (bornée), la durée en minutes
/// et les remarques sur ce qui a été ramené dans le cadre.
pub fn depuis_outil(args: &Map<String, Value>) -> Result<(Apparence, f64, Vec<String>), String> {
    let mut a = Apparence::default();
    let mut notes = Vec::new();
    let mut borne = |nom: &str, (min, max): (f32, f32)| -> Option<f32> {
        let v = nombre(args.get(nom)?)? as f32;
        let b = v.clamp(min, max);
        if (b - v).abs() > 1e-6 {
            notes.push(format!("{nom} ramené à {b} (cadre : {min} à {max})"));
        }
        Some(b)
    };
    a.eclat = borne("eclat", cadre::ECLAT);
    a.taille = borne("taille", cadre::TAILLE);
    a.couronne = borne("couronne", cadre::COURONNE);
    a.rayons = borne("rayons", cadre::RAYONS);
    a.finesse = borne("finesse", cadre::FINESSE);
    a.vivacite = borne("vivacite", cadre::VIVACITE);
    a.etincelles = borne("etincelles", cadre::ETINCELLES);
    a.pulsation = borne("pulsation", cadre::PULSATION);
    a.coeur = borne("coeur", cadre::COEUR);
    a.ondulation = borne("ondulation", cadre::ONDULATION);
    a.rythme = borne("rythme", cadre::RYTHME);
    a.opacite = borne("opacite", cadre::OPACITE);
    a.douceur = borne("douceur", cadre::DOUCEUR);
    a.irregularite = borne("irregularite", cadre::IRREGULARITE);
    a.sens = borne("sens", cadre::SENS);
    a.ampleur_voix = borne("ampleur_voix", cadre::AMPLEUR_VOIX);
    a.ovale = borne("ovale", cadre::OVALE);
    a.transition = borne("transition", cadre::TRANSITION);
    a.portee_etincelles = borne("portee_etincelles", cadre::PORTEE_ETINCELLES);
    a.nombre_rayons = borne(
        "nombre_rayons",
        (cadre::NOMBRE_RAYONS.0 as f32, cadre::NOMBRE_RAYONS.1 as f32),
    )
    .map(|v| v.round() as u32);
    if let Some(c) = args.get("couleur_voix").and_then(|v| v.as_str()) {
        if !c.trim().is_empty() {
            a.couleur_voix = Some(lire_couleur(c).ok_or_else(|| {
                format!("couleur de voix « {c} » inconnue : nom, #rrggbb ou teinte")
            })?);
        }
    }
    if let Some(c) = args.get("couleur").and_then(|v| v.as_str()) {
        if !c.trim().is_empty() {
            a.couleur = Some(lire_couleur(c).ok_or_else(|| {
                format!(
                    "couleur « {c} » inconnue : donne un nom (or, bleu, rose, turquoise, \
                     violet…, avec pâle ou vif), #rrggbb ou une teinte de 0 à 360"
                )
            })?);
        }
    }
    let duree = args
        .get("duree_min")
        .and_then(nombre)
        .unwrap_or(30.0)
        .clamp(cadre::DUREE_MIN.0, cadre::DUREE_MIN.1);
    Ok((a, duree, notes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn couleurs_toujours_lumineuses() {
        for nom in [
            "bleu",
            "or",
            "rose vif",
            "turquoise pâle",
            "200",
            "#000000",
            "#203040",
        ] {
            let c = lire_couleur(nom).unwrap_or_else(|| panic!("{nom}"));
            let (_, _, l) = rgb_vers_hsl(c);
            assert!((0.59..=0.89).contains(&l), "{nom} : {c:?} clarté {l}");
        }
        assert!(lire_couleur("plaid écossais").is_none());
        // Le bleu est bleu.
        let [r, g, b] = lire_couleur("bleu").unwrap();
        assert!(b > r && b > g);
    }

    #[test]
    fn outil_borne_tout_dans_le_cadre() {
        let args = json!({
            "couleur": "violet", "eclat": 5, "taille": 3, "rayons": "1,2",
            "nombre_rayons": 100, "pulsation": -1, "rythme": 50, "coeur": 2, "duree_min": 100000
        });
        let (a, duree, notes) = depuis_outil(args.as_object().unwrap()).unwrap();
        assert_eq!(a.eclat, Some(1.0));
        assert_eq!(a.taille, Some(cadre::TAILLE.1));
        assert_eq!(a.rayons, Some(1.2));
        assert_eq!(a.nombre_rayons, Some(cadre::NOMBRE_RAYONS.1));
        assert_eq!(a.pulsation, Some(0.0));
        assert_eq!(duree, 480.0);
        assert!(a.couleur.is_some() && a.couronne.is_none());
        assert_eq!(a.rythme, Some(cadre::RYTHME.1));
        assert_eq!(a.coeur, Some(2.0));
        assert_eq!(notes.len(), 5, "{notes:?}");
        assert!(depuis_outil(json!({"couleur": "xyz"}).as_object().unwrap()).is_err());
    }
}
