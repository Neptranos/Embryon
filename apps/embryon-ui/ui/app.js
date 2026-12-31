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
let modeNaissance = false;   // nouvelle naissance demandée sur l'écran du mot de passe
let naissance = null;        // où en est sa naissance : a_naitre, decouvre, nee
let enCours = null;          // bulle de la réponse que l'agent écrit en ce moment
const attendues = new Map(); // numéro du message → bulle de sa réponse
let numero = 0;              // dernier numéro donné à un message tapé
let parle = false;            // sa voix se fait entendre
let imageJointe = null;      // { octets: base64, url: string }
let pret = false;
// Un outil qui dure : le temps qui passe, ou l'accord attendu, s'affichent sur sa ligne.
function suivreAttente(b) {
  const debut = Date.now();
  b.dataset.quoi = b.textContent.replace(/…$/, "");
  const t = setInterval(() => {
    if (outilEnCours !== b) return clearInterval(t);
    const s = Math.round((Date.now() - debut) / 1000);
    if ($("validations").children.length) b.textContent = b.dataset.quoi + "… (j'attends ton accord)";
    else if (s >= 5) b.textContent = `${b.dataset.quoi}… (${s} s)`;
  }, 1000);
}
let outilEnCours = null;     // ligne « outil » en cours dans le fil

let verrouillee = false;     // absence : l'écran du mot de passe couvre tout
let ecranDessous = null;     // écran à remettre au déverrouillage

function montrer(id) {
  if (verrouillee) { ecranDessous = id; return; }
  document.querySelectorAll(".ecran").forEach((e) => e.classList.toggle("actif", e.id === id));
}

