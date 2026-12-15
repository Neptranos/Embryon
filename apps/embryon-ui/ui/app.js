// Embryon — page de discussion. Parle à l'agent Rust via Tauri :
//   invoke('agent_send', { request })  → demande à l'agent
//   listen('embryon', …)               ← événements de l'agent
"use strict";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);

const envoyer = (request) => invoke("agent_send", { request });

let coffreExiste = false;
let modeSecours = false;
let enCours = null;          // bulle de la réponse en cours
let imageJointe = null;      // { octets: number[], url: string }
let pret = false;

function montrer(id) {
  document.querySelectorAll(".ecran").forEach((e) => e.classList.toggle("actif", e.id === id));
}

// ---------------------------------------------------------------- verrou
function preparerVerrou() {
  $("form-verrou").hidden = false;
  $("mdp2").hidden = coffreExiste && !modeSecours;
  $("code-secours").hidden = !modeSecours;
  $("lien-secours").hidden = !coffreExiste;
  $("lien-secours").textContent = modeSecours ? "J'ai mon mot de passe" : "Mot de passe oublié ?";
  $("mdp").placeholder = modeSecours ? "Nouveau mot de passe" : "Mot de passe";
  if (!coffreExiste) {
    $("verrou-texte").textContent = "Premier lancement : choisis le mot de passe qui protégera la mémoire d'Embryon (8 caractères minimum).";
    $("btn-verrou").textContent = "Créer le coffre";
  } else if (modeSecours) {
    $("verrou-texte").textContent = "Entre ton code de secours et choisis un nouveau mot de passe.";
    $("btn-verrou").textContent = "Réinitialiser";
  } else {
    $("verrou-texte").textContent = "Mot de passe d'Embryon";
    $("btn-verrou").textContent = "Ouvrir";
  }
  $("mdp").focus();
}

$("lien-secours").addEventListener("click", (e) => {
  e.preventDefault();
  modeSecours = !modeSecours;
  $("verrou-erreur").textContent = "";
  preparerVerrou();
});

$("form-verrou").addEventListener("submit", (e) => {
  e.preventDefault();
  const mdp = $("mdp").value;
  $("verrou-erreur").textContent = "";
  if ((!coffreExiste || modeSecours) && mdp !== $("mdp2").value) {
    $("verrou-erreur").textContent = "Les deux mots de passe diffèrent.";
    return;
  }
  if ((!coffreExiste || modeSecours) && [...mdp].length < 8) {
    $("verrou-erreur").textContent = "8 caractères minimum.";
    return;
  }
  $("btn-verrou").disabled = true;
  $("verrou-texte").textContent = "Vérification…";
  if (!coffreExiste) envoyer({ type: "create", password: mdp });
  else if (modeSecours) envoyer({ type: "recover", code: $("code-secours").value, new_password: mdp });
  else envoyer({ type: "unlock", password: mdp });
});

$("btn-secours-ok").addEventListener("click", () => montrer("ecran-chargement"));

// ---------------------------------------------------------------- discussion
function bulle(classe, texte) {
  const b = document.createElement("div");
  b.className = "bulle " + classe;
  if (texte !== undefined) b.textContent = texte;
  $("fil").appendChild(b);
  $("fil").scrollTop = $("fil").scrollHeight;
  return b;
}

// Mise en forme minimale et sûre : blocs de code et `code` en ligne.
function formater(el, texte) {
  el.textContent = "";
  const morceaux = texte.split(/```/);
  morceaux.forEach((m, i) => {
    if (i % 2 === 1) {
      const pre = document.createElement("pre");
      pre.textContent = m.replace(/^[a-zA-Z0-9_+-]*\n/, "");
      el.appendChild(pre);
    } else {
      m.split(/`([^`\n]+)`/).forEach((t, j) => {
        if (j % 2 === 1) {
          const c = document.createElement("code");
          c.textContent = t;
          el.appendChild(c);
        } else {
          el.appendChild(document.createTextNode(t));
        }
      });
    }
  });
}

