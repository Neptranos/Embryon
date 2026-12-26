//! Ce qu'Embryon pose dans la discussion : documents, programmes, tableaux, barres
//! d'avancement. Chacun est aussi un vrai fichier (sauf les barres), dans
//! `documents/` ou `projets/` du dossier d'Embryon.
//!
//! Une page ou un programme écrit par le modèle s'affiche dans un cadre isolé : servi par
//! le protocole `embryon-cadre`, sans réseau, et sans accès à la fenêtre ni au coffre.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{anyhow, bail, Context, Result};
use embryon_runtime::projets::{chemin_sur, nom_sur};
use serde::Serialize;
use serde_json::Value;

/// Nom du protocole des cadres isolés.
pub const PROTOCOLE: &str = "embryon-cadre";
/// Dossiers montrables, sous le dossier d'Embryon.
const DOSSIERS: &[&str] = &["documents", "projets"];
/// Règle des cadres : aucun réseau. `sandbox` leur retire l'origine de la fenêtre, donc
/// ses commandes.
const CSP: &str = "sandbox allow-scripts allow-pointer-lock; default-src 'none'; \
    script-src http://embryon-cadre.localhost embryon-cadre: 'unsafe-inline' 'unsafe-eval' blob:; \
    style-src http://embryon-cadre.localhost embryon-cadre: 'unsafe-inline'; \
    img-src http://embryon-cadre.localhost embryon-cadre: data: blob:; \
    media-src http://embryon-cadre.localhost embryon-cadre: data: blob:; \
    font-src http://embryon-cadre.localhost embryon-cadre: data:; \
    connect-src 'none'; form-action 'none'; base-uri 'none'; frame-src 'none'";

/// Élément posé dans la discussion.
#[derive(Debug, Clone, Serialize)]
pub struct Element {
    pub id: String,
    pub genre: String,
    pub titre: String,
    pub contenu: String,
    /// Extension du fichier (md, html, py…).
    pub langage: String,
    /// Chemin relatif au dossier d'Embryon.
    pub fichier: Option<String>,
}

#[derive(Default)]
pub struct Affichage {
    /// Éléments de cette session, par numéro : pour les mettre à jour sur place.
    connus: Mutex<HashMap<String, Element>>,
}

fn extension(genre: &str, langage: &str) -> Result<String> {
    let l = langage.trim().trim_start_matches('.').to_lowercase();
    let e = match (genre, l.as_str()) {
        ("document" | "tableau", _) => "md",
        ("libre", _) => "html",
        (_, "python" | "py") => "py",
        (_, "rust" | "rs") => "rs",
        (_, "javascript" | "js") => "js",
        (_, "typescript" | "ts") => "ts",
        (_, "markdown") => "md",
        (_, "bash" | "shell" | "sh") => "sh",
        (_, "powershell" | "ps1") => "ps1",
        (_, "c++" | "cpp") => "cpp",
        (_, "c#" | "csharp") => "cs",
        (_, "") => "txt",
        (_, x) if x.len() <= 10 && x.chars().all(|c| c.is_ascii_alphanumeric()) => x,
        (_, x) => bail!("langage inconnu : {x}"),
    };
    Ok(e.to_owned())
}

/// Vérifie une progression : `{"etapes":[{"nom","etat"}]}` ou `{"pourcent","note"}`.
fn verifier_progression(contenu: &str) -> Result<()> {
    let v: Value =
        serde_json::from_str(contenu).context("le contenu d'une progression est un JSON")?;
    if let Some(e) = v["etapes"].as_array() {
        if e.is_empty() || e.iter().any(|x| x["nom"].as_str().is_none()) {
            bail!("chaque étape a un nom et un état (fait, en_cours, a_faire)");
        }
        return Ok(());
    }
    match v["pourcent"].as_f64() {
        Some(p) if (0.0..=100.0).contains(&p) => Ok(()),
        _ => bail!("donne « etapes » ou « pourcent » (0 à 100)"),
    }
}

