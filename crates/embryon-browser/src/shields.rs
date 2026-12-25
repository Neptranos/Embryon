//! Shields d'Embryon : le moteur de blocage de Brave (`adblock-rust`, MPL-2.0)
//! avec les listes de filtres qu'utilise Brave (EasyList, EasyPrivacy, uBlock
//! Origin, listes Brave).
//!
//! - Blocage réseau : chaque requête de la page (image, script, XHR…) est
//!   vérifiée avant de partir ; pubs et traqueurs ne sont jamais chargés.
//! - Filtrage cosmétique : les emplacements de pub restants sont masqués (CSS).

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use adblock::lists::{FilterSet, ParseOptions};
use adblock::request::Request;
use adblock::Engine;
use anyhow::{Context, Result};

/// Listes de filtres utilisées par Brave (téléchargées par les scripts d'installation).
pub const LISTES: &[(&str, &str)] = &[
    ("easylist.txt", "https://raw.githubusercontent.com/easylist/easylist/gh-pages/easylist.txt"),
    ("easyprivacy.txt", "https://raw.githubusercontent.com/easylist/easylist/gh-pages/easyprivacy.txt"),
    (
        "ublock-filters.txt",
        "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/filters.txt",
    ),
    (
        "ublock-privacy.txt",
        "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/privacy.txt",
    ),
    (
        "ublock-badware.txt",
        "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/badware.txt",
    ),
    (
        "ublock-unbreak.txt",
        "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/unbreak.txt",
    ),
    (
        "brave-specific.txt",
        "https://raw.githubusercontent.com/brave/adblock-lists/master/brave-lists/brave-specific.txt",
    ),
    (
        "brave-unbreak.txt",
        "https://raw.githubusercontent.com/brave/adblock-lists/master/brave-unbreak.txt",
    ),
];

/// Le bloqueur.
pub struct Shields {
    engine: Mutex<Engine>,
    regles: usize,
    bloques: AtomicU64,
}

impl Shields {
    /// Bloqueur à partir du texte de listes de filtres.
    pub fn from_lists<S: AsRef<str>>(lists: &[S]) -> Self {
        let mut set = FilterSet::new(false);
        let mut regles = 0;
        for l in lists {
            regles += l
                .as_ref()
                .lines()
                .filter(|x| !x.trim().is_empty() && !x.starts_with('!'))
                .count();
            set.add_filter_list(l.as_ref().to_owned(), ParseOptions::default());
        }
        Self {
            engine: Mutex::new(Engine::new_with_filter_set(set)),
            regles,
            bloques: AtomicU64::new(0),
        }
    }

    /// Charge toutes les listes `*.txt` d'un dossier. `None` si aucune.
    pub fn load_dir(dir: &Path) -> Result<Option<Self>> {
        if !dir.is_dir() {
            return Ok(None);
        }
        let mut lists = Vec::new();
        for e in std::fs::read_dir(dir).with_context(|| format!("lecture de {}", dir.display()))? {
            let p = e?.path();
            if p.extension().is_some_and(|x| x == "txt") {
                lists.push(
                    std::fs::read_to_string(&p)
                        .with_context(|| format!("lecture de {}", p.display()))?,
                );
            }
        }
        if lists.is_empty() {
            return Ok(None);
        }
        Ok(Some(Self::from_lists(&lists)))
    }

    /// Nombre approximatif de règles chargées.
    pub fn regles(&self) -> usize {
        self.regles
    }

    /// Requêtes bloquées depuis le démarrage.
    pub fn bloques(&self) -> u64 {
        self.bloques.load(Ordering::Relaxed)
    }

    /// Faut-il bloquer cette requête ? `cdp_type` = type de ressource du protocole
    /// DevTools (`Image`, `Script`, `XHR`…), `source` = adresse de la page.
    pub fn bloquer(&self, url: &str, source: &str, cdp_type: &str) -> bool {
        let Ok(req) = Request::new(url, source, adblock_type(cdp_type), "GET") else {
            return false;
        };
        let bloque = self
            .engine
            .lock()
            .expect("moteur de blocage")
            .check_network_request(&req)
            .should_block();
        if bloque {
            self.bloques.fetch_add(1, Ordering::Relaxed);
        }
        bloque
    }

