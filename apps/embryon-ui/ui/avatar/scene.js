// Scène : fenêtre transparente sur tout l'écran, que les clics traversent.
// Elle n'apparaît que pour éclairer ce qu'Embryon montre (halo + faisceau doux)
// et pour afficher ses bulles, près de la lumière.
"use strict";

const { listen } = window.__TAURI__.event;
const toile = document.getElementById("toile");
const ctx = toile.getContext("2d");
const bulle = document.getElementById("bulle");
let scene = null;
let anime = false;

function ajuster() {
  const dpr = window.devicePixelRatio || 1;
  toile.width = Math.round(innerWidth * dpr);
  toile.height = Math.round(innerHeight * dpr);
}
addEventListener("resize", ajuster);
ajuster();

// Coordonnées reçues en pixels CSS, relatives à cette fenêtre.
listen("scene", ({ payload }) => {
  scene = payload;
  if (scene.bulle) {
    bulle.textContent = scene.bulle;
    const l = bulle.offsetWidth, h = bulle.offsetHeight;
    // À côté de la lumière, du côté où il y a de la place.
    let x = scene.centre.x - l - scene.rayon * 1.4;
    if (x < 8) x = scene.centre.x + scene.rayon * 1.4;
    let y = Math.max(8, Math.min(innerHeight - h - 8, scene.centre.y - h / 2));
    bulle.style.left = `${x}px`;
    bulle.style.top = `${y}px`;
    bulle.classList.add("visible");
  } else {
    bulle.classList.remove("visible");
  }
  // Rien à éclairer : aucune image à calculer sur tout l'écran.
  if (!anime && scene.cible) { anime = true; requestAnimationFrame(image); }
});

function image(t) {
  t /= 1000;
  const dpr = window.devicePixelRatio || 1;
  ctx.clearRect(0, 0, toile.width, toile.height);
  if (scene && scene.cible) {
    const z = scene.cible;
    const cx = (z.x + z.l / 2) * dpr, cy = (z.y + z.h / 2) * dpr;
    const r = (Math.max(z.l, z.h) / 2 + 24) * dpr * (1 + 0.04 * Math.sin(t * 3));
    ctx.globalCompositeOperation = "lighter";
    // Halo sur la cible.
    const g = ctx.createRadialGradient(cx, cy, r * 0.4, cx, cy, r * 1.3);
    g.addColorStop(0, "rgba(255,240,200,0.0)");
    g.addColorStop(0.7, "rgba(255,236,190,0.28)");
    g.addColorStop(1, "rgba(255,236,190,0)");
    ctx.fillStyle = g;
    ctx.beginPath();
    ctx.arc(cx, cy, r * 1.3, 0, Math.PI * 2);
    ctx.fill();
    // Faisceau depuis la lumière.
    const ox = scene.centre.x * dpr, oy = scene.centre.y * dpr;
    const fa = ctx.createLinearGradient(ox, oy, cx, cy);
    fa.addColorStop(0, "rgba(255,246,222,0.35)");
    fa.addColorStop(1, "rgba(255,236,190,0.08)");
    ctx.strokeStyle = fa;
    ctx.lineCap = "round";
    ctx.lineWidth = 10 * dpr;
    ctx.beginPath();
    ctx.moveTo(ox, oy);
    ctx.lineTo(cx, cy);
    ctx.stroke();
    ctx.globalCompositeOperation = "source-over";
  }
  anime = !!(scene && scene.cible);
  if (anime) requestAnimationFrame(image);
}
