//! Le JSON écrit par le modèle dans un argument d'outil.

use serde_json::Value;

/// Lit une valeur. Des fermetures en trop après une valeur complète (« {…}} ») ne changent rien à ce
/// qu'elle dit : elles sont ignorées. Tout autre reste est refusé, sans rien deviner.
pub fn lire(texte: &str) -> serde_json::Result<Value> {
    let mut suite = serde_json::Deserializer::from_str(texte).into_iter::<Value>();
    if let Some(Ok(v)) = suite.next() {
        if (v.is_object() || v.is_array()) && que_des_fermetures(&texte[suite.byte_offset()..]) {
            return Ok(v);
        }
    }
    serde_json::from_str(texte)
}

/// Rien que des accolades ou des crochets fermants.
pub fn que_des_fermetures(reste: &str) -> bool {
    reste
        .chars()
        .all(|c| c.is_whitespace() || c == '}' || c == ']')
}

#[cfg(test)]
mod tests {
    use super::lire;

    #[test]
    fn fermetures_en_trop() {
        let attendu = serde_json::json!({"notes": [{"hz": 440}]});
        for t in [
            r#"{"notes":[{"hz":440}]}"#,
            r#"{"notes":[{"hz":440}]}}"#,
            "{\"notes\":[{\"hz\":440}]}]}\n",
        ] {
            assert_eq!(lire(t).unwrap(), attendu, "{t}");
        }
        for t in [
            r#"{"notes":[{"hz":440}}"#,
            r#"{"notes":[]},"vibrato":1}"#,
            r#"{"notes":[]}{"notes":[]}"#,
            "440}",
            "",
        ] {
            assert!(lire(t).is_err(), "{t}");
        }
    }
}
