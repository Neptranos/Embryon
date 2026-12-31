//! Appels d'outils au format natif de Gemma 4.
//!
//! Repris du modèle Jinja officiel (`google-gemma-4-31B-it.jinja`, dépôt llama.cpp) :
//!
//! ```text
//! <|turn>system\n{système}<|tool>declaration:NOM{description:<|"|>…<|"|>,parameters:{…}}<tool|><turn|>\n
//! … le modèle écrit : <|tool_call>call:NOM{clé:<|"|>valeur<|"|>}<tool_call|>
//! … on répond, dans le même tour : <|tool_response>response:NOM{clé:valeur}<tool_response|>
//! … et le modèle continue sa réponse.
//! ```
//!
//! Les chaînes sont entourées du jeton `<|"|>`, les clés des arguments sont nues et
//! triées par ordre alphabétique.

use std::collections::BTreeMap;

use anyhow::{bail, Result};
use serde::Serialize;
use serde_json::{Map, Value};

/// Délimiteur de chaîne de Gemma 4.
pub const QUOTE: &str = "<|\"|>";
/// Ouverture d'un appel d'outil (écrit par le modèle).
pub const CALL_OPEN: &str = "<|tool_call>";
/// Fermeture d'un appel d'outil.
pub const CALL_CLOSE: &str = "<tool_call|>";

/// Type d'un paramètre d'outil.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ParamType {
    /// Texte.
    String,
    /// Nombre entier.
    Integer,
    /// Nombre.
    Number,
    /// Vrai/faux.
    Boolean,
}

impl ParamType {
    fn upper(self) -> &'static str {
        match self {
            ParamType::String => "STRING",
            ParamType::Integer => "INTEGER",
            ParamType::Number => "NUMBER",
            ParamType::Boolean => "BOOLEAN",
        }
    }
}

/// Un paramètre d'outil.
#[derive(Debug, Clone, Serialize)]
pub struct ToolParam {
    /// Nom.
    pub name: String,
    /// Description pour le modèle.
    pub description: String,
    /// Type.
    pub kind: ParamType,
    /// Obligatoire ?
    pub required: bool,
    /// Valeurs permises (texte seulement).
    pub choices: Vec<String>,
}

impl ToolParam {
    /// Paramètre obligatoire.
    pub fn required(name: &str, kind: ParamType, description: &str) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            kind,
            required: true,
            choices: Vec::new(),
        }
    }

    /// Paramètre facultatif.
    pub fn optional(name: &str, kind: ParamType, description: &str) -> Self {
        Self {
            required: false,
            ..Self::required(name, kind, description)
        }
    }
}

/// Un outil proposé au modèle.
#[derive(Debug, Clone, Serialize)]
pub struct ToolSpec {
    /// Nom (lettres, chiffres, `_`).
    pub name: String,
    /// Ce que fait l'outil, pour le modèle.
    pub description: String,
    /// Paramètres.
    pub params: Vec<ToolParam>,
    /// Taille d'un appel, en octets, qu'aucun usage normal n'atteint : au-delà, il est coupé. À ne
    /// mettre que sur un outil sans texte libre ; un code ou un document n'en a jamais.
    #[serde(skip)]
    pub taille_max: Option<usize>,
}

impl ToolSpec {
    /// Nouvel outil.
    pub fn new(name: &str, description: &str, params: Vec<ToolParam>) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            params,
            taille_max: None,
        }
    }

    /// Coupe un appel plus long que `octets`.
    pub fn au_plus(mut self, octets: usize) -> Self {
        self.taille_max = Some(octets);
        self
    }
}

fn q(s: &str) -> String {
    format!("{QUOTE}{}{QUOTE}", crate::format::neutre(s))
}

/// Rend une déclaration d'outil (`<|tool>declaration:…<tool|>`).
pub fn render_declaration(tool: &ToolSpec) -> String {
    let mut out = format!(
        "<|tool>declaration:{}{{description:{}",
        tool.name,
        q(&tool.description)
    );
    out.push_str(",parameters:{");
    // Propriétés triées par nom, comme `dictsort` dans le modèle Jinja.
    let sorted: BTreeMap<&str, &ToolParam> =
        tool.params.iter().map(|p| (p.name.as_str(), p)).collect();
    if !sorted.is_empty() {
        out.push_str("properties:{");
        let mut first = true;
        for (name, p) in &sorted {
            if !first {
                out.push(',');
            }
            first = false;
            out.push_str(name);
            out.push_str(":{");
            let mut parts = Vec::new();
            if !p.description.is_empty() {
                parts.push(format!("description:{}", q(&p.description)));
            }
            if p.kind == ParamType::String && !p.choices.is_empty() {
                let list: Vec<String> = p.choices.iter().map(|c| q(c)).collect();
                parts.push(format!("enum:[{}]", list.join(",")));
            }
            parts.push(format!("type:{}", q(p.kind.upper())));
            out.push_str(&parts.join(","));
            out.push('}');
        }
        out.push_str("},");
    }
    let required: Vec<String> = tool
        .params
        .iter()
        .filter(|p| p.required)
        .map(|p| q(&p.name))
        .collect();
    if !required.is_empty() {
        out.push_str(&format!("required:[{}],", required.join(",")));
    }
    out.push_str(&format!("type:{}}}", q("OBJECT")));
    out.push_str("}<tool|>");
    out
}