// ---------------------------------------------------------------- verrou
function preparerVerrou() {
  $("form-verrou").hidden = false;
  $("mdp2").hidden = coffreExiste && !modeSecours;
  $("code-secours").hidden = !modeSecours;
  $("lien-secours").hidden = !coffreExiste || modeNaissance;
  $("lien-naissance").hidden = !coffreExiste || modeSecours || verrouillee;
  $("choix-oublier").hidden = !modeNaissance;
  $("lien-naissance").textContent = modeNaissance ? "Annuler" : "Nouvelle naissance";
  $("lien-secours").textContent = modeSecours ? "J'ai mon mot de passe" : "Mot de passe oublié ?";
  $("mdp").placeholder = modeSecours ? "Nouveau mot de passe" : "Mot de passe";
  if (verrouillee) {
    $("lien-secours").hidden = true;
    $("verrou-texte").textContent = "Embryon s'est verrouillée. Elle continue son travail de fond.";
    $("btn-verrou").textContent = "Rouvrir";
  } else if (!coffreExiste) {
    $("verrou-texte").textContent = "Premier lancement : choisis le mot de passe qui protégera la mémoire d'Embryon (8 caractères minimum).";
    $("btn-verrou").textContent = "Créer le coffre";
  } else if (modeNaissance) {
    $("verrou-texte").textContent = "Embryon renaîtra sans aucun souvenir, avec un nouveau code de secours. Sa vie actuelle est gardée entière et chiffrée, à part, avec son code de secours à elle, sauf si tu coches la case. Ton mot de passe reste le même.";
    $("btn-verrou").textContent = "Préparer sa naissance";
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

$("lien-naissance").addEventListener("click", (e) => {
  e.preventDefault();
  modeNaissance = !modeNaissance;
  $("oublier").checked = false;
  $("verrou-erreur").textContent = "";
  preparerVerrou();
});

$("form-verrou").addEventListener("submit", (e) => {
  e.preventDefault();
  const mdp = $("mdp").value;
  if (verrouillee) return void rouvrir(mdp);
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
  if (!coffreExiste) envoyer({ type: "create", password: mdp, naissance: true });
  else if (modeNaissance) envoyer({ type: "nouvelle_naissance", password: mdp, oublier: $("oublier").checked });
  else if (modeSecours) envoyer({ type: "recover", code: $("code-secours").value, new_password: mdp });
  else envoyer({ type: "unlock", password: mdp });
});

$("btn-secours-ok").addEventListener("click", () => montrer("ecran-chargement"));

// Verrou d'absence : la page se couvre, et l'agent refuse toute demande d'ici là.
function verrouiller() {
  if (verrouillee) return;
  const dessous = document.querySelector(".ecran.actif")?.id;
  $("btn-verrou").disabled = false;
  $("verrou-erreur").textContent = "";
  $("mdp").value = "";
  montrer("ecran-verrou");
  verrouillee = true;
  ecranDessous = dessous;
  preparerVerrou();
  invoke("verrou_etat").then((e) => { if (e?.[1]) rouvrir(null); }).catch(() => {});
}
async function rouvrir(mdp) {
  $("btn-verrou").disabled = true;
  $("verrou-erreur").textContent = "";
  try {
    if (!await invoke("verrou_ouvrir", { mdp })) {
      $("verrou-erreur").textContent = mdp === null ? "Empreinte non reconnue : entre ton mot de passe." : "Mot de passe incorrect.";
    }
  } catch (x) {
    $("verrou-erreur").textContent = String(x);
  }
  $("btn-verrou").disabled = false;
  $("mdp").value = "";
  if (verrouillee) $("mdp").focus();
}
listen("verrou", ({ payload: ferme }) => {
  if (ferme) return verrouiller();
  if (!verrouillee) return;
  verrouillee = false;
  montrer(ecranDessous || "ecran-chat");
  if (pret) $("message").focus();
});
$("btn-verrouiller").addEventListener("click", () => invoke("verrou_fermer"));
// Signe de présence, au plus un toutes les 10 secondes.
let derniereActivite = 0;
for (const e of ["pointerdown", "pointermove", "keydown", "wheel"]) {
  document.addEventListener(e, () => {
    if (verrouillee || Date.now() - derniereActivite < 10000) return;
    derniereActivite = Date.now();
    invoke("verrou_activite").catch(() => {});
  }, { passive: true, capture: true });
}

// ---------------------------------------------------------------- discussion
function bulle(classe, texte) {
  const b = document.createElement("div");
  b.className = "bulle " + classe;
  if (texte !== undefined) b.textContent = texte;
  if (classe === "erreur") b.setAttribute("role", "alert");
  const bas = enBas() || classe === "moi";
  $("fil").appendChild(b);
  suivre(bas);
  return b;
}
// On ne ramène Jérémie en bas que s'il y était : il peut relire pendant qu'elle écrit.
function enBas() {
  const f = $("fil");
  return f.scrollHeight - f.scrollTop - f.clientHeight < 80;
}
function suivre(bas) {
  if (bas) $("fil").scrollTop = $("fil").scrollHeight;
}
// Bulle d'une réponse : le texte mis en forme, puis son pied.
function bulleEmbryon() {
  const b = bulle("embryon");
  const t = document.createElement("div");
  t.className = "texte";
  b.append(t);
  return b;
}
function piedDeReponse(question, reponse, stats) {
  const p = document.createElement("div");
  p.className = "pied";
  p.append(Texte.boutonCopier(() => reponse, "Copier la réponse"));
  if (question) p.append(boutonsAvis(question, reponse));
  if (stats) {
    const s = document.createElement("span");
    s.className = "stats";
    s.textContent = stats;
    p.append(s);
  }
  return p;
}

// Avis sur une réponse : 👍 = juste (Embryon pourra l'apprendre), 👎 = fausse, avec la
// bonne réponse si Jérémie la donne. Seules les réponses notées servent à l'évolution.
function boutonsAvis(question, reponse) {
  const z = document.createElement("div");
  z.className = "avis";
  const bon = document.createElement("button");
  bon.textContent = "👍";
  bon.title = "Réponse juste : Embryon peut l'apprendre";
  const faux = document.createElement("button");
  faux.textContent = "👎";
  faux.title = "Réponse fausse : donner la bonne réponse";
  const fin = (texte) => { z.textContent = texte; z.classList.add("fait"); };
  bon.onclick = () => {
    envoyer({ type: "avis", question, reponse, bon: true, correction: null });
    fin("👍 noté");
  };
  faux.onclick = () => {
    z.textContent = "";
    const t = document.createElement("textarea");
    t.placeholder = "La bonne réponse (facultatif : sans elle, rien n'est appris)";
    t.rows = 3;
    const ok = document.createElement("button");
    ok.textContent = "Envoyer";
    ok.onclick = () => {
      const c = t.value.trim();
      envoyer({ type: "avis", question, reponse, bon: false, correction: c || null });
      fin(c ? "👎 correction notée" : "👎 noté");
    };
    z.append(t, ok);
    t.focus();
  };
  z.append(bon, faux);
  return z;
}

// Le champ reste ouvert pendant une réponse : les messages suivants attendent leur tour.
function actualiserSaisie() {
  $("btn-envoyer").disabled = !pret;
  $("message").disabled = !pret;
  $("btn-stop").hidden = !attendues.size && !parle;
}

// Bulle vide où viendra la réponse au message de ce numéro.
function attendreReponse(id) {
  const b = bulleEmbryon();
  b.classList.add("curseur");
  b.dataset.brut = "";
  attendues.set(id, b);
  actualiserSaisie();
}
function finirReponse(id) {
  const b = attendues.get(id);
  attendues.delete(id);
  if (enCours === b) enCours = null;
  if (b) b.classList.remove("curseur", "reflechit");
  actualiserSaisie();
  return b;
}
function arreter() {
  if (attendues.size || parle) invoke("agent_stop");
}
$("btn-stop").addEventListener("click", arreter);
document.addEventListener("keydown", (e) => {
  if (e.key !== "Escape") return;
  // Échap la fait taire même si un panneau est ouvert.
  if (!fermerPanneaux() || parle) arreter();
});
// Un lien d'une réponse s'ouvre dans le navigateur d'Embryon, jamais à la place de la page.
document.addEventListener("click", (e) => {
  const a = e.target.closest && e.target.closest("a[href]");
  if (!a || a.hasAttribute("download") || a.id === "lien-secours") return;
  e.preventDefault();
  const url = a.getAttribute("href");
  if (!/^https?:\/\//i.test(url)) return;
  $("panneau-nav").hidden = false;
  placerOnglet();
  invoke("navigateur_aller", { url }).catch((x) => bulle("erreur", String(x)));
});

// ---------------------------------------------------------------- frappe en direct
// Voulu par Jérémie : Embryon voit comment il écrit (hésitations, pauses, passages
// effacés, reformulations). Mesuré seulement dans ce champ, jamais ailleurs sur le PC ;
// le résumé part avec le message et reste dans le coffre chiffré.
let frappe = null;
let fragmentEnCours = "";
function nouvelleFrappe() {
  frappe = { debut: 0, dernier: 0, tapes: 0, pauses: 0, plus_longue_pause_ms: 0, effaces: 0, fragments: [] };
  fragmentEnCours = "";
}
nouvelleFrappe();
function finirFragment() {
  const f = fragmentEnCours.trim();
  if (f.length >= 3 && frappe.fragments.length < 10) frappe.fragments.push(f.slice(0, 120));
  fragmentEnCours = "";
}
let valeurAvant = "";
$("message").addEventListener("beforeinput", () => { valeurAvant = $("message").value; });
$("message").addEventListener("input", (e) => {
  const now = performance.now();
  const v = $("message").value;
  if (!frappe.debut) frappe.debut = now;
  if (frappe.dernier) {
    const pause = now - frappe.dernier;
    if (pause > 2000) frappe.pauses++;
    frappe.plus_longue_pause_ms = Math.max(frappe.plus_longue_pause_ms, Math.round(pause));
  }
  frappe.dernier = now;
  if ((e.inputType || "").startsWith("delete")) {
    // Ce qui a disparu, entre le début et la fin communs des deux versions.
    let p = 0;
    while (p < v.length && p < valeurAvant.length && v[p] === valeurAvant[p]) p++;
    let s = 0;
    while (s < v.length - p && s < valeurAvant.length - p && v[v.length - 1 - s] === valeurAvant[valeurAvant.length - 1 - s]) s++;
    const parti = valeurAvant.slice(p, valeurAvant.length - s);
    frappe.effaces += parti.length;
    fragmentEnCours = (e.inputType === "deleteContentBackward" ? parti + fragmentEnCours : fragmentEnCours + parti);
  } else {
    finirFragment();
    frappe.tapes += (e.data || "").length || 1;
  }
});
function resumeFrappe() {
  finirFragment();
  if (!frappe.debut) return null;
  const r = {
    duree_ms: Math.round(performance.now() - frappe.debut),
    tapes: frappe.tapes,
    pauses: frappe.pauses,
    plus_longue_pause_ms: frappe.plus_longue_pause_ms,
    effaces: frappe.effaces,
    fragments: frappe.fragments,
  };
  nouvelleFrappe();
  return r;
}

// ------------------------------------------------------- Embryon intervient avant la fin
// Ce qui est écrit est lu par Embryon ici, sur ce PC, avant l'envoi ; elle peut le dire en
// un mot au-dessus du champ. Elle ne touche jamais au texte. Réglage : fenetre.interventions.
let brouillonLu = 0;
let brouillonJuge = 0;
let brouillonMinuteur = 0;
let presence = 0;
// Écrit d'une traite, sans respirer : tant de mots nouveaux se lisent quand même.
const SANS_PAUSE = 25;
// Une respiration : elle lit d'avance. Une phrase finie ou une vraie pause : elle se demande
// aussi si elle doit intervenir, ce qui coûte un calcul de plus.
const RESPIRATION = 900;
const VRAIE_PAUSE = 2500;
const nombreDeMots = (t) => t.split(/\s+/).filter((m) => /[\p{L}\p{N}]/u.test(m)).length;
function ranger() {
  $("intervention").hidden = true;
}
$("intervention-fermer").onclick = ranger;
function suivreBrouillon() {
  clearTimeout(brouillonMinuteur);
  const texte = $("message").value;
  const mots = nombreDeMots(texte);
  if (!mots) {
    if (brouillonLu) invoke("agent_send", { request: { type: "brouillon", texte: "" }, frappe: null });
    brouillonLu = brouillonJuge = 0;
    ranger();
    return;
  }
  const phrases = (texte.match(/\S+\s+\S*[.!?…](?=\s|$)/g) || []).length;
  if (!pret) return;
  // Trop court pour être lu d'avance, mais elle sait qu'il écrit : elle ne recharge rien.
  if (Date.now() - presence > 10000) {
    presence = Date.now();
    invoke("agent_send", { request: { type: "present" }, frappe: null });
  }
  if (mots < 15 && phrases < 3) return;
  // Seulement s'il y a du nouveau.
  const nouveau = (avant) => !avant || Math.abs(mots - avant) >= 8;
  if (!nouveau(brouillonJuge)) return;
  const envoyer = (lire, texte = $("message").value) => {
    brouillonLu = mots;
    if (!lire) brouillonJuge = mots;
    invoke("agent_send", { request: { type: "brouillon", texte, lire }, frappe: null });
  };
  // Jusqu'au dernier mot fini.
  if (Math.abs(mots - brouillonLu) >= SANS_PAUSE) envoyer(true, texte.replace(/\S+$/, ""));
  brouillonMinuteur = setTimeout(() => {
    if (/[.!?…]\s*$/.test(texte)) return envoyer(false);
    if (nouveau(brouillonLu)) envoyer(true);
    brouillonMinuteur = setTimeout(() => envoyer(false), VRAIE_PAUSE - RESPIRATION);
  }, RESPIRATION);
}
$("message").addEventListener("input", suivreBrouillon);

$("form-message").addEventListener("submit", (e) => {
  e.preventDefault();
  clearTimeout(brouillonMinuteur);
  const texte = $("message").value.trim();
  if ((!texte && !imageJointe) || !pret) return;
  const b = bulle("moi");
  if (imageJointe) {
    const img = document.createElement("img");
    img.src = imageJointe.url;
    b.appendChild(img);
  }
  b.appendChild(document.createTextNode((visionActive && !imageJointe ? "👁 " : "") + (texte || "Décris cette image.")));
  const id = ++numero;
  invoke("agent_send", {
    request: { type: "send", id, text: texte || "Décris cette image.", image: imageJointe ? imageJointe.octets : null },
    frappe: resumeFrappe(),
  });
  $("message").value = "";
  brouillonLu = brouillonJuge = 0;
  ranger();
  ajusterHauteur();
  retirerImage();
  attendreReponse(id);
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
  const octets = await enBase64(f);
  retirerImage();
  imageJointe = { octets, url: URL.createObjectURL(f) };
  $("apercu").src = imageJointe.url;
  $("piece-jointe").hidden = false;
}
$("fichier-image").addEventListener("change", async (e) => {
  const f = e.target.files[0];
  if (!f) return;
  if (f.type.startsWith("video/") || f.type.startsWith("audio/")) await joindreVideo(f);
  else if (f.type.startsWith("image/")) await joindreImage(f);
  else if (EXT_DOCS.test(f.name)) await ajouterDocument(f);
  e.target.value = "";
});

// Glisser-déposer : une image est jointe au prochain message ; un texte, du code
// ou un PDF est ajouté à la base de savoir chiffrée.
const EXT_DOCS = /\.(pdf|docx|docm|pptx|odt|odp|epub|xlsx|xlsm|xlsb|xls|ods|txt|md|markdown|rst|csv|json|toml|ya?ml|xml|html?|rs|py|kt|java|c|h|cpp|hpp|cs|js|ts|go|sh|ps1|sql|tex|log|ini|cfg)$/i;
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
    } else if (f.type.startsWith("video/") || f.type.startsWith("audio/")) {
      await joindreVideo(f);
    } else if (EXT_DOCS.test(f.name)) {
      await ajouterDocument(f);
    } else {
      bulle("info", `« ${f.name} » : type de fichier non pris en charge.`);
    }
  }
});
async function ajouterDocument(f) {
  bulle("info", `Lecture de « ${f.name} »…`);
  const octets = await enBase64(f);
  envoyer({ type: "add_document", name: f.name, bytes: octets });
}
function retirerImage() {
  if (imageJointe && imageJointe.url.startsWith("blob:") && !document.querySelector(`#fil img[src="${imageJointe.url}"]`)) URL.revokeObjectURL(imageJointe.url);
  imageJointe = null;
  $("piece-jointe").hidden = true;
}
$("btn-retirer-image").addEventListener("click", retirerImage);