impl Affichage {
    /// Pose ou met à jour un élément, et écrit son fichier. Ce qui est omis reste comme avant.
    pub fn poser(
        &self,
        home: &Path,
        id: &str,
        genre: Option<&str>,
        titre: Option<&str>,
        contenu: Option<&str>,
        langage: Option<&str>,
    ) -> Result<Element> {
        let id = nom_sur(id).map_err(|_| anyhow!("donne un id court, en lettres et chiffres"))?;
        let mut connus = self.connus.lock().unwrap();
        let ancien = connus.get(&id);
        let genre = genre
            .or(ancien.map(|a| a.genre.as_str()))
            .unwrap_or("document")
            .to_owned();
        let titre = titre
            .filter(|t| !t.trim().is_empty())
            .or(ancien.map(|a| a.titre.as_str()))
            .unwrap_or(&id)
            .trim()
            .to_owned();
        let contenu = contenu
            .or(ancien.map(|a| a.contenu.as_str()))
            .ok_or_else(|| anyhow!("contenu manquant, et aucun élément « {id} » à reprendre"))?
            .to_owned();
        let langage = langage
            .or(ancien.map(|a| a.langage.as_str()))
            .unwrap_or_default();
        let mut e = Element {
            langage: String::new(),
            fichier: None,
            id: id.clone(),
            genre,
            titre,
            contenu,
        };
        match e.genre.as_str() {
            "progression" => verifier_progression(&e.contenu)?,
            "fichier" => {
                // Un fichier déjà écrit, par exemple par ecrire_projet.
                let r = relatif(home, &e.contenu)?;
                e.langage = Path::new(&r)
                    .extension()
                    .map(|x| x.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                e.fichier = Some(r);
            }
            "document" | "tableau" | "code" | "libre" => {
                e.langage = extension(&e.genre, langage)?;
                let meme = ancien
                    .filter(|a| a.titre == e.titre && a.langage == e.langage)
                    .and_then(|a| a.fichier.clone());
                e.fichier = Some(ecrire(home, &e, meme)?);
            }
            g => bail!(
                "genre inconnu : {g} (progression, tableau, document, code, fichier ou libre)"
            ),
        }
        connus.insert(id, e.clone());
        Ok(e)
    }
}

/// Écrit le fichier d'un élément. `meme` : le sien, à remplacer (l'ancienne version est
/// gardée à côté) ; sinon un nom libre.
fn ecrire(home: &Path, e: &Element, meme: Option<String>) -> Result<String> {
    let dossier = home.join("documents");
    std::fs::create_dir_all(&dossier)?;
    let r = match meme {
        Some(r) => {
            let f = home.join(&r);
            if let Ok(avant) = std::fs::read(&f) {
                if avant == e.contenu.as_bytes() {
                    return Ok(r);
                }
                let garde = dossier.join("anciennes versions");
                std::fs::create_dir_all(&garde)?;
                let nom = f.file_name().unwrap_or_default().to_string_lossy();
                let date = chrono::Local::now().format("%Y-%m-%d %Hh%Mm%S");
                std::fs::write(garde.join(format!("{date} {nom}")), avant)?;
            }
            r
        }
        None => nom_libre(&dossier, &e.titre, &e.langage),
    };
    std::fs::write(home.join(&r), &e.contenu)?;
    Ok(r)
}

/// Range un fichier déjà fait (image, vidéo) dans `documents/` ; renvoie son chemin relatif.
pub fn ranger(home: &Path, titre: &str, ext: &str, octets: &[u8]) -> Result<String> {
    let dossier = home.join("documents");
    std::fs::create_dir_all(&dossier)?;
    let r = nom_libre(&dossier, titre, ext);
    std::fs::write(home.join(&r), octets)?;
    Ok(r)
}

/// Chemin relatif encore libre pour ce titre.
fn nom_libre(dossier: &Path, titre: &str, ext: &str) -> String {
    let base = nom_de(titre);
    let nom = (1..)
        .map(|i| match i {
            1 => format!("{base}.{ext}"),
            i => format!("{base} ({i}).{ext}"),
        })
        .find(|n| !dossier.join(n).exists())
        .expect("suite sans fin");
    format!("documents/{nom}")
}

/// Nom de fichier lisible tiré d'un titre.
fn nom_de(titre: &str) -> String {
    let n: String = titre
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                ' '
            } else {
                c
            }
        })
        .take(80)
        .collect();
    let n = n.split_whitespace().collect::<Vec<_>>().join(" ");
    let n = n.trim_matches(['.', ' ']);
    // Noms réservés de Windows.
    let reserve = ["con", "prn", "aux", "nul"].contains(&n.to_lowercase().as_str());
    if n.is_empty() || reserve {
        "document".into()
    } else {
        n.into()
    }
}