/// Rend toutes les déclarations, à coller juste après le texte système.
pub fn render_declarations(tools: &[ToolSpec]) -> String {
    tools.iter().map(render_declaration).collect()
}

/// Rend une valeur au format des arguments Gemma 4 (`format_argument`, clés nues).
pub fn format_value(v: &Value) -> String {
    match v {
        Value::String(s) => q(s),
        Value::Bool(b) => b.to_string(),
        Value::Null => "null".into(),
        Value::Number(n) => n.to_string(),
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(format_value).collect();
            format!("[{}]", parts.join(","))
        }
        Value::Object(map) => {
            let sorted: BTreeMap<&String, &Value> = map.iter().collect();
            let parts: Vec<String> = sorted
                .iter()
                .map(|(k, v)| format!("{k}:{}", format_value(v)))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
    }
}

/// Bloc de réponse d'un outil (`<|tool_response>response:NOM{…}<tool_response|>`).
/// Un objet est rendu clé par clé ; toute autre valeur devient `{value:…}`.
pub fn render_response(name: &str, response: &Value) -> String {
    let body = match response {
        Value::Object(_) => format_value(response),
        other => format!("{{value:{}}}", format_value(other)),
    };
    format!("<|tool_response>response:{name}{body}<tool_response|>")
}

/// Un appel d'outil écrit par le modèle.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ToolCall {
    /// Nom de l'outil.
    pub name: String,
    /// Arguments.
    pub args: Map<String, Value>,
}

impl ToolCall {
    /// Argument texte.
    pub fn str(&self, key: &str) -> Option<&str> {
        self.args.get(key).and_then(Value::as_str)
    }

    /// Argument entier (accepte aussi un nombre écrit en texte).
    pub fn int(&self, key: &str) -> Option<i64> {
        match self.args.get(key)? {
            Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
            Value::String(s) => s.trim().parse().ok(),
            _ => None,
        }
    }
}

/// Lit le texte d'un appel : `call:NOM{clé:valeur,…}` (sans les jetons d'ouverture
/// et de fermeture).
pub fn parse_call(text: &str) -> Result<ToolCall> {
    let text = text.trim();
    let rest = text
        .strip_prefix("call:")
        .ok_or_else(|| anyhow::anyhow!("appel d'outil illisible : {text}"))?;
    let brace = rest
        .find('{')
        .ok_or_else(|| anyhow::anyhow!("appel d'outil sans arguments : {text}"))?;
    let name = rest[..brace].trim().to_owned();
    if name.is_empty() {
        bail!("appel d'outil sans nom : {text}");
    }
    let mut p = Parser {
        s: &rest[brace..],
        i: 0,
    };
    let args = match p.value()? {
        Value::Object(m) => m,
        _ => bail!("arguments d'outil invalides : {text}"),
    };
    // Une fermeture trop tôt perdrait en silence les arguments suivants : une action partirait
    // sans eux.
    if !embryon_core::json::que_des_fermetures(p.rest()) {
        bail!(
            "accolade fermante en trop, la suite est perdue : {}",
            p.rest().chars().take(80).collect::<String>()
        );
    }
    Ok(ToolCall { name, args })
}

struct Parser<'a> {
    s: &'a str,
    i: usize,
}