$("btn-reset").addEventListener("click", () => {
  // Une réponse en cours s'arrête d'abord : elle n'a plus de bulle où venir.
  if (attendues.size || parle) invoke("agent_stop");
  $("fil").textContent = "";
  envoyer({ type: "reset" });
});

// ---------------------------------------------------------------- souvenirs
$("btn-souvenirs").addEventListener("click", () => {
  if (ouvrirPanneau("panneau-souvenirs", $("btn-souvenirs"))) envoyer({ type: "list_memories", query: null });
});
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
    const x = boutonEffacer("Oublier ce souvenir", () => envoyer({ type: "forget", id: s.id }));
    li.append(g, c, x);
    ul.appendChild(li);
  }
}

// ---------------------------------------------------------------- événements de l'agent
listen("empreinte_refusee", () => {
  montrer("ecran-chargement");
  $("chargement-texte").textContent = "Empreinte non reconnue : Embryon se ferme.";
});

listen("embryon-fermeture", () => {
  pret = false;
  actualiserSaisie();
  montrer("ecran-chargement");
  $("chargement-texte").textContent =
    "Je relis notre conversation pour m'en souvenir… Ferme encore une fois pour ne pas attendre.";
});

listen("embryon", ({ payload: ev }) => {
  switch (ev.type) {
    case "status":
      coffreExiste = ev.vault_exists;
      preparerVerrou();
      break;
    case "unlocked":
      coffreExiste = true;
      modeSecours = modeNaissance = false;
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
      actualiserSaisie();
      $("message").focus();
      break;
    case "naissance":
      naissance = ev.phase;
      $("message").placeholder = naissance === "a_naitre" ? "Réveille-toi Embryon" : "Écris à Embryon…";
      break;
    case "intervention":
      if (ev.voix) bulle("embryon", ev.texte);
      else if ($("message").value.trim()) {
        $("intervention-texte").textContent = ev.texte;
        $("intervention").hidden = false;
      }
      break;
    case "suite": // elle parle d'elle-même, après une création
      attendreReponse(ev.id);
      enCours = attendues.get(ev.id);
      break;
    case "debut":
      enCours = attendues.get(ev.id) || null;
      break;
    case "reflexion":
      if (enCours) enCours.classList.add("reflechit");
      break;
    case "token":
      if (enCours) {
        enCours.classList.remove("reflechit");
        // Morceau vide : ce qui a été affiché n'était qu'une réflexion du modèle, on l'efface.
        enCours.dataset.brut = ev.text === "" ? "" : enCours.dataset.brut + ev.text;
        Texte.ecrire(enCours.firstChild, enCours.dataset.brut, enBas, suivre);
      }
      break;
    case "answer": {
      const b = finirReponse(ev.id);
      if (b && !b.isConnected) break; // discussion effacée entre-temps
      if (b) {
        const bas = enBas();
        Texte.finir(b.firstChild, ev.text);
        const rappel = [];
        if (ev.interrompue) rappel.push("arrêtée");
        if (ev.memories_used) rappel.push(ev.memories_used + " souvenir(s)");
        if (ev.extracts_used) rappel.push(ev.extracts_used + " extrait(s)");
        if (ev.expert) rappel.push("expert " + ev.expert);
        const stats = ev.gen_tps.toFixed(1) + " tok/s · contexte " + ev.ctx_used + "/" + ev.ctx_max + (rappel.length ? " · " + rappel.join(", ") : "");
        b.append(piedDeReponse(ev.interrompue ? "" : ev.question, ev.text, stats));
        suivre(bas);
      }
      break;
    }
    case "echec": {
      const b = finirReponse(ev.id);
      if (b) b.remove();
      bulle("erreur", ev.message);
      break;
    }
    case "conversations":
      afficherConversations(ev);
      break;
    case "conversation":
      afficherConversation(ev);
      break;
    case "savoir":
      afficherSavoir(ev);
      break;
    case "memories":
      afficherSouvenirs(ev.items);
      break;
    case "tool_call": {
      const b = document.createElement("div");
      b.className = "bulle outil";
      b.textContent = decrireOutil(ev.name, ev.args) + "…";
      if (enCours) $("fil").insertBefore(b, enCours); else $("fil").appendChild(b);
      outilEnCours = b;
      suivreAttente(b);
      if (["chercher_web", "ouvrir_page", "cliquer", "ecrire", "page_precedente", "voir_page", "lire_page", "defiler", "choisir_option", "survoler", "touche", "joindre_fichier"].includes(ev.name)) {
        $("panneau-nav").hidden = false;
      }
      $("fil").scrollTop = $("fil").scrollHeight;
      break;
    }
    case "tool_done":
      if (outilEnCours) {
        outilEnCours.textContent = outilEnCours.dataset.quoi + (ev.ok ? "" : " : " + ev.resume);
        outilEnCours.classList.add(ev.ok ? "ok" : "echec");
        outilEnCours = null;
      }
      break;
    case "journal":
      afficherJournal(ev.items);
      break;
    case "chaleur": // affiché seulement tant que ça dure
      $("bandeau-chaleur").textContent = ev.etat === "illisible"
        ? "🌡️ Je n'arrive plus à lire la température de ta carte graphique : si elle chauffe trop, je ne pourrai pas ralentir."
        : "🌡️ Ta carte graphique est chaude : je ralentis un peu pour la laisser refroidir. Rien n'est perdu.";
      $("bandeau-chaleur").hidden = ev.etat === "normale";
      break;
    case "info":
      bulle("info", ev.message);
      break;
    case "error":
      if (!verrouillee && $("ecran-verrou").classList.contains("actif")) {
        $("verrou-erreur").textContent = ev.message;
        $("btn-verrou").disabled = false;
        preparerVerrou();
      } else if ($("ecran-chat").classList.contains("actif")) {
        bulle("erreur", ev.message);
      } else {
        $("chargement-texte").textContent = "Erreur : " + ev.message;
      }
      break;
  }
});