/// Chemin relatif au dossier d'Embryon, seulement dans les dossiers montrables.
pub fn relatif(home: &Path, chemin: &str) -> Result<String> {
    let c = chemin.trim().trim_matches('"');
    let p = Path::new(c);
    let r = if p.is_absolute() {
        p.strip_prefix(home)
            .map_err(|_| anyhow!("ce fichier n'est pas dans le dossier d'Embryon"))?
            .to_string_lossy()
            .into_owned()
    } else {
        c.to_owned()
    };
    let r = r.replace('\\', "/");
    existant(home, &r)?;
    Ok(r)
}

/// Le fichier (ou dossier) existe, dans un dossier montrable, sans lien qui en sorte.
pub fn existant(home: &Path, relatif: &str) -> Result<PathBuf> {
    let p = chemin_sur(relatif)?;
    let premier = p.iter().next().unwrap_or_default().to_string_lossy();
    if !DOSSIERS.contains(&premier.as_ref()) {
        bail!("seuls les dossiers « documents » et « projets » d'Embryon se montrent ici");
    }
    let vrai = home
        .join(&p)
        .canonicalize()
        .map_err(|_| anyhow!("ce fichier n'existe pas : {relatif}"))?;
    let racine = home.join(premier.as_ref()).canonicalize()?;
    if !vrai.starts_with(&racine) {
        bail!("ce fichier sort du dossier d'Embryon");
    }
    Ok(vrai)
}

fn mime(p: &Path) -> &'static str {
    match p
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .as_deref()
    {
        Some("html" | "htm") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("json") => "application/json",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("webm") => "video/webm",
        Some("mp4") => "video/mp4",
        Some("wasm") => "application/wasm",
        _ => "text/plain; charset=utf-8",
    }
}

/// Réponse du protocole des cadres.
pub fn servir(home: &Path, uri: &tauri::http::Uri) -> tauri::http::Response<Vec<u8>> {
    let r = decoder(uri.path().trim_start_matches('/'));
    let lu = existant(home, &r).and_then(|p| Ok((std::fs::read(&p)?, mime(&p))));
    let (code, octets, type_) = match lu {
        Ok((o, t)) => (200, o, t),
        Err(e) => (
            404,
            format!("{e:#}").into_bytes(),
            "text/plain; charset=utf-8",
        ),
    };
    tauri::http::Response::builder()
        .status(code)
        .header("content-type", type_)
        .header("content-security-policy", CSP)
        .header("x-content-type-options", "nosniff")
        .header("cache-control", "no-store")
        // Les modules JavaScript d'un cadre sans origine en ont besoin.
        .header("access-control-allow-origin", "*")
        .body(octets)
        .expect("en-têtes fixes")
}

