//! Imprimer une page en PDF, par le moteur Chromium qu'Embryon a déjà (WebView2).
//! La page n'a pas accès au réseau.

use anyhow::{anyhow, bail, Context, Result};
use base64::Engine;
use serde_json::json;

use crate::cdp::Cdp;

/// Rend `html` et l'imprime (A4, pages numérotées). `ws` : adresse DevTools d'un
/// navigateur dont la première page sert de support.
pub fn imprimer(ws: &str, html: &str) -> Result<Vec<u8>> {
    let cdp = Cdp::connect(ws)?;
    let cibles = cdp.call("Target.getTargets", json!({}), None)?;
    let page = cibles["targetInfos"]
        .as_array()
        .and_then(|a| a.iter().find(|t| t["type"] == "page"))
        .and_then(|t| t["targetId"].as_str())
        .ok_or_else(|| anyhow!("page d'impression introuvable"))?
        .to_owned();
    let s = cdp.call(
        "Target.attachToTarget",
        json!({"targetId": page, "flatten": true}),
        None,
    )?["sessionId"]
        .as_str()
        .ok_or_else(|| anyhow!("page d'impression inaccessible"))?
        .to_owned();
    let appel = |m: &str, p| cdp.call(m, p, Some(&s));
    appel("Page.enable", json!({}))?;
    // Rien ne sort : ni image distante, ni police, ni script d'ailleurs.
    appel("Network.enable", json!({}))?;
    appel(
        "Network.emulateNetworkConditions",
        json!({"offline": true, "latency": 0, "downloadThroughput": 0, "uploadThroughput": 0}),
    )?;
    let cadre = appel("Page.getFrameTree", json!({}))?["frameTree"]["frame"]["id"].clone();
    appel(
        "Page.setDocumentContent",
        json!({"frameId": cadre, "html": html}),
    )?;
    // Le temps que les dessins faits par script soient là.
    appel(
        "Runtime.evaluate",
        json!({
            "expression": "document.fonts.ready.then(() => new Promise(r => setTimeout(r, 300)))",
            "awaitPromise": true
        }),
    )?;
    let r = cdp.call_timeout(
        "Page.printToPDF",
        json!({
            "printBackground": true,
            "preferCSSPageSize": true,
            "paperWidth": 8.27, "paperHeight": 11.69,
            "marginTop": 0.7, "marginBottom": 0.8, "marginLeft": 0.75, "marginRight": 0.75,
            "displayHeaderFooter": true,
            "headerTemplate": "<span></span>",
            "footerTemplate": "<div style='width:100%;text-align:center;font:9px sans-serif;color:#777'><span class='pageNumber'></span> / <span class='totalPages'></span></div>",
        }),
        Some(&s),
        std::time::Duration::from_secs(60),
    )?;
    let pdf = base64::engine::general_purpose::STANDARD
        .decode(r["data"].as_str().unwrap_or_default())
        .context("PDF illisible")?;
    if !pdf.starts_with(b"%PDF") {
        bail!("le moteur n'a pas rendu de PDF");
    }
    Ok(pdf)
}
