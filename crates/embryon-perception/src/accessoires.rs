//! Accessoires branchés : appareils USB, micros et haut-parleurs, écrans, caméras.
//! Lecture seule : Embryon voit ce qui est branché ; piloter un appareil
//! demandera la validation de Jérémie (plus tard).

use std::collections::BTreeSet;

use serde::Serialize;

/// Un accessoire.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Accessoire {
    /// Famille : `usb`, `audio-entree`, `audio-sortie`, `ecran`, `camera`.
    pub famille: String,
    /// Nom lisible.
    pub nom: String,
    /// Détail (fabricant, identifiants…).
    pub detail: String,
}

/// Accessoire branché ou débranché.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Changement {
    /// Branchés depuis la dernière fois.
    pub branches: Vec<Accessoire>,
    /// Débranchés.
    pub debranches: Vec<Accessoire>,
}

/// Classe USB lisible.
pub fn classe_usb(c: u8) -> &'static str {
    match c {
        0x01 => "audio",
        0x02 | 0x0a => "communication",
        0x03 => "clavier/souris/manette (HID)",
        0x06 => "appareil photo",
        0x07 => "imprimante",
        0x08 => "stockage",
        0x09 => "concentrateur",
        0x0e => "vidéo",
        0xe0 => "sans fil (Bluetooth…)",
        0xef => "composite",
        0xff => "spécifique au fabricant",
        _ => "appareil",
    }
}

fn usb() -> Vec<Accessoire> {
    use nusb::MaybeFuture;
    let Ok(devices) = nusb::list_devices().wait() else {
        return Vec::new();
    };
    devices
        .filter(|d| d.class() != 0x09) // concentrateurs
        .map(|d| {
            let classe = if d.class() == 0 {
                d.interfaces()
                    .next()
                    .map(|i| classe_usb(i.class()))
                    .unwrap_or("appareil")
            } else {
                classe_usb(d.class())
            };
            let nom = d
                .product_string()
                .map(str::to_owned)
                .unwrap_or_else(|| format!("appareil {classe}"));
            let fab = d.manufacturer_string().unwrap_or("fabricant inconnu");
            Accessoire {
                famille: "usb".into(),
                nom,
                detail: format!(
                    "{classe}, {fab} ({:04x}:{:04x})",
                    d.vendor_id(),
                    d.product_id()
                ),
            }
        })
        .collect()
}

#[cfg(windows)]
fn audio() -> Vec<Accessoire> {
    use cpal::traits::{DeviceTrait, HostTrait};
    let host = cpal::default_host();
    let mut v = Vec::new();
    if let Ok(inputs) = host.input_devices() {
        for d in inputs {
            let nom = d
                .description()
                .map(|x| x.name().to_string())
                .unwrap_or_else(|_| "micro".into());
            v.push(Accessoire {
                famille: "audio-entree".into(),
                nom,
                detail: "micro".into(),
            });
        }
    }
    if let Ok(outputs) = host.output_devices() {
        for d in outputs {
            let nom = d
                .description()
                .map(|x| x.name().to_string())
                .unwrap_or_else(|_| "haut-parleur".into());
            v.push(Accessoire {
                famille: "audio-sortie".into(),
                nom,
                detail: "haut-parleur / casque".into(),
            });
        }
    }
    v
}

#[cfg(not(windows))]
fn audio() -> Vec<Accessoire> {
    Vec::new()
}

/// Tout ce qui est branché.
pub fn lister() -> Vec<Accessoire> {
    let mut v = usb();
    v.extend(audio());
    for e in crate::ecran::lister() {
        v.push(Accessoire {
            famille: "ecran".into(),
            nom: e.nom,
            detail: format!(
                "{}×{}{}",
                e.largeur,
                e.hauteur,
                if e.principal { ", principal" } else { "" }
            ),
        });
    }
    for c in crate::camera::lister() {
        v.push(Accessoire {
            famille: "camera".into(),
            nom: c.nom,
            detail: format!("caméra n° {}", c.index),
        });
    }
    v.sort();
    v.dedup();
    v
}

/// Compare deux relevés.
pub fn difference(avant: &[Accessoire], apres: &[Accessoire]) -> Option<Changement> {
    let a: BTreeSet<_> = avant.iter().collect();
    let b: BTreeSet<_> = apres.iter().collect();
    let branches: Vec<Accessoire> = b.difference(&a).map(|x| (*x).clone()).collect();
    let debranches: Vec<Accessoire> = a.difference(&b).map(|x| (*x).clone()).collect();
    if branches.is_empty() && debranches.is_empty() {
        None
    } else {
        Some(Changement {
            branches,
            debranches,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acc(nom: &str) -> Accessoire {
        Accessoire {
            famille: "usb".into(),
            nom: nom.into(),
            detail: String::new(),
        }
    }

    #[test]
    fn difference_des_releves() {
        let avant = vec![acc("clavier"), acc("souris")];
        let apres = vec![acc("clavier"), acc("manette")];
        let c = difference(&avant, &apres).unwrap();
        assert_eq!(c.branches, vec![acc("manette")]);
        assert_eq!(c.debranches, vec![acc("souris")]);
        assert!(difference(&avant, &avant).is_none());
    }

    #[test]
    fn lister_ne_plante_pas() {
        // Dans un conteneur sans USB, la liste peut être vide.
        let _ = lister();
        assert_eq!(classe_usb(0x03), "clavier/souris/manette (HID)");
    }
}