fn decoder(s: &str) -> String {
    let b = s.as_bytes();
    let mut v = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%')
            .then(|| s.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(x) => {
                v.push(x);
                i += 3;
            }
            None => {
                v.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&v).into_owned()
}

/// Page à imprimer : un HTML tel quel, le reste mis en forme depuis le Markdown.
fn page_a_imprimer(titre: &str, ext: &str, texte: &str) -> String {
    if matches!(ext, "html" | "htm" | "svg") {
        return texte.to_owned();
    }
    let proteger = |t: &str| {
        t.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    let corps = if ext == "md" {
        use pulldown_cmark::{html, Event, Options, Parser};
        // Du HTML écrit dans le texte s'imprime tel quel, il n'est pas interprété.
        let p = Parser::new_ext(
            texte,
            Options::ENABLE_TABLES
                | Options::ENABLE_STRIKETHROUGH
                | Options::ENABLE_TASKLISTS
                | Options::ENABLE_FOOTNOTES
                | Options::ENABLE_MATH,
        )
        .map(|e| match e {
            Event::InlineMath(t) => {
                Event::Html(format!("<span class=formule>{}</span>", proteger(&t)).into())
            }
            Event::DisplayMath(t) => {
                Event::Html(format!("<div class=formule>{}</div>", proteger(&t)).into())
            }
            Event::Html(t) | Event::InlineHtml(t) => Event::Text(t),
            e => e,
        });
        let mut s = String::new();
        html::push_html(&mut s, p);
        if s.contains("class=formule") {
            s += "<script>";
            s += include_str!("../ui/lib/katex.js");
            s += "</script><script>for (const e of document.querySelectorAll('.formule')) \
                  katex.render(e.textContent, e, {output: 'mathml', throwOnError: false, \
                  displayMode: e.tagName === 'DIV'})</script>";
        }
        s
    } else {
        format!("<h1>{}</h1><pre>{}</pre>", proteger(titre), proteger(texte))
    };
    format!(
        "<!doctype html><html lang=fr><meta charset=utf-8><title>{}</title><style>\
         body{{font:11pt/1.5 'Segoe UI',system-ui,sans-serif;color:#1b1b1f}}\
         h1{{font-size:20pt;margin:0 0 .6em}}h2{{font-size:15pt;margin:1.4em 0 .4em}}\
         h3{{font-size:12.5pt;margin:1.2em 0 .3em}}h1,h2,h3{{line-height:1.25;break-after:avoid}}\
         table{{border-collapse:collapse;width:100%;margin:1em 0}}\
         th,td{{border:1px solid #c9ccd6;padding:5px 9px;text-align:left;vertical-align:top}}\
         th{{background:#f0f2f7}}tr,pre,blockquote,img{{break-inside:avoid}}\
         code,pre{{font:9.5pt/1.45 Consolas,monospace}}\
         pre{{background:#f5f6fa;padding:10px 12px;border-radius:6px;white-space:pre-wrap}}\
         blockquote{{border-left:3px solid #c9ccd6;margin-left:0;padding-left:12px;color:#444}}\
         a{{color:#1d4fa3}}</style>{corps}</html>",
        proteger(titre)
    )
}

/// Fait un PDF d'un fichier montrable, à côté de lui. Rend son chemin relatif.
pub fn en_pdf(app: &tauri::AppHandle, home: &Path, relatif: &str) -> Result<String> {
    let source = existant(home, relatif)?;
    let texte = std::fs::read_to_string(&source).context("ce fichier n'est pas du texte")?;
    let nom = source
        .file_stem()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = source
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let pdf = moteur_pdf(app, home, &page_a_imprimer(&nom, &ext, &texte))?;
    let sortie = Path::new(relatif).with_extension("pdf");
    let sortie = sortie.to_string_lossy().replace('\\', "/");
    std::fs::write(home.join(&sortie), pdf)
        .context("PDF non écrit : il est peut-être ouvert dans un autre programme")?;
    Ok(sortie)
}

/// Une page cachée de WebView2, avec son propre profil, ouverte le temps d'imprimer.
#[cfg(windows)]
fn moteur_pdf(app: &tauri::AppHandle, home: &Path, html: &str) -> Result<Vec<u8>> {
    use std::time::{Duration, Instant};
    static UN_SEUL: Mutex<()> = Mutex::new(());
    let _un = UN_SEUL.lock().unwrap_or_else(|e| e.into_inner());
    let profil = home.join("impression");
    std::fs::create_dir_all(&profil)?;
    embryon_browser::externe::clear_devtools_port(&profil);
    let w = tauri::WebviewWindowBuilder::new(
        app,
        "impression",
        tauri::WebviewUrl::External("about:blank".parse().expect("about:blank")),
    )
    .visible(false)
    .skip_taskbar(true)
    .data_directory(profil.clone())
    .additional_browser_args("--disable-features=msWebOOUI,msPdfOOUI --remote-debugging-port=0")
    .build()?;
    let t0 = Instant::now();
    let r = loop {
        if let Some(ws) = embryon_browser::externe::devtools_ws(&profil) {
            break embryon_browser::imprimer(&ws, html);
        }
        if t0.elapsed() > Duration::from_secs(30) {
            break Err(anyhow!("le moteur d'impression n'a pas démarré en 30 s"));
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let _ = w.destroy();
    r
}

#[cfg(not(windows))]
fn moteur_pdf(_app: &tauri::AppHandle, _home: &Path, _html: &str) -> Result<Vec<u8>> {
    bail!("l'impression en PDF n'existe que sous Windows")
}

type Reponse<T> = std::result::Result<T, String>;

fn dossier(app: &tauri::AppHandle) -> PathBuf {
    use tauri::Manager;
    app.state::<embryon_core::Config>().home.clone()
}

/// Remet en forme un élément d'une discussion rouverte ; son fichier peut avoir disparu.
#[tauri::command]
pub fn element_relire(app: tauri::AppHandle, element: Value) -> Element {
    let texte = |c: &str| match &element[c] {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        v => v.to_string(),
    };
    let genre = match texte("genre") {
        g if g.is_empty() => "document".into(),
        g => g,
    };
    let fichier = relatif(&dossier(&app), &texte("chemin")).ok();
    let langage = fichier
        .as_deref()
        .and_then(|f| Path::new(f).extension())
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    Element {
        id: texte("id"),
        titre: Some(texte("titre"))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| texte("id")),
        contenu: texte("contenu"),
        genre,
        langage,
        fichier,
    }
}

/// Ouvre un fichier avec le programme habituel de Windows, ou montre-le dans son dossier.
#[tauri::command]
pub fn element_ouvrir(app: tauri::AppHandle, fichier: String, montrer: bool) -> Reponse<()> {
    let p = existant(&dossier(&app), &fichier).map_err(|e| format!("{e:#}"))?;
    // Un script s'exécuterait hors du bac à sable : on ne fait que le montrer.
    const LISIBLES: &[&str] = &[
        "md", "txt", "csv", "json", "pdf", "html", "htm", "svg", "png", "jpg", "jpeg", "webp",
        "webm", "mp4",
    ];
    let lisible = p
        .extension()
        .is_some_and(|e| LISIBLES.contains(&e.to_string_lossy().to_lowercase().as_str()));
    // L'explorateur ne comprend pas le préfixe « \\?\ » des chemins canoniques.
    let clair = p.to_string_lossy().trim_start_matches(r"\\?\").to_owned();
    let mut c = std::process::Command::new("explorer.exe");
    if p.is_dir() || (lisible && !montrer) {
        c.arg(&clair);
    } else {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.raw_arg(format!("/select,\"{clair}\""));
        }
    }
    c.spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Fait le PDF d'un fichier de la discussion, puis l'ouvre.
#[tauri::command]
pub async fn element_pdf(app: tauri::AppHandle, fichier: String) -> Reponse<String> {
    let a = app.clone();
    let r = tauri::async_runtime::spawn_blocking(move || en_pdf(&a, &dossier(&a), &fichier))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("{e:#}"))?;
    element_ouvrir(app, r.clone(), false)?;
    Ok(r)
}

/// Lance un programme Python de la discussion dans le bac à sable.
#[tauri::command]
pub async fn element_essayer(app: tauri::AppHandle, fichier: String) -> Reponse<Value> {
    tauri::async_runtime::spawn_blocking(move || -> Result<Value> {
        let home = dossier(&app);
        let code = std::fs::read_to_string(existant(&home, &fichier)?)?;
        let bac = home.join("bac-a-sable");
        let py = embryon_sandbox::Python::charger(
            &home.join("outils").join("python-wasi"),
            &bac.join("travail"),
            &bac.join("cache"),
        )?;
        let r = py.executer(&code, &embryon_sandbox::Limites::default())?;
        Ok(serde_json::json!({
            "reussi": r.code == Some(0),
            "arrete": r.temps_depasse,
            "sortie": r.sortie,
            "erreurs": r.erreurs,
        }))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| format!("{e:#}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dossier_neuf(nom: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("embryon-aff-{nom}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn poser_puis_mettre_a_jour() {
        let h = dossier_neuf("poser");
        let a = Affichage::default();
        let e = a
            .poser(&h, "r1", None, Some("Bilan : été/2026"), Some("# Un"), None)
            .unwrap();
        assert_eq!(e.fichier.as_deref(), Some("documents/Bilan été 2026.md"));
        // Même élément : même fichier, l'ancienne version est gardée.
        let e = a.poser(&h, "r1", None, None, Some("# Deux"), None).unwrap();
        assert_eq!(e.fichier.as_deref(), Some("documents/Bilan été 2026.md"));
        assert_eq!(
            std::fs::read_to_string(h.join("documents/Bilan été 2026.md")).unwrap(),
            "# Deux"
        );
        assert_eq!(
            std::fs::read_dir(h.join("documents/anciennes versions"))
                .unwrap()
                .count(),
            1
        );
        // Autre élément au même titre : rien n'est écrasé.
        let e = a
            .poser(&h, "r2", None, Some("Bilan : été/2026"), Some("x"), None)
            .unwrap();
        assert_eq!(
            e.fichier.as_deref(),
            Some("documents/Bilan été 2026 (2).md")
        );
        assert!(a.poser(&h, "r3", None, None, None, None).is_err());
        let p = |c| a.poser(&h, "p", Some("progression"), None, Some(c), None);
        assert!(p(r#"{"pourcent": 40}"#).unwrap().fichier.is_none());
        assert!(p(r#"{"etapes":[{"nom":"Lire","etat":"fait"}]}"#).is_ok());
        assert!(p(r#"{"pourcent": 140}"#).is_err());
        assert!(p("bientôt").is_err());
        let _ = std::fs::remove_dir_all(&h);
    }

    #[test]
    fn rien_hors_des_dossiers_montrables() {
        let h = dossier_neuf("hors");
        std::fs::create_dir_all(h.join("documents")).unwrap();
        std::fs::create_dir_all(h.join("coffre")).unwrap();
        std::fs::write(h.join("coffre/cle.txt"), "secret").unwrap();
        std::fs::write(h.join("documents/a b.html"), "<p>ok").unwrap();
        for c in [
            "coffre/cle.txt",
            "documents/../coffre/cle.txt",
            "/etc/passwd",
            "",
        ] {
            assert!(existant(&h, c).is_err(), "{c}");
        }
        let get = |u: &str| servir(&h, &u.parse().unwrap());
        let r = get("http://embryon-cadre.localhost/documents/a%20b.html");
        assert_eq!(
            (r.status().as_u16(), r.body().as_slice()),
            (200, &b"<p>ok"[..])
        );
        let csp = r.headers()["content-security-policy"].to_str().unwrap();
        assert!(csp.contains("sandbox allow-scripts") && !csp.contains("allow-same-origin"));
        assert!(csp.contains("connect-src 'none'"));
        let r = get("http://embryon-cadre.localhost/documents/%2e%2e/coffre/cle.txt");
        assert_eq!(r.status().as_u16(), 404);
        let _ = std::fs::remove_dir_all(&h);
    }

    #[test]
    fn page_imprimee_sans_html_actif() {
        let p = page_a_imprimer("T", "md", "# Été\n\n<script>x()</script>\n\n|a|\n|-|\n|1|");
        assert!(
            page_a_imprimer("T", "md", "Soit $x<1$.").contains("<span class=formule>x&lt;1</span>")
        );
        assert!(p.contains("<h1>Été</h1>") && p.contains("<td>1</td>"));
        assert!(!p.contains("<script>"));
    }
}
