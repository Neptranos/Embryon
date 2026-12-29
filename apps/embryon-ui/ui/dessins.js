// Images qu'Embryon fait elle-même en écrivant sa réponse :
// - une icône : ![un soleil](☀️), le symbole en grand, dessiné par la police de Windows ;
// - un dessin : un bloc ```svg, montré trait par trait pendant qu'elle l'écrit.
// Un dessin est nettoyé (DOMPurify) puis montré dans une balise <img> : là, le navigateur ne
// lance aucun script, ne charge rien et ne laisse aucun style déborder sur la fenêtre.
"use strict";

const Dessins = (() => {
  const TAILLE_MAX = 200000; // caractères ; au-delà, le code est montré à la place
  const COTE_MIN = 160;      // un dessin sans taille propre, en 24 × 24, serait minuscule
  const REGLES = {
    USE_PROFILES: { svg: true, svgFilters: true },
    FORBID_TAGS: ["image", "feImage", "a", "script"],
    // Les noms ne peuvent rien heurter dans une <img> : un dégradé peut s'appeler « body ».
    SANITIZE_DOM: false,
    RETURN_DOM_FRAGMENT: true,
  };
  const SYMBOLE = /^(?=.*[\p{Extended_Pictographic}\p{Regional_Indicator}])[\p{Extended_Pictographic}\p{Emoji_Component}\s]{1,24}$/u;

  // Symbole demandé par ![texte](symbole), ou null si c'est une vraie adresse d'image.
  function symbole(href) {
    let h = href.trim();
    try { h = decodeURI(h); } catch { /* déjà en clair */ }
    return SYMBOLE.test(h) ? h : null;
  }

  function nombre(v) {
    const m = /^\s*(\d+(?:\.\d+)?)\s*(?:px)?\s*$/.exec(v || "");
    return m ? Number(m[1]) : 0;
  }

  // SVG écrit par le modèle, même inachevé → { url, largeur, hauteur, titre }, ou null.
  function lire(source) {
    if (source.length > TAILLE_MAX) return null;
    const debut = source.indexOf("<svg");
    if (debut < 0) return null;
    const svg = DOMPurify.sanitize(source.slice(debut), REGLES).querySelector("svg");
    if (!svg || !svg.querySelector("path,rect,circle,ellipse,line,polyline,polygon,text")) return null;
    let l = nombre(svg.getAttribute("width"));
    let h = nombre(svg.getAttribute("height"));
    const vue = (svg.getAttribute("viewBox") || "").trim().split(/[\s,]+/).map(Number);
    const vueBonne = vue.length === 4 && vue.every(Number.isFinite) && vue[2] > 0 && vue[3] > 0;
    if (vueBonne && !(l && h)) {
      const echelle = l ? l / vue[2] : h ? h / vue[3] : Math.max(1, COTE_MIN / Math.max(vue[2], vue[3]));
      l = vue[2] * echelle;
      h = vue[3] * echelle;
    } else if (!vueBonne) {
      l ||= 300;
      h ||= 200;
      svg.setAttribute("viewBox", `0 0 ${l} ${h}`);
    }
    svg.setAttribute("width", l);
    svg.setAttribute("height", h);
    // Ce qui n'a pas de couleur serait noir sur la fenêtre sombre.
    if (!svg.hasAttribute("color")) svg.setAttribute("color", "#e6e9f5");
    if (!svg.hasAttribute("fill")) svg.setAttribute("fill", "currentColor");
    if (!svg.hasAttribute("font-family")) svg.setAttribute("font-family", "Segoe UI, system-ui, sans-serif");
    const titre = [...svg.children].find((e) => e.localName === "title")?.textContent.trim() || "";
    const xml = new XMLSerializer().serializeToString(svg);
    return { url: "data:image/svg+xml;charset=utf-8," + encodeURIComponent(xml), largeur: l, hauteur: h, titre };
  }

  // Dessin à la place du bloc de code. `ancienne` : l'image de la mise en forme précédente,
  // gardée pour que le dessin grandisse sans clignoter. null : à montrer comme du code.
  function poser(source, ancienne, fini) {
    const d = lire(source);
    if (!d && fini) return null;
    const f = document.createElement("figure");
    f.className = "dessin";
    if (!d) {
      f.textContent = "Je dessine…";
      return f;
    }
    const i = ancienne || document.createElement("img");
    if (i.getAttribute("src") !== d.url) i.src = d.url;
    i.width = Math.round(d.largeur);
    i.height = Math.round(d.hauteur);
    i.alt = d.titre || "Dessin d'Embryon";
    f.append(i);
    return f;
  }

  return { symbole, poser };
})();
