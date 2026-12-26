// Éléments qu'Embryon pose dans la discussion : barres d'avancement, documents, programmes,
// pages. Une page ou un programme web tourne dans un cadre isolé (protocole embryon-cadre) :
// ni réseau, ni accès à cette fenêtre.
"use strict";

const Elements = (() => {
  const poses = new Map(); // id → carte
  const WEB = ["html", "htm", "svg"];
  const adresse = (f) => window.__TAURI__.core.convertFileSrc(f, "embryon-cadre");

  function creer(balise, classe, texte) {
    const e = document.createElement(balise);
    if (classe) e.className = classe;
    if (texte !== undefined) e.textContent = texte;
    return e;
  }
  function bouton(texte, titre, action) {
    const b = creer("button", "copier", texte);
    b.type = "button";
    b.title = titre;
    b.addEventListener("click", async () => {
      b.disabled = true;
      try {
        await action(b);
      } catch (e) {
        bulle("info", String(e));
      }
      b.disabled = false;
    });
    return b;
  }

  function progression(corps, contenu) {
    let v;
    try { v = JSON.parse(contenu); } catch { return; }
    const etapes = Array.isArray(v.etapes) ? v.etapes : [];
    const faites = etapes.filter((e) => e.etat === "fait").length;
    const p = Math.round(etapes.length ? (100 * faites) / etapes.length : Number(v.pourcent) || 0);
    const ligne = creer("div", "avancement");
    const barre = creer("progress");
    barre.max = 100;
    barre.value = p;
    ligne.append(barre, creer("span", "", p + " %"));
    corps.append(ligne);
    if (v.note) corps.append(creer("div", "note", String(v.note)));
    if (etapes.length) {
      const ul = creer("ul", "etapes");
      for (const e of etapes) ul.append(creer("li", ["fait", "en_cours"].includes(e.etat) ? e.etat : "a_faire", String(e.nom)));
      corps.append(ul);
    }
  }

  function cadre(corps, fichier, titre) {
    const f = creer("iframe");
    f.setAttribute("sandbox", "allow-scripts allow-pointer-lock");
    f.referrerPolicy = "no-referrer";
    f.title = titre;
    f.src = adresse(fichier);
    corps.append(f);
    return f;
  }

  // Remplit une carte ; `el` vient de l'outil « afficher ».
  function remplir(carte, el) {
    const suivi = enBas();
    carte.className = "carte-element genre-" + el.genre;
    const tete = creer("div", "tete");
    const actions = creer("div", "actions");
    const corps = creer("div", "corps");
    tete.append(creer("span", "nom", el.titre), actions);
    if (el.fichier && /^(png|jpe?g|webp|gif)$/.test(el.langage)) {
      const i = creer("img");
      i.src = adresse(el.fichier);
      i.alt = el.titre;
      corps.append(i);
    } else if (el.fichier && /^(webm|mp4)$/.test(el.langage)) {
      const v = creer("video");
      v.src = adresse(el.fichier);
      v.controls = v.loop = v.muted = true;
      corps.append(v);
    }
    const web = el.fichier && WEB.includes(el.langage);
    if (el.genre === "progression") progression(corps, el.contenu);
    else if (el.genre === "libre" && web) cadre(corps, el.fichier, el.titre);
    else if (el.genre === "code") {
      const barriere = "`".repeat(Math.max(3, ...(el.contenu.match(/`+/g) || []).map((x) => x.length + 1)));
      Texte.finir(corps, barriere + el.langage + "\n" + el.contenu + "\n" + barriere);
    } else if (el.genre !== "fichier") Texte.finir(corps, el.contenu);

    if (web && el.genre !== "libre") {
      actions.append(bouton("Essayer", "Lancer ici, dans un cadre isolé", (b) => {
        const f = carte.querySelector("iframe");
        if (f) f.remove(); else cadre(corps, el.fichier, el.titre);
        b.textContent = f ? "Essayer" : "Arrêter";
      }));
    }
    if (el.fichier && el.langage === "py") {
      actions.append(bouton("Essayer", "Lancer dans le bac à sable (20 s au plus, sans Internet ni accès à tes fichiers)", async (b) => {
        b.textContent = "En cours…";
        try {
          const r = await invoke("element_essayer", { fichier: el.fichier });
          let s = carte.querySelector(".sortie");
          if (!s) corps.append((s = creer("pre", "sortie")));
          s.textContent = (r.sortie + (r.erreurs ? "\n" + r.erreurs : "")).trim()
            || (r.reussi ? "(terminé, rien d'affiché)" : "(échec, sans message)");
          if (r.arrete) s.textContent += "\n(arrêté au bout de 20 s)";
        } finally {
          b.textContent = "Essayer";
        }
      }));
    }
    if (web) actions.append(bouton("Agrandir", "Agrandir ou réduire", (b) => {
      b.textContent = carte.classList.toggle("grand") ? "Réduire" : "Agrandir";
    }));
    if (el.fichier) {
      actions.append(bouton("Ouvrir", "Ouvrir avec le programme habituel", () => invoke("element_ouvrir", { fichier: el.fichier, montrer: false })));
      actions.append(bouton("Dossier", "Montrer le fichier dans son dossier", () => invoke("element_ouvrir", { fichier: el.fichier, montrer: true })));
      if (["md", "html", "txt"].includes(el.langage)) {
        actions.append(bouton("PDF", "En faire un PDF, à côté du fichier", () => invoke("element_pdf", { fichier: el.fichier })));
      }
      corps.append(creer("div", "chemin", el.fichier));
    } else if (el.genre !== "progression") {
      corps.append(creer("div", "chemin", "Le fichier n'est plus là."));
    }
    carte.replaceChildren(tete, corps);
    suivre(suivi);
  }

  // Pose un élément, ou le met à jour sur place s'il est déjà dans la discussion.
  function poser(el, avant) {
    let c = poses.get(el.id);
    if (!c || !c.isConnected) {
      c = creer("section");
      c.setAttribute("aria-label", el.titre);
      $("fil").insertBefore(c, avant && avant.parentElement === $("fil") ? avant : null);
      poses.set(el.id, c);
    }
    remplir(c, el);
  }
  return { poser };
})();

listen("affichage", ({ payload }) => Elements.poser(payload, enCours));