// ================================================================ phase 4
// ---------------------------------------------------------------- outils
const NOMS_OUTILS = {
  afficher: (a) => "Je pose « " + (a.titre || a.id) + " » ici",
  chercher_discussions: () => "Je cherche dans nos anciennes discussions",
  relire_discussion: () => "Je relis une ancienne discussion",
  se_mettre_en_veille: () => "Je me mets en veille",
  regarder_ecran: () => "Je regarde ton écran",
  regarder_de_pres: () => "Je regarde de plus près",
  regarder_camera: () => "Je regarde par la caméra",
  lister_accessoires: () => "Je regarde les appareils branchés",
  comprendre_media: () => "Je regarde et j'écoute le média joint",
  ecouter_sons: () => "J'écoute les sons autour de moi",
  decouvrir_appareils: () => "Je cherche les appareils autour de moi",
  appareil_http: () => "J'interroge un appareil du réseau local",
  appareil_serie: () => "Je parle à un appareil série",
  cles_usb: () => "Je regarde les clés USB",
  cle_lister: () => "Je regarde les fichiers de la clé",
  cle_lire: () => "Je lis un fichier de la clé",
  cle_ranger: () => "Je range la clé",
  cle_annuler: () => "J'annule le rangement de la clé",
  chercher_web: (a) => `Je cherche « ${a.requete || ""} »`,
  ouvrir_page: (a) => `J'ouvre ${a.adresse || "une page"}`,
  lire_page: (a) => `Je lis la page${a.partie > 1 ? " (partie " + a.partie + ")" : ""}`,
  cliquer: (a) => `Je clique sur l'élément ${a.element}`,
  ecrire: (a) => `J'écris « ${a.texte || ""} » dans l'élément ${a.element}`,
  choisir_option: (a) => `Je choisis « ${a.option || ""} »`,
  survoler: (a) => `Je passe la souris sur l'élément ${a.element}`,
  touche: (a) => `J'appuie sur ${a.nom || "une touche"}`,
  joindre_fichier: (a) => `Je joins ${a.fichier || "un fichier"}`,
  page_precedente: () => "Je reviens à la page précédente",
  defiler: () => "Je fais défiler la page",
  voir_page: () => "Je regarde la page",
  creer_image: (a) => "Je prépare une image : " + (a.description || "").slice(0, 80),
  retoucher_image: (a) => "Je prépare la retouche : " + (a.consigne || "").slice(0, 80),
  creer_video: (a) => "Je prépare une vidéo : " + (a.description || "").slice(0, 80),
  retoucher_video: (a) => "Je prépare la vidéo modifiée : " + (a.consigne || "").slice(0, 80),
  executer_python: () => "J'exécute un programme Python (bac à sable)",
  executer_code: (a) => `J'exécute un programme ${a.langage || ""} (bac à sable)`,
  ecrire_projet: (a) => `J'écris le projet « ${a.nom || ""} »`,
  tester_projet: (a) => `Je teste le projet « ${a.nom || ""} »`,
  apprendre_langage: () => "Je prépare l'apprentissage d'un langage",
  mon_environnement: () => "Je regarde comment je vais et ce qui m'entoure",
  habitudes: () => "Je relis tes habitudes",
  apprendre: (a) => `Je note ce sujet à apprendre : ${(a.sujet || "").slice(0, 80)}`,
  confier_tache: (a) => `Je note la tâche : ${(a.consigne || "").slice(0, 80)}`,
  lister_taches: () => "Je relis mes tâches de fond",
  annuler_tache: (a) => `J'arrête la tâche n° ${a.numero}`,
  modifier_charte: () => "Je modifie ma charte",
  revenir_charte: () => "Je reviens à ma charte précédente",
  montrer: () => "Je te montre sur l'écran",
  activer_outils: () => "Je sors les outils qu'il me faut",
};
function decrireOutil(nom, args) {
  const f = NOMS_OUTILS[nom];
  return f ? f(args || {}) : nom;
}

