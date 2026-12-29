// Fenêtre de l'avatar : dessine l'état envoyé par le cerveau (Rust, ~30 fois par
// seconde) avec la peau choisie, et transmet les gestes de Jérémie :
// cliquer = ouvrir la fenêtre d'Embryon ; glisser = la déplacer.
"use strict";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const toile = document.getElementById("toile");
let peau = null;
let etat = {
  expression: "repos", regard: { x: 0, y: 0 }, eclat: 0.6, echelle: 1, chaleur: 0,
  envie: 0, vitesse: { x: 0, y: 0 }, rayon: 44,
};

function choisirPeau(nom) {
  const p = (window.EmbryonPeaux || {})[nom] || window.EmbryonPeaux.lumiere;
  peau = p.creer(toile);
}

function ajuster() {
  const dpr = window.devicePixelRatio || 1;
  toile.width = Math.round(innerWidth * dpr);
  toile.height = Math.round(innerHeight * dpr);
}
addEventListener("resize", ajuster);
ajuster();

listen("avatar", ({ payload }) => {
  if (payload.peau && !peau) choisirPeau(payload.peau);
  etat = payload;
});

// 30 images par seconde suffisent à une lumière douce, et coûtent moitié moins
// (fenêtre de 550 × 550 px réels à l'échelle 250 % de Windows).
const INTERVALLE = 1000 / 30;
let avant = performance.now();
function image(maintenant) {
  requestAnimationFrame(image);
  if (maintenant - avant < INTERVALLE - 2) return;
  const dt = Math.min(0.1, (maintenant - avant) / 1000);
  avant = maintenant;
  if (!peau) choisirPeau("lumiere");
  peau.dessiner(etat, maintenant / 1000, dt);
}
requestAnimationFrame(image);

// Gestes : un clic ouvre la fenêtre d'Embryon, un glisser la déplace.
let appui = null;
toile.addEventListener("pointerdown", (e) => {
  if (e.button !== 0) return;
  toile.setPointerCapture(e.pointerId);
  appui = { x: e.screenX, y: e.screenY, glisse: false };
});
toile.addEventListener("pointermove", (e) => {
  if (!appui || appui.glisse) return;
  if (Math.hypot(e.screenX - appui.x, e.screenY - appui.y) > 4) {
    appui.glisse = true;
    toile.classList.add("tenue");
    invoke("avatar_saisir");
  }
});
toile.addEventListener("pointerup", () => {
  if (!appui) return;
  if (appui.glisse) invoke("avatar_lacher");
  else invoke("avatar_clic");
  toile.classList.remove("tenue");
  appui = null;
});
toile.addEventListener("contextmenu", (e) => e.preventDefault());
