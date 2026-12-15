//! Lecture des pages en texte nettoyé.
//!
//! - L'article principal est extrait comme le fait le mode lecture de Firefox
//!   (`dom_smoothie`, portage Rust de readability.js), puis rendu en texte simple.
//! - Si la page n'a pas d'article (résultats de recherche, accueil…), toute la page
//!   est rendue en texte, sans scripts ni styles.
//! - Les éléments sur lesquels on peut agir (liens, boutons, champs) sont numérotés
//!   dans la page par un petit script, pour que le modèle puisse dire « clique sur 12 ».

use crate::garde::Element;

/// Script injecté dans la page : numérote les éléments utilisables (attribut
/// `data-embryon`) et renvoie leur description en JSON.
pub const ANNOTATE_JS: &str = r#"(() => {
  const max = 200;
  const sel = 'a[href], button, input:not([type=hidden]), select, textarea, summary, [role=button], [role=link], [role=tab], [role=menuitem], [contenteditable=true]';
  document.querySelectorAll('[data-embryon]').forEach(e => e.removeAttribute('data-embryon'));
  const out = [];
  let n = 0;
  const clean = s => (s || '').replace(/\s+/g, ' ').trim().slice(0, 80);
  for (const e of document.querySelectorAll(sel)) {
    if (n >= max) break;
    const r = e.getBoundingClientRect();
    const st = getComputedStyle(e);
    if (r.width < 2 || r.height < 2 || st.visibility === 'hidden' || st.display === 'none') continue;
    let label = clean(e.getAttribute('aria-label')) || clean(e.innerText) || clean(e.value)
      || clean(e.getAttribute('placeholder')) || clean(e.getAttribute('title')) || clean(e.getAttribute('alt'))
      || clean(e.getAttribute('name'));
    if (!label) { const img = e.querySelector && e.querySelector('img[alt]'); if (img) label = clean(img.alt); }
    if (!label && e.labels && e.labels.length) label = clean(e.labels[0].innerText);
    if (!label) continue;
    n += 1;
    e.setAttribute('data-embryon', String(n));
    const f = e.form || (e.closest && e.closest('form'));
    out.push({
      id: n,
      tag: e.tagName.toLowerCase(),
      type: (e.getAttribute('type') || '').toLowerCase(),
      role: (e.getAttribute('role') || '').toLowerCase(),
      label,
      href: e.href && typeof e.href === 'string' ? e.href : '',
      target: (e.getAttribute('target') || '').toLowerCase(),
      in_form: !!f,
      form_method: f ? (f.getAttribute('method') || 'get').toLowerCase() : '',
      form_password: !!(f && f.querySelector('input[type=password]')),
      form_search: !!(f && (f.getAttribute('role') === 'search' || f.querySelector('input[type=search]'))),
      visible: r.bottom > 0 && r.top < innerHeight && r.right > 0 && r.left < innerWidth
    });
  }
  return JSON.stringify(out);
})()"#;

/// Script qui renvoie le centre d'un élément (après l'avoir fait défiler à l'écran).
pub fn locate_js(id: u32) -> String {
    format!(
        r#"(() => {{
  const e = document.querySelector('[data-embryon="{id}"]');
  if (!e) return null;
  e.scrollIntoView({{block: 'center', inline: 'center', behavior: 'instant'}});
  const r = e.getBoundingClientRect();
  return JSON.stringify({{x: r.left + r.width / 2, y: r.top + r.height / 2}});
}})()"#
    )
}

/// Script qui met le curseur dans un champ et vide son contenu.
pub fn focus_js(id: u32) -> String {
    format!(
        r#"(() => {{
  const e = document.querySelector('[data-embryon="{id}"]');
  if (!e) return false;
  e.scrollIntoView({{block: 'center', behavior: 'instant'}});
  e.focus();
  if ('value' in e) {{ e.value = ''; e.dispatchEvent(new Event('input', {{bubbles: true}})); }}
  else if (e.isContentEditable) {{ e.textContent = ''; }}
  return true;
}})()"#
    )
}

/// Script qui renvoie la page entière (HTML).
pub const HTML_JS: &str = "document.documentElement ? document.documentElement.outerHTML : ''";

/// Lit la liste d'éléments renvoyée par [`ANNOTATE_JS`].
pub fn parse_elements(json: &str) -> Vec<Element> {
    serde_json::from_str(json).unwrap_or_default()
}

/// Texte lisible d'une page : (titre, texte).
pub fn clean_text(html: &str, url: &str) -> (String, String) {
    let base = if url.starts_with("http") {
        Some(url)
    } else {
        None
    };
    if let Ok(mut r) = dom_smoothie::Readability::new(html, base, None) {
        let title = r.get_article_title().to_string();
        if r.is_probably_readable() {
            if let Ok(article) = r.parse() {
                let text = to_text(&article.content);
                if text.chars().count() > 200 {
                    let title = if article.title.is_empty() {
                        title
                    } else {
                        article.title.clone()
                    };
                    return (title, text);
                }
            }
        }
        return (title, to_text(&strip_noise(html)));
    }
    (String::new(), to_text(&strip_noise(html)))
}