// ---------------------------------------------------------------- capteurs
const NOMS_CAPTEURS = { micro: "Micro", ecran: "Écran", camera: "Caméra", accessoires: "Accessoires", applications: "Applications" };
const AIDE_CAPTEURS = {
  micro: "Micro : Embryon écoute « Réveille-toi Embryon », puis te répond à voix haute",
  ecran: "Écran : Embryon peut regarder ton écran quand c'est utile",
  camera: "Caméra : Embryon peut prendre une photo quand c'est utile",
  accessoires: "Accessoires : Embryon voit les appareils branchés et te prévient des changements",
  applications: "Applications : Embryon voit les applications ouvertes et y agit à ta place. Couper arrête sa main tout de suite",
};
function afficherCapteurs(etats) {
  const cam = etats.find((e) => e.capteur === "camera");
  if (cam && !cam.allume && visionActive) {
    visionActive = false;
    afficherVision();
  }
  const zone = $("capteurs");
  zone.textContent = "";
  for (const e of etats) {
    const b = document.createElement("button");
    b.className = "capteur" + (e.allume ? " allume" : "") + (e.en_cours ? " en-cours" : "");
    b.title = AIDE_CAPTEURS[e.capteur] + (e.allume ? " — allumé (clic pour couper)" : " — coupé (clic pour allumer)")
      + (e.dernier_usage ? " · dernière utilisation " + e.dernier_usage : "");
    const v = document.createElement("span");
    v.className = "voyant";
    b.append(v, document.createTextNode(NOMS_CAPTEURS[e.capteur]));
    b.addEventListener("click", () => invoke("capteur_basculer", { capteur: e.capteur, allume: !e.allume }));
    zone.appendChild(b);
  }
}
listen("capteurs", ({ payload }) => afficherCapteurs(payload));
invoke("capteurs_etat").then(afficherCapteurs);

