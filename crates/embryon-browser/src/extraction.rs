//! Lecture des pages en texte nettoyé.
//!
//! - L'article principal est extrait comme le fait le mode lecture de Firefox
//!   (`dom_smoothie`, portage Rust de readability.js), puis rendu en texte simple.
//! - Si la page n'a pas d'article (résultats de recherche, accueil…), toute la page
//!   est rendue en texte, sans scripts ni styles.
//! - Les éléments sur lesquels on peut agir (liens, boutons, champs) sont numérotés
//!   par un petit script, y compris dans les cadres et les composants isolés, pour que le modèle puisse dire « clique sur 12 ».

use crate::garde::Element;

/// Nombre d'éléments relevés au plus dans une page (cadres compris).
pub const ELEMENTS_MAX: usize = 400;

/// Script évalué dans chaque cadre : numérote les éléments utilisables à partir de `debut`
/// et renvoie leur description en JSON. Il traverse les composants isolés (« shadow DOM »).
/// Les éléments restent dans une table du monde isolé d'Embryon : la page n'en voit rien.
pub fn annotate_js(debut: usize) -> String {
    ANNOTATE_JS
        .replace("DEBUT", &debut.to_string())
        .replace("MAX", &ELEMENTS_MAX.to_string())
}

const ANNOTATE_JS: &str = r#"(() => {
  const sel = 'a[href], button, input:not([type=hidden]), select, textarea, summary, [role=button], [role=link], [role=tab], [role=menuitem], [role=option], [role=checkbox], [role=switch], [role=combobox], [contenteditable=true]';
  const table = globalThis.__embryon = new Map();
  const out = [];
  let n = DEBUT;
  const clean = (s, m = 80) => (typeof s === 'string' ? s : '').replace(/\s+/g, ' ').trim().slice(0, m);
  const parent = e => e.parentElement || (e.getRootNode() instanceof ShadowRoot ? e.getRootNode().host : null);
  const formulaire = e => { for (let x = e; x; x = parent(x)) if (x.tagName === 'FORM') return x; return e.form || null; };
  const nom = e => {
    const liste = e.tagName === 'SELECT';
    const id = clean(e.getAttribute('aria-labelledby'));
    const lie = id && e.getRootNode().getElementById ? id.split(' ').map(i => e.getRootNode().getElementById(i)?.innerText || '').join(' ') : '';
    const img = e.querySelector('img[alt]');
    return clean(e.getAttribute('aria-label')) || clean(lie) || (!liste && clean(e.innerText))
      || (e.labels && e.labels.length && clean(e.labels[0].innerText))
      || (['button', 'submit', 'reset'].includes(e.type) && clean(e.value))
      || clean(e.getAttribute('placeholder')) || clean(e.getAttribute('title')) || clean(e.getAttribute('alt'))
      || (img && clean(img.alt)) || clean(e.getAttribute('name')) || (e.type === 'file' ? 'fichier à joindre' : '')
      || (e.type === 'submit' ? 'Envoyer' : '');
  };
  const voir = racine => {
    for (const e of racine.querySelectorAll('*')) {
      if (n >= MAX) return;
      if (e.shadowRoot) voir(e.shadowRoot);
      if (!e.matches(sel)) continue;
      const r = e.getBoundingClientRect();
      const st = getComputedStyle(e);
      const type = (e.getAttribute('type') || '').toLowerCase();
      // Un champ de fichier est presque toujours caché derrière un joli bouton.
      if (type !== 'file' && (r.width < 2 || r.height < 2 || st.visibility === 'hidden' || st.display === 'none')) continue;
      const label = nom(e);
      if (!label) continue;
      n += 1;
      table.set(n, e);
      const f = formulaire(e);
      const carte = /\bcc-|one-time-code/.test(e.getAttribute('autocomplete') || '')
        || /card.?number|cardnumber|cvc|cvv|iban/i.test([e.name, e.id].join(' '));
      let etat = '', options = [];
      if (e.tagName === 'SELECT') {
        etat = clean(e.selectedOptions[0]?.text, 40);
        options = [...e.options].filter(o => !o.disabled).slice(0, 25).map(o => clean(o.text, 40));
        if (e.options.length > 25) options.push('… (' + e.options.length + ' en tout)');
      } else if (type === 'checkbox' || type === 'radio') etat = e.checked ? 'coché' : 'non coché';
      else if (e.hasAttribute('aria-checked')) etat = e.getAttribute('aria-checked') === 'true' ? 'coché' : 'non coché';
      else if (/^(INPUT|TEXTAREA)$/.test(e.tagName) && !carte && !['password', 'submit', 'button', 'reset', 'image', 'file'].includes(type)) etat = clean(e.value, 40);
      out.push({
        id: n,
        tag: e.tagName.toLowerCase(),
        type,
        role: (e.getAttribute('role') || '').toLowerCase(),
        label,
        etat,
        options,
        carte,
        href: typeof e.href === 'string' ? e.href : '',
        target: (e.getAttribute('target') || '').toLowerCase(),
        in_form: !!f,
        form_method: f ? (f.getAttribute('method') || 'get').toLowerCase() : '',
        form_password: !!(f && f.querySelector('input[type=password]')),
        form_search: !!(f && (f.getAttribute('role') === 'search' || f.querySelector('input[type=search]'))),
        visible: r.bottom > 0 && r.top < innerHeight && r.right > 0 && r.left < innerWidth
      });
    }
  };
  voir(document);
  return JSON.stringify(out);
})()"#;