    /// Feuille de style qui masque les emplacements de pub de cette page (vide si
    /// rien) : règles propres au site, plus règles génériques correspondant aux
    /// classes et identifiants présents dans la page.
    pub fn css_cosmetique(&self, url: &str, classes: &[String], ids: &[String]) -> String {
        let engine = self.engine.lock().expect("moteur de blocage");
        let r = engine.url_cosmetic_resources(url);
        let mut sel: Vec<String> = r.hide_selectors.into_iter().collect();
        if !r.generichide {
            sel.extend(engine.hidden_class_id_selectors(classes, ids, &r.exceptions));
        }
        drop(engine);
        sel.sort();
        sel.dedup();
        // Par paquets : un sélecteur invalide n'annule que son paquet.
        sel.chunks(200)
            .map(|c| format!("{}{{display:none!important}}\n", c.join(",")))
            .collect()
    }
}

/// Script qui renvoie les classes et identifiants de la page (JSON).
pub const CLASSES_IDS_JS: &str = r#"(() => {
  const c = new Set(), i = new Set();
  for (const e of document.querySelectorAll('[class],[id]')) {
    if (c.size + i.size > 5000) break;
    if (e.id) i.add(e.id);
    for (const x of e.classList) c.add(x);
  }
  return JSON.stringify({classes: [...c], ids: [...i]});
})()"#;

/// Type de requête du protocole DevTools → type d'`adblock-rust`.
pub fn adblock_type(cdp: &str) -> &'static str {
    match cdp {
        "Document" => "document",
        "Stylesheet" => "stylesheet",
        "Image" => "image",
        "Media" => "media",
        "Font" => "font",
        "Script" => "script",
        "XHR" | "Fetch" | "EventSource" => "xhr",
        "WebSocket" => "websocket",
        "Ping" => "ping",
        "CSPViolationReport" => "csp_report",
        _ => "other",
    }
}

/// Script qui ajoute la feuille de style cosmétique à la page.
pub fn inject_css_js(css: &str) -> String {
    format!(
        "(() => {{ const s = document.createElement('style'); s.dataset.embryon = 'shields'; \
         s.textContent = {}; (document.head || document.documentElement).appendChild(s); }})()",
        serde_json::to_string(css).unwrap_or_else(|_| "''".into())
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bloque_pubs_et_traqueurs() {
        let s = Shields::from_lists(&[
            "||pub.exemple^\n/banniere-pub/*\n@@||pub.exemple/autorise.js\nexemple.org##.pub\n",
        ]);
        let page = "https://exemple.org/article";
        assert!(s.bloquer("https://pub.exemple/a.js", page, "Script"));
        assert!(s.bloquer("https://exemple.org/banniere-pub/1.png", page, "Image"));
        assert!(!s.bloquer("https://pub.exemple/autorise.js", page, "Script"));
        assert!(!s.bloquer("https://exemple.org/logo.png", page, "Image"));
        assert_eq!(s.bloques(), 2);
        assert!(s
            .css_cosmetique(page, &[], &[])
            .contains(".pub{display:none!important}"));
        assert!(s
            .css_cosmetique("https://ailleurs.fr/", &[], &[])
            .is_empty());
        let g = Shields::from_lists(&["##.banniere\n###encart\n"]);
        let css = g.css_cosmetique("https://a.fr/", &["banniere".into(), "texte".into()], &[]);
        assert!(css.contains(".banniere"), "{css}");
        assert!(!css.contains("#encart"));
    }

    #[test]
    fn listes_connues() {
        assert!(LISTES
            .iter()
            .all(|(f, u)| f.ends_with(".txt") && u.starts_with("https://")));
        assert_eq!(adblock_type("XHR"), "xhr");
        // Le script Windows qui télécharge les listes doit rester aligné.
        let ps = include_str!("../../../scripts/windows/filtres.ps1");
        for (f, u) in LISTES {
            assert!(
                ps.contains(&format!("'{f}'")) && ps.contains(u),
                "{f} absent de filtres.ps1"
            );
        }
    }
}