// ---------------------------------------------------------------- voix
function etatVoix(texte, classe) {
  const el = $("etat-voix");
  el.textContent = texte;
  el.className = classe || "";
  el.hidden = !texte;
}
// Bandeau bien visible : elle dort, le micro est muet, ou une phrase est à lire.
let lecture = false;          // enregistrement de la voix en cours
function bandeau(texte, bouton, action, classe) {
  const el = $("bandeau-voix");
  el.hidden = !texte;
  el.className = classe || "";
  $("bandeau-texte").textContent = texte || "";
  $("bandeau-action").textContent = bouton || "";
  $("bandeau-action").hidden = !bouton;
  $("bandeau-action").onclick = action || null;
}
function endormie(appel) {
  etatVoix("🎙 en veille");
  if (lecture) return;
  bandeau("😴 Je dors. Dis « Réveille-toi Embryon » pour me parler.", "Réveiller", () => invoke("voix_reveiller"));
  if (appel) {
    void $("bandeau-voix").offsetWidth; // relance l'animation
    $("bandeau-voix").classList.add("appel");
  }
}
function reveillee() {
  etatVoix("🎙 je t'écoute", "ecoute");
  if (!lecture) bandeau("");
}
function enregistrerVoix() {
  invoke("voix_empreinte", { annuler: false }).catch((e) => bulle("info", String(e)));
}
function finLecture() {
  lecture = false;
  endormie();
}
listen("voix", ({ payload: ev }) => {
  switch (ev.type) {
    case "demarrage":
      etatVoix("🎙 chargement de la voix…");
      break;
    case "pret":
      endormie();
      $("etat-voix").title = "Micro : " + ev.micro + " · sortie : " + ev.sortie;
      // Née ici, elle apprend sa voix en l'écoutant : rien à lire.
      if (!ev.empreinte && !naissance) {
        const b = bulle("info", "Embryon ne connaît pas encore ta voix : elle écoute tout le monde. ");
        const btn = document.createElement("button");
        btn.className = "lien";
        btn.textContent = "Lui apprendre ma voix (cinq phrases à lire)";
        btn.addEventListener("click", enregistrerVoix);
        b.appendChild(btn);
      }
      break;
    case "eveillee":
    case "interrompue":
      reveillee();
      break;
    case "en_veille":
      endormie();
      break;
    case "endormie":
      endormie(true);
      break;
    case "parle":
      parle = ev.oui;
      actualiserSaisie();
      break;
    case "micro_muet":
      etatVoix(ev.oui ? "🎙 aucun son du micro : est-il coupé, ou le casque éteint ?" : "🎙 micro revenu", ev.oui ? "erreur" : "");
      break;
    case "empreinte":
      lecture = true;
      bandeau((ev.refaire ? "Je n'ai pas bien entendu, encore une fois. " : "") + "Lis à voix normale (" + ev.numero + " sur " + ev.total + ") : « " + ev.phrase + " »",
        "Annuler", () => { invoke("voix_empreinte", { annuler: true }); finLecture(); }, "lecture");
      break;
    case "empreinte_faite":
      if (!lecture) {
        const b = bulle("info", "Embryon a appris ta voix en t'écoutant : elle n'écoute plus que toi. ");
        const btn = document.createElement("button");
        btn.className = "lien";
        btn.textContent = "Ce n'était pas toi ? Lui réapprendre (cinq phrases à lire)";
        btn.addEventListener("click", enregistrerVoix);
        b.appendChild(btn);
        break;
      }
      finLecture();
      bulle("info", ev.coherence < 0.7
        ? "Ta voix est enregistrée, mais il y avait du bruit : refais-le au calme pour qu'Embryon te reconnaisse mieux."
        : "Ta voix est enregistrée : Embryon n'écoute plus que toi.");
      break;
    case "requete":
      reveillee();
      bulle("moi", "🎙 " + (visionActive ? "👁 " : "") + ev.texte);
      attendreReponse(ev.id);
      break;
    case "voix_inconnue":
      etatVoix("🎙 voix inconnue ignorée");
      break;
    case "arretee":
      lecture = parle = false;
      actualiserSaisie();
      etatVoix("");
      bandeau("");
      break;
    case "erreur":
      if (lecture) finLecture();
      etatVoix("🎙 voix indisponible", "erreur");
      bulle("info", "Voix : " + ev.message);
      break;
  }
});

