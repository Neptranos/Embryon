// Panneaux à droite de la discussion : conversations passées, savoir (documents, tâches,
// experts, charte) et réglages.
"use strict";

const PANNEAUX = ["panneau-souvenirs", "panneau-journal", "panneau-historique", "panneau-savoir", "panneau-reglages"];
let boutonDuPanneau = null;

// Un seul panneau à la fois ; le clavier y entre, et revient au bouton en sortant.
function ouvrirPanneau(id, bouton) {
  const deja = !$(id).hidden;
  fermerPanneaux(false);
  if (deja) return false;
  $(id).hidden = false;
  boutonDuPanneau = bouton;
  const premier = $(id).querySelector("input, select, button");
  if (premier) premier.focus();
  return true;
}
function fermerPanneaux(rendre = true) {
  const ouvert = PANNEAUX.some((p) => !$(p).hidden);
  PANNEAUX.forEach((p) => ($(p).hidden = true));
  if (ouvert && rendre && boutonDuPanneau) boutonDuPanneau.focus();
  return ouvert;
}
document.querySelectorAll(".fermer-panneau").forEach((b) => b.addEventListener("click", () => fermerPanneaux()));

function element(nom, classe, texte) {
  const e = document.createElement(nom);
  if (classe) e.className = classe;
  if (texte !== undefined) e.textContent = texte;
  return e;
}
function vide(ul, texte) {
  ul.append(element("li", "discret", texte));
}
// Bouton qui demande un second clic : un clic de travers n'efface rien.
function boutonEffacer(titre, faire) {
  const b = element("button", "effacer", "✕");
  b.type = "button";
  b.title = titre;
  b.setAttribute("aria-label", titre);
  let sur = 0;
  b.addEventListener("click", (e) => {
    e.stopPropagation();
    if (sur) return faire();
    b.textContent = "Effacer ?";
    sur = setTimeout(() => { sur = 0; b.textContent = "✕"; }, 3000);
  });
  return b;
}

// ---------------------------------------------------------------- conversations passées
$("btn-historique").addEventListener("click", (e) => {
  if (ouvrirPanneau("panneau-historique", e.currentTarget)) {
    $("recherche-historique").value = "";
    envoyer({ type: "list_conversations", query: null });
  }
});
let minuterieHistorique = 0;
$("recherche-historique").addEventListener("input", (e) => {
  clearTimeout(minuterieHistorique);
  const q = e.target.value;
  minuterieHistorique = setTimeout(() => envoyer({ type: "list_conversations", query: q }), 250);
});
function afficherConversations(ev) {
  const ul = $("liste-historique");
  ul.textContent = "";
  if (!ev.items.length) vide(ul, "Aucune conversation.");
  let jour = "";
  for (const c of ev.items) {
    const d = new Date(c.fin);
    const j = d.toLocaleDateString("fr-FR", { weekday: "long", day: "numeric", month: "long", year: "numeric" });
    if (j !== jour) ul.append(element("li", "jour", (jour = j)));
    const li = element("li", c.id === ev.courante ? "courante" : "");
    const b = element("button", "conversation");
    b.type = "button";
    b.append(element("span", "", c.titre || "(sans texte)"),
      element("span", "date", d.toLocaleTimeString("fr-FR", { hour: "2-digit", minute: "2-digit" }) + " · " + c.messages + " messages"));
    b.addEventListener("click", () => {
      if (attendues.size) invoke("agent_stop");
      envoyer({ type: "open_conversation", id: c.id });
      fermerPanneaux(false);
    });
    li.append(b);
    if (c.id !== ev.courante) li.append(boutonEffacer("Effacer cette conversation (les souvenirs restent)", () => envoyer({ type: "delete_conversation", id: c.id })));
    ul.append(li);
  }
}
function afficherConversation(ev) {
  $("fil").textContent = "";
  let question = "";
  let vus = 0;
  const poses = [...(ev.elements || [])];
  // Chaque élément retrouve sa place, entre la question et la réponse.
  const poserAvant = (n) => {
    while (poses.length && poses[0].apres <= n) {
      const repere = document.createElement("div");
      $("fil").append(repere);
      invoke("element_relire", { element: poses.shift().element })
        .then((el) => el && Elements.poser(el, repere))
        .finally(() => repere.remove());
    }
  };
  for (const m of ev.messages) {
    poserAvant(vus++);
    if (m.role === "user") {
      question = m.content;
      bulle("moi", m.content);
    } else if (m.role === "assistant") {
      const b = bulleEmbryon();
      Texte.finir(b.firstChild, m.content);
      b.append(piedDeReponse(question, m.content, ""));
    }
  }
  poserAvant(Infinity);
  $("fil").scrollTop = $("fil").scrollHeight;
  $("message").focus();
}