function occupe(oui) {
  $("btn-envoyer").disabled = oui || !pret;
  $("message").disabled = oui || !pret;
}

$("form-message").addEventListener("submit", (e) => {
  e.preventDefault();
  const texte = $("message").value.trim();
  if ((!texte && !imageJointe) || !pret) return;
  const b = bulle("moi");
  if (imageJointe) {
    const img = document.createElement("img");
    img.src = imageJointe.url;
    b.appendChild(img);
  }
  b.appendChild(document.createTextNode(texte || "Décris cette image."));
  envoyer({ type: "send", text: texte || "Décris cette image.", image: imageJointe ? imageJointe.octets : null });
  $("message").value = "";
  ajusterHauteur();
  retirerImage();
  enCours = bulle("embryon curseur");
  enCours.dataset.brut = "";
  occupe(true);
});

$("message").addEventListener("keydown", (e) => {
  if (e.key === "Enter" && !e.shiftKey) {
    e.preventDefault();
    $("form-message").requestSubmit();
  }
});
function ajusterHauteur() {
  const t = $("message");
  t.style.height = "auto";
  t.style.height = Math.min(t.scrollHeight, 200) + "px";
}
$("message").addEventListener("input", ajusterHauteur);

async function joindreImage(f) {
  const octets = Array.from(new Uint8Array(await f.arrayBuffer()));
  imageJointe = { octets, url: URL.createObjectURL(f) };
  $("apercu").src = imageJointe.url;
  $("piece-jointe").hidden = false;
}
$("fichier-image").addEventListener("change", async (e) => {
  const f = e.target.files[0];
  if (!f) return;
  await joindreImage(f);
  e.target.value = "";
});

// Glisser-déposer : une image est jointe au prochain message ; un texte, du code
// ou un PDF est ajouté à la base de savoir chiffrée.
const EXT_DOCS = /\.(pdf|txt|md|markdown|rst|csv|json|toml|ya?ml|xml|html?|rs|py|kt|java|c|h|cpp|hpp|cs|js|ts|go|sh|ps1|sql|tex|log|ini|cfg)$/i;
document.addEventListener("dragover", (e) => {
  e.preventDefault();
  document.body.classList.toggle("depot", pret);
});
document.addEventListener("dragleave", (e) => {
  if (!e.relatedTarget) document.body.classList.remove("depot");
});
document.addEventListener("drop", async (e) => {
  e.preventDefault();
  document.body.classList.remove("depot");
  if (!pret) return;
  for (const f of e.dataTransfer.files) {
    if (f.type.startsWith("image/")) {
      await joindreImage(f);
    } else if (EXT_DOCS.test(f.name)) {
      bulle("info", `Lecture de « ${f.name} »…`);
      const octets = Array.from(new Uint8Array(await f.arrayBuffer()));
      envoyer({ type: "add_document", name: f.name, bytes: octets });
    } else {
      bulle("info", `« ${f.name} » : type de fichier non pris en charge.`);
    }
  }
});
function retirerImage() {
  imageJointe = null;
  $("piece-jointe").hidden = true;
}
$("btn-retirer-image").addEventListener("click", retirerImage);

$("btn-reset").addEventListener("click", () => {
  $("fil").textContent = "";
  envoyer({ type: "reset" });
});