// ---------------------------------------------------------------- créations (images, vidéos)
const creations = new Map(); // numéro → bulle d'avancement
listen("creation_debut", ({ payload: c }) => {
  const b = bulle("info creation-en-cours", "🎨 Je crée (je te répondrai après) : " + c.titre);
  const barre = document.createElement("progress");
  const stop = document.createElement("button");
  stop.type = "button";
  stop.className = "copier";
  stop.textContent = "Annuler";
  stop.addEventListener("click", () => {
    stop.disabled = true;
    invoke("creation_annuler", { numero: c.numero });
  });
  b.append(barre, stop);
  creations.set(c.numero, b);
  suivre(true);
});
listen("creation_avance", ({ payload: c }) => {
  const barre = creations.get(c.numero)?.querySelector("progress");
  if (barre) {
    barre.max = c.total;
    barre.value = c.faites;
    barre.title = c.faites + " / " + c.total;
  }
});
function finCreation(numero) {
  creations.get(numero)?.remove();
  creations.delete(numero);
}
listen("creation_erreur", ({ payload: c }) => {
  finCreation(c.numero);
  bulle("info", c.annulee ? "Création annulée : " + c.titre : "Création impossible (" + c.titre + ") : " + c.message);
});
listen("creation", ({ payload: c }) => {
  finCreation(c.numero);
  const b = bulle("embryon image-creee");
  const octets = Uint8Array.from(atob(c.donnees), (x) => x.charCodeAt(0));
  const url = URL.createObjectURL(new Blob([octets], { type: c.mime }));
  const video = c.mime.startsWith("video/");
  const media = document.createElement(video ? "video" : "img");
  media.src = url;
  media.title = c.titre;
  if (video) {
    media.controls = true;
    media.loop = true;
    media.autoplay = true;
    media.muted = true;
  } else {
    media.alt = c.titre;
  }
  const a = document.createElement("a");
  a.href = url;
  a.download = "embryon-" + new Date().toISOString().slice(0, 19).replace(/[:T]/g, "-") + (video ? ".webm" : ".png");
  a.textContent = video ? "Enregistrer la vidéo" : "Enregistrer l'image";
  a.className = "lien";
  const t = document.createElement("div");
  t.className = "stats";
  t.textContent = c.titre + " · " + c.secondes + " s";
  b.append(media, a);
  if (c.fichier) {
    a.remove(); // déjà un vrai fichier
    for (const [nom, montrer] of [["Ouvrir", false], ["Dossier", true]]) {
      const o = document.createElement("button");
      o.type = "button";
      o.className = "copier";
      o.textContent = nom;
      o.title = c.fichier;
      o.addEventListener("click", () => invoke("element_ouvrir", { fichier: c.fichier, montrer }).catch((e) => bulle("info", String(e))));
      b.append(o);
    }
  }
  b.append(t);
  $("fil").scrollTop = $("fil").scrollHeight;
});

// Vidéo jointe : gardée côté Embryon pour la modifier (pas envoyée au lecteur d'images).
async function joindreVideo(f) {
  const octets = await enBase64(f);
  await invoke("joindre_video", { octets, nom: f.name });
  const son = f.type.startsWith("audio/");
  bulle("info", (son ? "🎵 Son joint : « " : "🎞 Vidéo jointe : « ") + f.name +
    (son ? " ». Embryon peut l'écouter et le résumer." : " ». Embryon peut la regarder, la résumer ou la modifier."));
}

listen("accessoires", ({ payload: c }) => {
  for (const a of c.branches) bulle("info", `Branché : ${a.nom} (${a.detail})`);
  for (const a of c.debranches) bulle("info", `Débranché : ${a.nom}`);
});

async function joindreCapture(capteur) {
  try {
    const octets = await invoke("capturer", { capteur });
    imageJointe = { octets, url: "data:image/jpeg;base64," + octets };
    $("apercu").src = imageJointe.url;
    $("piece-jointe").hidden = false;
    $("message").focus();
  } catch (e) {
    bulle("erreur", String(e));
  }
}
$("btn-capture-ecran").addEventListener("click", () => joindreCapture("ecran"));
$("btn-capture-camera").addEventListener("click", () => joindreCapture("camera"));

// Vision en direct : l'image la plus récente de la caméra part avec chaque message.
let visionActive = false;
function afficherVision() {
  const b = $("btn-vision");
  b.classList.toggle("actif", visionActive);
  b.title = visionActive
    ? "Vision en direct allumée : Embryon voit ta caméra à chaque message (clic pour couper)"
    : "Vision en direct : Embryon voit ce que filme ta caméra à chaque message";
}
$("btn-vision").addEventListener("click", async () => {
  $("btn-vision").disabled = true;
  try {
    visionActive = await invoke("vision_directe", { actif: !visionActive });
    bulle("info", visionActive ? "👁 Vision en direct allumée : Embryon voit ce que filme ta caméra à chaque message." : "👁 Vision en direct coupée.");
  } catch (e) {
    visionActive = false;
    bulle("info", "Vision en direct impossible : " + e);
  }
  $("btn-vision").disabled = false;
  afficherVision();
});
afficherVision();

// ---------------------------------------------------------------- validations
const ICONES = { connexion: "🔑", achat: "💳", formulaire: "📨", telechargement: "⬇", capteur: "👁", application: "🖱" };
listen("validation", ({ payload: d }) => {
  const c = document.createElement("div");
  c.className = "validation";
  c.id = "validation-" + d.id;
  const h = document.createElement("h3");
  h.textContent = (ICONES[d.categorie] || "❓") + " " + d.titre;
  const p = document.createElement("div");
  p.className = "detail";
  p.textContent = d.detail;
  const boutons = document.createElement("div");
  boutons.className = "boutons";
  const non = document.createElement("button");
  non.className = "refuser";
  non.textContent = "Refuser";
  const oui = document.createElement("button");
  oui.textContent = "Accepter";
  const repondre = async (ok) => {
    c.remove();
    const final = await invoke("validation_repondre", { id: d.id, ok, titre: d.titre });
    if (ok && !final) bulle("info", "Empreinte non reconnue : « " + d.titre + " » est refusé.");
  };
  non.addEventListener("click", () => repondre(false));
  oui.addEventListener("click", () => repondre(true));
  boutons.append(non, oui);
  c.append(h, p, boutons);
  $("validations").appendChild(c);
});
listen("validation_close", ({ payload: d }) => {
  const c = $("validation-" + d.id);
  if (c) c.remove();
});