/// Retrouve un élément numéroté (à évaluer dans le même cadre).
pub fn element_js(id: u32) -> String {
    format!("globalThis.__embryon?.get({id})")
}

/// Fait défiler l'élément jusqu'à l'écran ; dit s'il est bien au-dessus, là où on cliquera.
pub const MONTRER_FN: &str = "function () {
  if (!this.isConnected) return 'disparu';
  this.scrollIntoView({block: 'center', inline: 'center', behavior: 'instant'});
  const r = this.getClientRects()[0];
  if (!r) return 'cache';
  const dessus = this.getRootNode().elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
  const ok = dessus && (this.contains(dessus) || dessus.contains(this) && dessus.tagName === 'LABEL'
    || [...(this.labels || [])].some(l => l.contains(dessus)));
  return ok ? 'dessus' : 'cache';
}";

/// Met le curseur dans un champ et vide son contenu.
pub const VIDER_FN: &str = "function () {
  if (!this.isConnected) return false;
  this.scrollIntoView({block: 'center', behavior: 'instant'});
  this.focus();
  if ('value' in this) { this.value = ''; this.dispatchEvent(new Event('input', {bubbles: true, composed: true})); }
  else if (this.isContentEditable) { this.textContent = ''; }
  return true;
}";

/// Choisit une ligne d'une liste ; renvoie son texte, ou les choix possibles précédés de « ? ».
pub const CHOISIR_FN: &str = "function (voulu) {
  if (!this.isConnected) return '?élément disparu';
  if (this.tagName !== 'SELECT') return '?ce n\\'est pas une liste : clique dessus pour l\\'ouvrir';
  const net = s => s.normalize('NFD').replace(/[\\u0300-\\u036f]/g, '').replace(/\\s+/g, ' ').trim().toLowerCase();
  const v = net(voulu), o = [...this.options].filter(x => !x.disabled);
  const x = o.find(x => net(x.text) === v || net(x.value) === v) || (v && o.find(x => net(x.text).startsWith(v)))
    || (v && o.find(x => net(x.text).includes(v)));
  if (!x) return '?choix possibles : ' + o.slice(0, 60).map(x => x.text.trim()).join(' ; ');
  this.focus();
  if (this.multiple) x.selected = true; else this.selectedIndex = x.index;
  this.dispatchEvent(new Event('input', {bubbles: true, composed: true}));
  this.dispatchEvent(new Event('change', {bubbles: true}));
  return x.text.trim();
}";

/// Script qui renvoie la page entière (HTML), contenu des composants isolés compris.
/// La copie vit dans un document inerte : aucun script ni composant n'y démarre.
pub const HTML_JS: &str = "(() => {
  if (!document.documentElement) return '';
  const inerte = document.implementation.createHTMLDocument('');
  const copier = n => {
    const c = inerte.importNode(n, true);
    if (n.nodeType !== 1) return c;
    const a = [n, ...n.querySelectorAll('*')], b = [c, ...c.querySelectorAll('*')];
    a.forEach((e, i) => {
      if (!e.shadowRoot) return;
      const d = inerte.createElement('div');
      for (const x of e.shadowRoot.childNodes) d.append(copier(x));
      b[i].prepend(d);
    });
    return c;
  };
  return copier(document.documentElement).outerHTML;
})()";

/// Texte d'un cadre de la page.
pub const TEXTE_JS: &str = "document.body ? document.body.innerText.slice(0, 1500) : ''";

/// Lit la liste d'éléments renvoyée par [`annotate_js`].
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
