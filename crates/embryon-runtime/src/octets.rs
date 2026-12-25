//! Fichiers envoyés par la page : du base64 (compact et rapide), ou une liste de nombres.
//!
//! Une photo de 10 Mo en liste de nombres JSON pèse près de 40 Mo et bloque la fenêtre.

use base64::Engine;
use serde::{de, Deserialize, Deserializer};

/// Octets reçus de la page.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum Recu {
    Texte(String),
    Liste(Vec<u8>),
}

impl Recu {
    fn octets<E: de::Error>(self) -> Result<Vec<u8>, E> {
        match self {
            Self::Texte(t) => base64::engine::general_purpose::STANDARD
                .decode(t)
                .map_err(E::custom),
            Self::Liste(v) => Ok(v),
        }
    }
}

/// Pour un champ `Vec<u8>`.
pub fn lire<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
    Recu::deserialize(d)?.octets()
}

/// Pour un champ `Option<Vec<u8>>`.
pub fn lire_option<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Vec<u8>>, D::Error> {
    Option::<Recu>::deserialize(d)?
        .map(Recu::octets)
        .transpose()
}

#[cfg(test)]
mod tests {
    use crate::agent::Request;

    #[test]
    fn base64_ou_nombres() {
        for (json, voulu) in [
            (
                r#"{"type":"send","text":"a","image":"/9g="}"#,
                Some(vec![255, 216]),
            ),
            (
                r#"{"type":"send","text":"a","image":[1,2]}"#,
                Some(vec![1, 2]),
            ),
            (r#"{"type":"send","text":"a","image":null}"#, None),
            (r#"{"type":"send","text":"a"}"#, None),
        ] {
            match serde_json::from_str(json).unwrap() {
                Request::Send { image, .. } => assert_eq!(image, voulu),
                _ => unreachable!(),
            }
        }
        assert!(serde_json::from_str::<Request>(
            r#"{"type":"add_document","name":"a","bytes":"pas du base64 !"}"#
        )
        .is_err());
    }
}