// ---------------------------------------------------------------- souvenirs
$("btn-souvenirs").addEventListener("click", () => {
  $("panneau-souvenirs").hidden = false;
  envoyer({ type: "list_memories", query: null });
});
$("btn-fermer-souvenirs").addEventListener("click", () => ($("panneau-souvenirs").hidden = true));
let minuterie = null;
$("recherche-souvenirs").addEventListener("input", (e) => {
  clearTimeout(minuterie);
  minuterie = setTimeout(() => envoyer({ type: "list_memories", query: e.target.value }), 250);
});
$("form-retenir").addEventListener("submit", (e) => {
  e.preventDefault();
  const t = $("texte-retenir").value.trim();
  if (t) envoyer({ type: "remember", text: t });
  $("texte-retenir").value = "";
});
function afficherSouvenirs(items) {
  const ul = $("liste-souvenirs");
  ul.textContent = "";
  if (!items.length) {
    const li = document.createElement("li");
    li.className = "discret";
    li.textContent = "Aucun souvenir pour l'instant.";
    ul.appendChild(li);
  }
  for (const s of items) {
    const li = document.createElement("li");
    const g = document.createElement("span");
    g.className = "genre";
    g.textContent = s.kind;
    const c = document.createElement("span");
    c.className = "contenu";
    c.textContent = s.content;
    const x = document.createElement("button");
    x.title = "Oublier";
    x.textContent = "✕";
    x.addEventListener("click", () => envoyer({ type: "forget", id: s.id }));
    li.append(g, c, x);
    ul.appendChild(li);
  }
}

// ---------------------------------------------------------------- événements de l'agent
listen("embryon-fermeture", () => {
  pret = false;
  occupe(true);
  montrer("ecran-chargement");
  $("chargement-texte").textContent = "Je relis notre conversation pour m'en souvenir…";
});

listen("embryon", ({ payload: ev }) => {
  switch (ev.type) {
    case "status":
      coffreExiste = ev.vault_exists;
      preparerVerrou();
      break;
    case "unlocked":
      if (ev.recovery_code) {
        $("code-affiche").textContent = ev.recovery_code;
        montrer("ecran-secours");
      } else {
        montrer("ecran-chargement");
      }
      break;
    case "progress":
      $("chargement-texte").textContent = ev.message;
      if (pret) bulle("info", ev.message);
      break;
    case "ready":
      pret = true;
      $("etat").textContent = ev.model + (ev.vision ? " · images" : "") + (ev.embeddings ? " · mémoire par le sens" : " · mémoire par mots-clés");
      if (!$("ecran-secours").classList.contains("actif")) montrer("ecran-chat");
      else $("btn-secours-ok").onclick = () => montrer("ecran-chat");
      occupe(false);
      $("message").focus();
      break;
    case "token":
      if (enCours) {
        // Morceau vide : ce qui a été affiché n'était qu'une réflexion du modèle, on l'efface.
        enCours.dataset.brut = ev.text === "" ? "" : enCours.dataset.brut + ev.text;
        formater(enCours, enCours.dataset.brut);
        $("fil").scrollTop = $("fil").scrollHeight;
      }
      break;
    case "answer": {
      if (enCours) {
        enCours.classList.remove("curseur");
        formater(enCours, ev.text);
        const s = document.createElement("span");
        s.className = "stats";
        const rappel = [];
        if (ev.memories_used) rappel.push(ev.memories_used + " souvenir(s)");
        if (ev.extracts_used) rappel.push(ev.extracts_used + " extrait(s)");
        s.textContent = ev.gen_tps.toFixed(1) + " tok/s · contexte " + ev.ctx_used + "/" + ev.ctx_max + (rappel.length ? " · " + rappel.join(", ") : "");
        enCours.appendChild(s);
      }
      enCours = null;
      occupe(false);
      $("message").focus();
      break;
    }
    case "memories":
      afficherSouvenirs(ev.items);
      break;
    case "info":
      bulle("info", ev.message);
      break;
    case "error":
      if ($("ecran-verrou").classList.contains("actif")) {
        $("verrou-erreur").textContent = ev.message;
        $("btn-verrou").disabled = false;
        preparerVerrou();
      } else if ($("ecran-chat").classList.contains("actif")) {
        if (enCours) { enCours.remove(); enCours = null; }
        bulle("erreur", ev.message);
        occupe(false);
      } else {
        $("chargement-texte").textContent = "Erreur : " + ev.message;
      }
      break;
    case "closed":
      invoke("quitter");
      break;
  }
});