// ---------------------------------------------------------------- journal
$("btn-journal").addEventListener("click", () => {
  if (ouvrirPanneau("panneau-journal", $("btn-journal"))) envoyer({ type: "list_journal", genre: $("filtre-journal").value || null });
});
$("filtre-journal").addEventListener("change", (e) => envoyer({ type: "list_journal", genre: e.target.value || null }));
function afficherJournal(items) {
  const ul = $("liste-journal");
  ul.textContent = "";
  for (const l of items) {
    const li = document.createElement("li");
    const d = document.createElement("span");
    d.className = "date";
    d.textContent = l.date + " · " + l.genre;
    li.append(d, document.createTextNode(l.detail));
    ul.appendChild(li);
  }
  if (!items.length) {
    const li = document.createElement("li");
    li.className = "discret";
    li.textContent = "Rien pour l'instant.";
    ul.appendChild(li);
  }
}

// ---------------------------------------------------------------- navigateur
// L'onglet du navigateur est une vue native posée par Rust sur #nav-vue : la page
// lui donne sa place, et le cache quand un panneau ou une carte passerait dessous.
let placementPrevu = false;
function placerOnglet() {
  if (placementPrevu) return;
  placementPrevu = true;
  requestAnimationFrame(() => { placementPrevu = false; placerMaintenant(); });
}
function placerMaintenant() {
  const vue = $("nav-vue");
  const r = vue.getBoundingClientRect();
  const recouvert = $("validations").children.length > 0
    || PANNEAUX.some((p) => !$(p).hidden);
  const visible = !$("panneau-nav").hidden && $("ecran-chat").classList.contains("actif")
    && !recouvert && r.width > 1 && r.height > 1;
  invoke("navigateur_placer", { place: { x: r.left, y: r.top, largeur: r.width, hauteur: r.height, visible } }).catch(() => {});
}
new ResizeObserver(placerOnglet).observe($("nav-vue"));
window.addEventListener("resize", placerOnglet);
for (const id of ["panneau-nav", "panneau-souvenirs", "panneau-journal", "ecran-chat"]) {
  new MutationObserver(placerOnglet).observe($(id), { attributes: true, attributeFilter: ["hidden", "class"] });
}
new MutationObserver(placerOnglet).observe($("validations"), { childList: true });

$("btn-navigateur").addEventListener("click", () => {
  const p = $("panneau-nav");
  p.hidden = !p.hidden;
});
$("nav-fermer").addEventListener("click", () => ($("panneau-nav").hidden = true));
$("form-adresse").addEventListener("submit", async (e) => {
  e.preventDefault();
  let v = $("nav-adresse").value.trim();
  if (!v) return;
  if (!/^[a-z]+:\/\//i.test(v) && (/\s/.test(v) || !/\./.test(v))) {
    v = "https://search.brave.com/search?q=" + encodeURIComponent(v);
  }
  try { await invoke("navigateur_aller", { url: v }); } catch (err) { bulle("erreur", String(err)); }
});
$("nav-retour").addEventListener("click", () => invoke("navigateur_retour").catch((e) => bulle("erreur", String(e))));

listen("navigateur", ({ payload: ev }) => {
  switch (ev.type) {
    case "demarrage":
      $("panneau-nav").hidden = false;
      $("nav-vide").textContent = "Ouverture du navigateur…";
      $("nav-vide").hidden = false;
      break;
    case "placer":
      placerOnglet();
      break;
    case "page":
      $("nav-vide").hidden = true;
      placerOnglet();
      if (document.activeElement !== $("nav-adresse")) $("nav-adresse").value = ev.url === "about:blank" ? "" : ev.url;
      break;
    case "shields":
      $("nav-shields").textContent = "🛡 " + ev.bloques;
      break;
    case "obstacle":
      // Vérification humaine, refus… : Embryon ne la contourne pas, Jérémie peut la faire.
      $("panneau-nav").hidden = false;
      bulle("info", "🧭 " + ev.raison + ".");
      break;
    case "avertissement":
      bulle("info", ev.message);
      break;
    case "controle":
      $("nav-controle").textContent = ev.embryon ? "Embryon a la main" : "Tu as la main";
      $("nav-controle").classList.toggle("toi", !ev.embryon);
      break;
    case "ferme":
      $("nav-vide").textContent = "Navigateur fermé. Il se rouvrira à la prochaine recherche.";
      $("nav-vide").hidden = false;
      break;
  }
});

// ---------------------------------------------------------------- avatar
// La lumière qui flotte sur le bureau : ✨ la montre ou la range.
async function afficherBoutonAvatar(visible) {
  $("btn-avatar").classList.toggle("actif", visible);
  $("btn-avatar").title = visible
    ? "Ranger la lumière d'Embryon (elle ne regarde plus l'écran)"
    : "Montrer la lumière d'Embryon sur le bureau";
}
invoke("avatar_visible").then(afficherBoutonAvatar).catch(() => {});
$("btn-avatar").addEventListener("click", async () => {
  const visible = !$("btn-avatar").classList.contains("actif");
  afficherBoutonAvatar(await invoke("avatar_afficher", { visible }));
});
