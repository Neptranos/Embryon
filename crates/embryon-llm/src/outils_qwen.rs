//! Outils au format natif de Qwen4 : déclarations en JSON, appels en balises.
//!
//! ```text
//! <tool_call>
//! <function=NOM>
//! <parameter=clé>
//! valeur
//! </parameter>
//! </function>
//! </tool_call>
//! ```

use anyhow::{Context, Result};
use serde_json::{Map, Value};

use crate::tools::{ParamType, ToolCall, ToolSpec};

const CONSIGNE_AVANT: &str = "# Tools\n\nYou may call one or more functions to assist with the \
user query.\n\nYou are provided with function signatures within <tools></tools> XML tags:\n<tools>\n";
const CONSIGNE_APRES: &str = "</tools>\n\nIf you choose to call a function, use exactly this \
format:\n<tool_call>\n<function={function-name}>\n<parameter={parameter-name}>\n\
{parameter-value}\n</parameter>\n</function>\n</tool_call>";

fn type_json(k: ParamType) -> &'static str {
    match k {
        ParamType::String => "string",
        ParamType::Integer => "integer",
        ParamType::Number => "number",
        ParamType::Boolean => "boolean",
    }
}

fn chaine(s: &str) -> String {
    Value::from(s).to_string()
}

fn liste<'a>(v: impl Iterator<Item = &'a str>) -> String {
    format!("[{}]", v.map(chaine).collect::<Vec<_>>().join(", "))
}

/// Une déclaration, écrite comme le `tojson` du modèle officiel (espaces après « , » et « : »).
fn declaration(t: &ToolSpec) -> String {
    let props: Vec<String> = t
        .params
        .iter()
        .map(|p| {
            let mut s = format!(
                "{}: {{\"type\": \"{}\", \"description\": {}",
                chaine(&p.name),
                type_json(p.kind),
                chaine(&p.description)
            );
            if p.kind == ParamType::String && !p.choices.is_empty() {
                s.push_str(", \"enum\": ");
                s.push_str(&liste(p.choices.iter().map(String::as_str)));
            }
            s.push('}');
            s
        })
        .collect();
    let requis = liste(
        t.params
            .iter()
            .filter(|p| p.required)
            .map(|p| p.name.as_str()),
    );
    format!(
        "{{\"type\": \"function\", \"function\": {{\"name\": {}, \"description\": {}, \
         \"parameters\": {{\"type\": \"object\", \"properties\": {{{}}}, \"required\": {requis}}}}}}}",
        chaine(&t.name),
        chaine(&t.description),
        props.join(", ")
    )
}

/// Toutes les déclarations, avec la consigne d'appel.
pub(crate) fn declarations(outils: &[ToolSpec]) -> String {
    let mut s = String::from(CONSIGNE_AVANT);
    for t in outils {
        s.push_str(&declaration(t));
        s.push('\n');
    }
    s.push_str(CONSIGNE_APRES);
    s
}

/// Lit un appel (le texte entre `<tool_call>` et `</tool_call>`). Un paramètre texte garde
/// sa valeur telle quelle (code compris) ; les autres sont lus en JSON.
pub(crate) fn lire_appel(texte: &str, outils: &[ToolSpec]) -> Result<ToolCall> {
    let illisible = || format!("appel d'outil illisible : {texte}");
    let (_, reste) = texte.split_once("<function=").with_context(illisible)?;
    let (nom, mut reste) = reste.split_once('>').with_context(illisible)?;
    let nom = nom.trim();
    anyhow::ensure!(!nom.is_empty(), "appel d'outil sans nom : {texte}");
    let spec = outils.iter().find(|o| o.name == nom);
    let mut args = Map::new();
    while let Some((_, r)) = reste.split_once("<parameter=") {
        let (cle, r) = r.split_once('>').with_context(illisible)?;
        let cle = cle.trim();
        // La valeur peut contenir elle-même « </parameter> » (du code, une page) : la vraie
        // fin est suivie d'un autre paramètre ou de la fin de la fonction.
        let (valeur, suite) = couper_valeur(r);
        let valeur = valeur.strip_prefix('\n').unwrap_or(valeur);
        let valeur = valeur.strip_suffix('\n').unwrap_or(valeur);
        let texte_voulu = spec
            .and_then(|s| s.params.iter().find(|p| p.name == cle))
            .is_none_or(|p| p.kind == ParamType::String);
        let v = if texte_voulu {
            Value::from(valeur)
        } else {
            let v = valeur.trim();
            // Python écrit True et False.
            serde_json::from_str(v)
                .or_else(|_| serde_json::from_str(&v.to_lowercase()))
                .unwrap_or_else(|_| Value::from(v))
        };
        args.insert(cle.to_owned(), v);
        reste = suite;
    }
    Ok(ToolCall {
        name: nom.to_owned(),
        args,
    })
}

fn couper_valeur(s: &str) -> (&str, &str) {
    const FIN: &str = "</parameter>";
    for (i, _) in s.match_indices(FIN) {
        let suite = &s[i + FIN.len()..];
        let t = suite.trim_start();
        if t.is_empty() || t.starts_with("<parameter=") || t.starts_with("</function>") {
            return (&s[..i], suite);
        }
    }
    // Fermeture oubliée : tout jusqu'à la fin de la fonction.
    match s.rfind("</function>") {
        Some(i) => (&s[..i], ""),
        None => (s, ""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::ToolParam;
    use serde_json::json;

    fn outils() -> Vec<ToolSpec> {
        vec![ToolSpec::new(
            "ecrire",
            "Écrit un \"fichier\".",
            vec![
                ToolParam::required("texte", ParamType::String, "Contenu"),
                ToolParam::optional("lignes", ParamType::Integer, "Nombre"),
                ToolParam::optional("ok", ParamType::Boolean, "Oui ?"),
            ],
        )]
    }

    #[test]
    fn declarations_en_json_valide() {
        let d = declarations(&outils());
        let ligne = d.lines().find(|l| l.starts_with('{')).unwrap();
        let v: Value = serde_json::from_str(ligne).unwrap();
        assert_eq!(v["function"]["name"], "ecrire");
        assert_eq!(v["function"]["parameters"]["required"], json!(["texte"]));
        assert_eq!(
            v["function"]["parameters"]["properties"]["lignes"]["type"],
            "integer"
        );
        assert!(ligne.starts_with("{\"type\": \"function\", \"function\": {\"name\": "));
        assert!(d.ends_with("</function>\n</tool_call>"));
    }

    #[test]
    fn appel_type_par_la_declaration() {
        let c = lire_appel(
            "\n<function=ecrire>\n<parameter=texte>\n12\n</parameter>\n<parameter=lignes>\n3\n\
             </parameter>\n<parameter=ok>\nTrue\n</parameter>\n</function>\n",
            &outils(),
        )
        .unwrap();
        assert_eq!(c.name, "ecrire");
        assert_eq!(c.str("texte"), Some("12"));
        assert_eq!(c.int("lignes"), Some(3));
        assert_eq!(c.args["ok"], json!(true));
    }

    #[test]
    fn appel_avec_du_code() {
        let code = "a = 1\n\nprint('</parameter>')\n  # fin";
        let c = lire_appel(
            &format!("<function=ecrire>\n<parameter=texte>\n{code}\n</parameter>\n</function>"),
            &outils(),
        )
        .unwrap();
        assert_eq!(c.str("texte"), Some(code));
        assert!(lire_appel("<function=rien>\n</function>", &[])
            .unwrap()
            .args
            .is_empty());
        assert!(lire_appel("bonjour", &[]).is_err());
    }
}