// ---------------------------------------------------------------- savoir
$("btn-savoir").addEventListener("click", (e) => {
  if (ouvrirPanneau("panneau-savoir", e.currentTarget)) envoyer({ type: "list_savoir" });
});
function afficherSavoir(ev) {
  const d = $("liste-documents");
  d.textContent = "";
  if (!ev.documents.length) vide(d, "Aucun document. Dépose un fichier dans la discussion pour en ajouter un.");
  for (const x of ev.documents) {
    const li = element("li");
    li.append(element("span", "contenu", x.title), element("span", "date", new Date(x.added_at).toLocaleDateString("fr-FR")),
      boutonEffacer("Retirer « " + x.title + " »", () => envoyer({ type: "delete_document", id: x.id })));
    d.append(li);
  }
  const t = $("liste-taches");
  t.textContent = "";
  if (!ev.taches.length) vide(t, "Aucune. Demande par exemple « surveille les sorties de llama.cpp chaque semaine ».");
  for (const x of ev.taches) {
    const li = element("li");
    li.append(element("span", "contenu", x.consigne), element("span", "date", "prochaine fois : " + x.prochaine),
      boutonEffacer("Arrêter cette tâche", () => envoyer({ type: "annuler_tache", id: x.id })));
    t.append(li);
  }
  const x = $("liste-experts");
  x.textContent = "";
  if (!ev.experts.length) vide(x, "Aucun pour l'instant : ils naissent la nuit, de ce que tu lui apprends.");
  for (const e of ev.experts) {
    const li = element("li");
    li.append(element("span", "contenu", e.domaine), element("span", "date", e.versions + " version(s) · utilisé " + e.utilisations + " fois"));
    x.append(li);
  }
  Texte.formater($("texte-charte"), ev.charte);
}

// ---------------------------------------------------------------- réglages
$("btn-reglages").addEventListener("click", async (e) => {
  if (!ouvrirPanneau("panneau-reglages", e.currentTarget)) return;
  try {
    afficherReglages(await invoke("reglages_lire"));
  } catch (x) {
    $("reglages-etat").textContent = "Réglages illisibles : " + x;
  }
});
function afficherReglages(liste) {
  const zone = $("liste-reglages");
  zone.textContent = "";
  $("reglages-etat").textContent = "";
  for (const r of liste) {
    const l = element("label", "reglage");
    const texte = element("span", "contenu", r.nom);
    if (r.aide) texte.append(element("span", "aide", r.aide));
    let c;
    if (r.forme.genre === "oui") {
      c = element("input");
      c.type = "checkbox";
      c.checked = r.valeur;
    } else if (r.forme.genre === "choix") {
      c = element("select");
      for (const [v, nom] of r.forme.choix) c.append(new Option(nom, v, false, v === r.valeur));
      if (!r.forme.choix.some((x) => x[0] === r.valeur)) c.append(new Option(String(r.valeur), r.valeur, false, true));
    } else {
      c = element("input");
      c.type = "number";
      c.min = r.forme.min;
      c.max = r.forme.max;
      c.value = r.valeur;
    }
    c.addEventListener("change", async () => {
      const valeur = c.type === "checkbox" ? c.checked : Number(c.value);
      try {
        await invoke("reglages_changer", { cle: r.cle, valeur });
        r.valeur = valeur;
        $("reglages-etat").textContent = "Enregistré. Pris en compte au prochain démarrage.";
      } catch (x) {
        $("reglages-etat").textContent = String(x);
        if (c.type === "checkbox") c.checked = r.valeur; else c.value = r.valeur;
      }
    });
    l.append(texte, c);
    zone.append(l);
  }
}
$("btn-sauvegarder").addEventListener("click", () => {
  envoyer({ type: "sauvegarder" });
  $("reglages-etat").textContent = "Copie du coffre en cours : le résultat s'affiche dans la discussion.";
});