impl Parser<'_> {
    fn rest(&self) -> &str {
        &self.s[self.i..]
    }

    fn skip_ws(&mut self) {
        while let Some(c) = self.rest().chars().next() {
            if c.is_whitespace() {
                self.i += c.len_utf8();
            } else {
                break;
            }
        }
    }

    fn eat(&mut self, token: &str) -> bool {
        self.skip_ws();
        if self.rest().starts_with(token) {
            self.i += token.len();
            true
        } else {
            false
        }
    }

    fn quoted(&mut self) -> Result<String> {
        // Déjà après l'ouverture.
        match self.rest().find(QUOTE) {
            Some(end) => {
                let s = self.rest()[..end].to_owned();
                self.i += end + QUOTE.len();
                Ok(s)
            }
            None => bail!("chaîne non refermée"),
        }
    }

    fn key(&mut self) -> Result<String> {
        self.skip_ws();
        if self.eat(QUOTE) {
            return self.quoted();
        }
        if self.eat("\"") {
            let end = self
                .rest()
                .find('"')
                .ok_or_else(|| anyhow::anyhow!("clé non refermée"))?;
            let k = self.rest()[..end].to_owned();
            self.i += end + 1;
            return Ok(k);
        }
        let end = self
            .rest()
            .find(':')
            .ok_or_else(|| anyhow::anyhow!("clé sans valeur"))?;
        let k = self.rest()[..end].trim().to_owned();
        self.i += end;
        Ok(k)
    }

    fn value(&mut self) -> Result<Value> {
        self.skip_ws();
        if self.eat(QUOTE) {
            return Ok(Value::String(self.quoted()?));
        }
        if self.eat("\"") {
            // Tolérance : guillemets JSON ordinaires.
            let end = self
                .rest()
                .find('"')
                .ok_or_else(|| anyhow::anyhow!("chaîne non refermée"))?;
            let v = self.rest()[..end].to_owned();
            self.i += end + 1;
            return Ok(Value::String(v));
        }
        if self.eat("{") {
            let mut map = Map::new();
            if self.eat("}") {
                return Ok(Value::Object(map));
            }
            loop {
                let k = self.key()?;
                if !self.eat(":") {
                    bail!("« : » attendu après {k}");
                }
                let v = self.value()?;
                map.insert(k, v);
                if self.eat(",") {
                    continue;
                }
                if self.eat("}") {
                    return Ok(Value::Object(map));
                }
                bail!("« , » ou « }} » attendu");
            }
        }
        if self.eat("[") {
            let mut items = Vec::new();
            if self.eat("]") {
                return Ok(Value::Array(items));
            }
            loop {
                items.push(self.value()?);
                if self.eat(",") {
                    continue;
                }
                if self.eat("]") {
                    return Ok(Value::Array(items));
                }
                bail!("« , » ou « ] » attendu");
            }
        }
        // Littéral : nombre, true, false, null.
        let end = self
            .rest()
            .find([',', '}', ']'])
            .unwrap_or(self.rest().len());
        let lit = self.rest()[..end].trim().to_owned();
        self.i += end;
        Ok(match lit.as_str() {
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            "null" => Value::Null,
            _ => serde_json::from_str::<serde_json::Number>(&lit)
                .map(Value::Number)
                .unwrap_or(Value::String(lit)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn declaration_matches_official_template() {
        let tool = ToolSpec::new(
            "get_current_temperature",
            "Gets the current temperature for a given location.",
            vec![ToolParam::required(
                "location",
                ParamType::String,
                "The city name, e.g. San Francisco",
            )],
        );
        // Sortie du modèle Jinja officiel pour cet outil.
        assert_eq!(
            render_declaration(&tool),
            "<|tool>declaration:get_current_temperature{description:<|\"|>Gets the current \
             temperature for a given location.<|\"|>,parameters:{properties:{location:{description:\
             <|\"|>The city name, e.g. San Francisco<|\"|>,type:<|\"|>STRING<|\"|>}},required:\
             [<|\"|>location<|\"|>],type:<|\"|>OBJECT<|\"|>}}<tool|>"
        );
    }

    #[test]
    fn declaration_without_params() {
        let tool = ToolSpec::new("regarder_ecran", "Regarde l'écran.", vec![]);
        assert_eq!(
            render_declaration(&tool),
            "<|tool>declaration:regarder_ecran{description:<|\"|>Regarde l'écran.<|\"|>,\
             parameters:{type:<|\"|>OBJECT<|\"|>}}<tool|>"
        );
    }

    #[test]
    fn parse_call_with_strings_and_numbers() {
        let c = parse_call(
            "call:cliquer{element:12,texte:<|\"|>Bonjour, {monde}<|\"|>,ok:true,l:[1,<|\"|>a<|\"|>]}",
        )
        .unwrap();
        assert_eq!(c.name, "cliquer");
        assert_eq!(c.int("element"), Some(12));
        assert_eq!(c.str("texte"), Some("Bonjour, {monde}"));
        assert_eq!(c.args["ok"], json!(true));
        assert_eq!(c.args["l"], json!([1, "a"]));
    }

    #[test]
    fn parse_call_empty_and_quoted_keys() {
        assert!(parse_call("call:lire_page{}").unwrap().args.is_empty());
        let c = parse_call("call:x{<|\"|>a b<|\"|>:\"y\"}").unwrap();
        assert_eq!(c.str("a b"), Some("y"));
        assert!(parse_call("rien").is_err());
        assert_eq!(parse_call("call:x{a:1}}").unwrap().int("a"), Some(1));
        assert!(parse_call("call:x{a:{b:1}},c:2}").is_err());
    }

    #[test]
    fn response_format() {
        assert_eq!(
            render_response("meteo", &json!({"weather": "sunny", "temperature": 15})),
            "<|tool_response>response:meteo{temperature:15,weather:<|\"|>sunny<|\"|>}<tool_response|>"
        );
        assert_eq!(
            render_response("x", &json!("ok")),
            "<|tool_response>response:x{value:<|\"|>ok<|\"|>}<tool_response|>"
        );
    }

    #[test]
    fn round_trip() {
        let v = json!({"b": [1, 2], "a": {"c": "d"}});
        let c = parse_call(&format!("call:t{}", format_value(&v))).unwrap();
        assert_eq!(Value::Object(c.args), v);
    }
}
