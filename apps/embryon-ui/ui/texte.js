// Mise en forme des réponses : Markdown (marked), nettoyé (DOMPurify), code en couleurs
// (highlight.js). Rien ne vient d'Internet : les bibliothèques sont dans lib/, et ni image
// distante, ni HTML écrit par le modèle ne passent. Ses icônes et ses dessins : dessins.js.
"use strict";

const Texte = (() => {
  const proteger = (t) => t.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
  const md = new marked.Marked({
    gfm: true,
    breaks: true,
    renderer: {
      // Du HTML hors d'un bloc de code est montré tel quel, jamais interprété.
      html: ({ text }) => proteger(text),
      image: ({ href, text }) => {
        const s = Dessins.symbole(href);
        if (s) return `<span class="icone" role="img" aria-label="${proteger(text)}">${proteger(s)}</span>`;
        // Une image du web s'ouvre d'un clic ; un fichier inventé n'est qu'une image décrite.
        return /^https?:\/\//i.test(href) ? `<a href="${proteger(href)}">${proteger(text || href)}</a>` : "";
      },
    },
  });
  // Formules : $…$, \\(…\\), $$…$$ et \\[…\\], en MathML, que WebView2 sait dessiner seul.
  // « 5 $ et 10 $ » n'est pas une formule : pas d'espace contre les $, pas de chiffre après.
  const formule = (tex, bloc) => katex.renderToString(tex, { output: "mathml", displayMode: bloc, throwOnError: false, maxExpand: 200, maxSize: 20 });
  const EN_LIGNE = /^(?:\$\$([^$]+?)\$\$|\\\[([\s\S]+?)\\\]|\$(?! )((?:\\.|[^$\\\n])+?)(?<! )\$(?!\d)|\\\(([\s\S]+?)\\\))/;
  md.use({
    extensions: [
      {
        // Dessin écrit sans bloc de code autour ; à la fin du texte, il est encore en cours.
        name: "dessinNu",
        level: "block",
        start: (s) => s.match(/(?:^|\n) {0,3}<svg[\s>]/)?.index,
        tokenizer(s) {
          const m = /^ {0,3}<svg[\s>][\s\S]*?(?:<\/svg>[^\S\n]*(?:\n|$)|$)/.exec(s);
          return m && { type: "dessinNu", raw: m[0], text: m[0].trim() };
        },
        renderer: (t) => `<pre><code class="language-svg">${proteger(t.text)}</code></pre>`,
      },
      {
        name: "formuleBloc",
        level: "block",
        start: (s) => s.match(/(?:^|\n) *(?:\$\$|\\\[)/)?.index,
        tokenizer(s) {
          const m = /^ *(?:\$\$([\s\S]+?)\$\$|\\\[([\s\S]+?)\\\]) *(?:\n|$)/.exec(s);
          return m && { type: "formuleBloc", raw: m[0], tex: (m[1] || m[2]).trim() };
        },
        renderer: (t) => `<div class="formule">${formule(t.tex, true)}</div>`,
      },
      {
        name: "formule",
        level: "inline",
        start: (s) => s.match(/\$|\\[([]/)?.index,
        tokenizer(s) {
          const m = EN_LIGNE.exec(s);
          return m && { type: "formule", raw: m[0], tex: (m[1] || m[2] || m[3] || m[4]).trim(), bloc: !!(m[1] || m[2]) };
        },
        renderer: (t) => formule(t.tex, t.bloc),
      },
    ],
  });
  const REGLES = {
    USE_PROFILES: { html: true, mathMl: true },
    FORBID_TAGS: ["style", "form", "button", "textarea", "select", "img", "video", "audio", "iframe"],
    FORBID_ATTR: ["style", "id", "name"],
    RETURN_DOM_FRAGMENT: true,
  };

  function langage(code) {
    const m = /language-([\w+#.-]+)/.exec(code.className);
    return m ? m[1].toLowerCase() : "";
  }

  // Met `texte` en forme dans `el`. `fini` : couleurs et boutons, inutiles pendant l'écriture.
  function formater(el, texte, fini = true) {
    const f = DOMPurify.sanitize(md.parse(texte), REGLES);
    for (const t of f.querySelectorAll("table")) {
      const cadre = document.createElement("div");
      cadre.className = "tableau";
      t.replaceWith(cadre);
      cadre.append(t);
    }
    for (const c of f.querySelectorAll("input")) if (c.type !== "checkbox") c.remove(); else c.disabled = true;
    const anciens = [...el.querySelectorAll(".dessin > img")];
    let rang = 0;
    for (const code of f.querySelectorAll("pre > code")) {
      const l = langage(code);
      const dessin = l === "svg" || (l === "xml" && /^\s*<svg[\s>]/.test(code.textContent))
        ? Dessins.poser(code.textContent, anciens[rang++], fini)
        : null;
      if (dessin) {
        code.parentElement.replaceWith(dessin);
        if (!fini) continue;
        const d = document.createElement("details");
        const s = document.createElement("summary");
        s.textContent = "Code du dessin";
        d.append(s, code.parentElement);
        dessin.append(d);
      }
      const cadre = document.createElement("div");
      cadre.className = "code-cadre";
      const tete = document.createElement("div");
      tete.className = "code-tete";
      const nom = document.createElement("span");
      nom.textContent = l;
      tete.append(nom);
      if (fini) {
        const brut = code.textContent;
        tete.append(boutonCopier(() => brut));
        // Au-delà, colorer figerait la fenêtre.
        if (l && hljs.getLanguage(l) && brut.length < 100000) hljs.highlightElement(code);
      }
      const pre = code.parentElement;
      pre.replaceWith(cadre);
      cadre.append(tete, pre);
    }
    el.replaceChildren(f);
  }

  function boutonCopier(lire, texte = "Copier") {
    const b = document.createElement("button");
    b.type = "button";
    b.className = "copier";
    b.textContent = texte;
    b.addEventListener("click", async () => {
      try {
        await navigator.clipboard.writeText(lire());
        b.textContent = "Copié";
      } catch {
        b.textContent = "Copie impossible";
      }
      setTimeout(() => (b.textContent = texte), 1500);
    });
    return b;
  }

  // Pendant l'écriture : au plus une mise en forme à la fois, de plus en plus espacées si
  // la réponse est longue, pour que la fenêtre reste fluide. `apres` reçoit ce qu'a rendu
  // `avant`, juste avant la mise en forme.
  const prevues = new WeakMap();
  // « [note : …] » est un mot pour elle-même ; « [image : …] » n'est qu'une image décrite, rien ne s'affichera à sa place : caché dès les
  // premières lettres, comme une image pas encore finie d'écrire. Une image du web ne se montre qu'à la fin, si
  // l'adresse est vraie. La réponse finale arrive déjà nettoyée.
  function sansImageDecrite(t) {
    // L'empreinte d'un son, seule : un repère du programme.
    if (/^\s*#[0-9a-f]{0,6}\s*$/i.test(t)) return "";
    return t.replace(/(```[\s\S]*?(?:```|$))|\[(?:image|note(?: [^:\]\n]*)?)\s*:[^\]\n]*(?:\](?!\()|$)|!\[[^\]\n]*\]\(https?:[^)\n]*\)|!\[[^\]\n]*(?:\](?:\([^)\n]*)?)?$/gi, (_, code) => code || "");
  }

  function ecrire(el, texte, avant, apres) {
    texte = sansImageDecrite(texte);
    const p = prevues.get(el) || { cout: 0, minuterie: 0 };
    p.texte = texte;
    prevues.set(el, p);
    if (p.minuterie) return;
    p.minuterie = setTimeout(() => {
      p.minuterie = 0;
      const etat = avant();
      const t = performance.now();
      formater(el, p.texte, false);
      p.cout = performance.now() - t;
      apres(etat);
    }, Math.min(1500, 50 + p.cout * 8));
  }
  function finir(el, texte) {
    const p = prevues.get(el);
    if (p) clearTimeout(p.minuterie);
    prevues.delete(el);
    formater(el, texte, true);
  }

  return { formater, ecrire, finir, boutonCopier };
})();

// Un fichier en base64, sans figer la page (une liste de nombres serait 4 fois plus lourde).
function enBase64(blob) {
  return new Promise((ok, non) => {
    const r = new FileReader();
    r.onload = () => ok(r.result.slice(r.result.indexOf(",") + 1));
    r.onerror = () => non(r.error);
    r.readAsDataURL(blob);
  });
}