/// Retire scripts, styles, `noscript`, `svg` et modèles (`template`).
fn strip_noise(html: &str) -> String {
    let mut out = html.to_owned();
    for tag in ["script", "style", "noscript", "svg", "template", "iframe"] {
        out = remove_elements(&out, tag);
    }
    out
}

fn remove_elements(html: &str, tag: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut out = String::with_capacity(html.len());
    let mut i = 0;
    while let Some(start) = lower[i..].find(&open).map(|p| p + i) {
        // Vérifie que c'est bien la balise (pas `<scriptx`).
        let next = lower.as_bytes().get(start + open.len()).copied();
        if !matches!(next, Some(b' ' | b'>' | b'/' | b'\n' | b'\t' | b'\r')) {
            out.push_str(&html[i..start + open.len()]);
            i = start + open.len();
            continue;
        }
        out.push_str(&html[i..start]);
        match lower[start..].find(&close) {
            Some(end) => i = start + end + close.len(),
            None => {
                i = html.len();
                break;
            }
        }
    }
    out.push_str(&html[i..]);
    out
}

fn to_text(html: &str) -> String {
    let raw = html2text::config::plain()
        .link_footnotes(false)
        .no_link_wrapping()
        .string_from_read(html.as_bytes(), 100)
        .unwrap_or_default();
    // Lignes vides en trop.
    let mut out = String::new();
    let mut blank = 0;
    for line in raw.lines() {
        let line = line.trim_end();
        if line.trim().is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        out.push_str(line);
        out.push('\n');
    }
    out.trim().to_owned()
}

/// Découpe un texte en morceaux d'au plus `max` caractères, de préférence sur
/// une fin de ligne.
pub fn chunks(text: &str, max: usize) -> Vec<String> {
    let max = max.max(200);
    let mut out = Vec::new();
    let mut cur = String::new();
    for line in text.lines() {
        if cur.chars().count() + line.chars().count() + 1 > max && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        if line.chars().count() > max {
            let chars: Vec<char> = line.chars().collect();
            for part in chars.chunks(max) {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                cur = part.iter().collect();
            }
            cur.push('\n');
            continue;
        }
        cur.push_str(line);
        cur.push('\n');
    }
    if !cur.trim().is_empty() {
        out.push(cur);
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn article_is_extracted_without_noise() {
        let para = "Le Rust est un langage de programmation compilé, sûr en mémoire, \
                    conçu pour la performance et la fiabilité. "
            .repeat(8);
        let html = format!(
            "<html><head><title>Rust</title><script>var pub = 'achetez';</script></head>\
             <body><nav><a href='/'>Accueil</a></nav><article><h1>Rust</h1><p>{para}</p>\
             <p>{para}</p></article><footer>Pied</footer></body></html>"
        );
        let (title, text) = clean_text(&html, "https://exemple.org/rust");
        assert_eq!(title, "Rust");
        assert!(text.contains("langage de programmation"));
        assert!(!text.contains("achetez"));
    }

    #[test]
    fn page_without_article_keeps_lists() {
        let html = "<html><head><title>Résultats</title><style>.a{}</style></head><body>\
                    <ul><li><a href='https://a.fr'>Premier résultat</a></li>\
                    <li><a href='https://b.fr'>Second résultat</a></li></ul>\
                    <script>alert('x')</script></body></html>";
        let (_, text) = clean_text(html, "https://search.brave.com/search?q=x");
        assert!(text.contains("Premier résultat"));
        assert!(text.contains("Second résultat"));
        assert!(!text.contains("alert"));
        assert!(!text.contains(".a{}"));
    }

    #[test]
    fn remove_elements_keeps_similar_tags() {
        assert_eq!(
            remove_elements("a<script>x</script>b<scripts>c", "script"),
            "ab<scripts>c"
        );
        assert_eq!(remove_elements("a<SCRIPT src=x></SCRIPT>b", "script"), "ab");
    }

    #[test]
    fn chunking() {
        let text = "ligne\n".repeat(100);
        let parts = chunks(&text, 200);
        assert!(parts.len() > 1);
        assert!(parts.iter().all(|p| p.chars().count() <= 200));
        assert_eq!(parts.concat().lines().count(), 100);
        assert_eq!(chunks("", 500), vec![String::new()]);
    }

    #[test]
    fn element_list_parses() {
        let v = parse_elements(
            r#"[{"id":1,"tag":"a","type":"","role":"","label":"Wikipédia","href":"https://fr.wikipedia.org/","target":"","in_form":false,"form_method":"","form_password":false,"form_search":false,"visible":true}]"#,
        );
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].describe(), "[1] lien « Wikipédia »");
        assert!(parse_elements("pas du json").is_empty());
    }
}
