// Peau « lumière » : une boule de lumière dont on ne voit pas la source.
//
// Contrat d'une peau (voir ../LISEZMOI.md) :
//   EmbryonPeaux.<nom> = { creer(canvas) → { dessiner(etat, t, dt) } }
// `etat` vient du cerveau (Rust) : expression, regard {x, y}, eclat, echelle,
// chaleur (-1 froid … 1 chaud), envie, vitesse {x, y}, rayon (pixels CSS).
// La forme ne change jamais : seuls la taille, l'éclat et la couleur bougent, très peu.
"use strict";

(function () {
  // Couleurs : lumière froide (blanc bleuté), neutre (blanc doré), chaude (or).
  const FROID = [196, 222, 255];
  const NEUTRE = [255, 246, 222];
  const CHAUD = [255, 206, 128];

  function teinte(chaleur) {
    const c = Math.max(-1, Math.min(1, chaleur));
    const [a, b, k] = c < 0 ? [NEUTRE, FROID, -c] : [NEUTRE, CHAUD, c];
    return a.map((v, i) => Math.round(v + (b[i] - v) * k));
  }
  const rgba = (c, a) => `rgba(${c[0]},${c[1]},${c[2]},${Math.max(0, Math.min(1, a))})`;

  function creer(canvas) {
    const ctx = canvas.getContext("2d");
    // Poussières de lumière qui gravitent et s'éteignent.
    const poussieres = Array.from({ length: 26 }, () => nouvelle());
    function nouvelle() {
      return {
        angle: Math.random() * Math.PI * 2,
        distance: 0.5 + Math.random() * 1.1,
        vitesse: (Math.random() - 0.5) * 0.6,
        vie: Math.random(),
        duree: 3 + Math.random() * 5,
        taille: 0.6 + Math.random() * 1.6,
      };
    }
    let rotation = 0;
    let decalage = { x: 0, y: 0 };

    function dessiner(e, t, dt) {
      const L = canvas.width, H = canvas.height, dpr = window.devicePixelRatio || 1;
      ctx.clearRect(0, 0, L, H);
      const cx = L / 2, cy = H / 2;
      // Rien ne doit toucher le bord de la fenêtre (sinon une coupure nette se verrait).
      const bord = Math.min(L, H) * 0.48;

      // Respiration très douce, plus vive quand elle parle.
      let souffle = 1 + 0.012 * Math.sin(t * (e.expression === "dort" ? 1.0 : 1.6));
      if (e.expression === "parle") souffle += 0.018 * Math.sin(t * 17) * Math.sin(t * 5.3);
      if (e.expression === "ecoute") souffle += 0.008 * Math.sin(t * 6);
      const r = e.rayon * dpr * e.echelle * souffle;
      const eclat = e.eclat;
      const c = teinte(e.chaleur);
      const blanc = [255, 255, 252];

      // Le cœur penche (très peu) vers ce qu'elle regarde.
      const cible = { x: e.regard.x * r * 0.22, y: e.regard.y * r * 0.22 };
      const k = Math.min(1, dt * 4);
      decalage.x += (cible.x - decalage.x) * k;
      decalage.y += (cible.y - decalage.y) * k;
      const px = cx + decalage.x, py = cy + decalage.y;

      // Contre-jour : un voile sombre à peine visible, qui ne se remarque que sur un
      // fond clair (fenêtre blanche) et y rend la lumière lisible.
      let v = ctx.createRadialGradient(cx, cy, r * 0.5, cx, cy, Math.min(bord, r * 2.2));
      v.addColorStop(0, "rgba(40,48,80,0.09)");
      v.addColorStop(0.55, "rgba(40,48,80,0.035)");
      v.addColorStop(1, "rgba(40,48,80,0)");
      ctx.fillStyle = v;
      ctx.fillRect(0, 0, L, H);
      ctx.globalCompositeOperation = "lighter";

      // Halo lointain : la lumière qui baigne autour.
      let g = ctx.createRadialGradient(px, py, 0, cx, cy, Math.min(bord, r * 2.6));
      g.addColorStop(0, rgba(c, 0.34 * eclat));
      g.addColorStop(0.35, rgba(c, 0.12 * eclat));
      g.addColorStop(1, rgba(c, 0));
      ctx.fillStyle = g;
      ctx.fillRect(0, 0, L, H);

      // Rayons : lents, presque invisibles, plus longs vers le regard.
      rotation += dt * (e.expression === "reflechit" ? 0.35 : e.expression === "curieuse" ? 0.2 : 0.06);
      const nb = 12;
      for (let i = 0; i < nb; i++) {
        const a = rotation + (i / nb) * Math.PI * 2 + 0.25 * Math.sin(t * 0.3 + i);
        const vers = Math.max(0, Math.cos(a - Math.atan2(e.regard.y, e.regard.x))) * Math.hypot(e.regard.x, e.regard.y);
        const long = Math.min(bord, r * (1.6 + 0.5 * Math.sin(t * 0.7 + i * 1.7) + 0.9 * vers));
        const large = 0.09 + 0.03 * Math.sin(t + i);
        const gr = ctx.createRadialGradient(px, py, r * 0.3, px, py, long);
        gr.addColorStop(0, rgba(c, 0.10 * eclat));
        gr.addColorStop(1, rgba(c, 0));
        ctx.fillStyle = gr;
        ctx.beginPath();
        ctx.moveTo(px, py);
        ctx.arc(px, py, long, a - large, a + large);
        ctx.closePath();
        ctx.fill();
      }

      // Faisceau quand elle montre quelque chose.
      if (e.expression === "montre" && (e.regard.x || e.regard.y)) {
        const a = Math.atan2(e.regard.y, e.regard.x);
        const long = bord;
        const gr = ctx.createRadialGradient(px, py, r * 0.5, px, py, long);
        gr.addColorStop(0, rgba(c, 0.45));
        gr.addColorStop(1, rgba(c, 0));
        ctx.fillStyle = gr;
        ctx.beginPath();
        ctx.moveTo(px, py);
        ctx.arc(px, py, long, a - 0.06, a + 0.06);
        ctx.closePath();
        ctx.fill();
      }

      // Corps lumineux : couches fondues, sans bord net (on ne voit pas la source).
      g = ctx.createRadialGradient(px, py, 0, cx, cy, r * 1.25);
      g.addColorStop(0, rgba(blanc, 0.95 * eclat + 0.05));
      g.addColorStop(0.18, rgba(blanc, 0.75 * eclat));
      g.addColorStop(0.45, rgba(c, 0.42 * eclat));
      g.addColorStop(0.8, rgba(c, 0.1 * eclat));
      g.addColorStop(1, rgba(c, 0));
      ctx.fillStyle = g;
      ctx.beginPath();
      ctx.arc(cx, cy, r * 1.25, 0, Math.PI * 2);
      ctx.fill();

      // Cœur éblouissant, minuscule et flou.
      g = ctx.createRadialGradient(px, py, 0, px, py, r * 0.35);
      g.addColorStop(0, rgba(blanc, 0.9 * eclat));
      g.addColorStop(1, rgba(blanc, 0));
      ctx.fillStyle = g;
      ctx.beginPath();
      ctx.arc(px, py, r * 0.35, 0, Math.PI * 2);
      ctx.fill();

      // Écoute : anneaux qui viennent vers elle.
      if (e.expression === "ecoute") {
        for (let i = 0; i < 2; i++) {
          const p = 1 - ((t * 0.6 + i / 2) % 1);
          ctx.strokeStyle = rgba(c, 0.18 * (1 - p) * eclat);
          ctx.lineWidth = 1.5 * dpr;
          ctx.beginPath();
          ctx.arc(cx, cy, r * (0.9 + 1.2 * p), 0, Math.PI * 2);
          ctx.stroke();
        }
      }

      // Poussières : plus nombreuses et plus vives quand elle est curieuse.
      const actives = Math.round(poussieres.length * (0.35 + 0.65 * Math.min(1, eclat + e.envie * 0.5)));
      const tourne = e.expression === "reflechit" ? 1.2 : e.expression === "curieuse" ? 0.8 : 0.25;
      for (let i = 0; i < actives; i++) {
        const q = poussieres[i];
        q.vie += dt / q.duree;
        if (q.vie >= 1) Object.assign(q, nouvelle(), { vie: 0 });
        q.angle += dt * (q.vitesse + tourne * 0.5);
        const d = r * q.distance * (e.expression === "reflechit" ? 1.15 : 1);
        const x = cx + Math.cos(q.angle) * d - e.vitesse.x * 0.02;
        const y = cy + Math.sin(q.angle) * d * 0.9 - e.vitesse.y * 0.02;
        const a = Math.sin(q.vie * Math.PI) * 0.7 * eclat;
        const s = q.taille * dpr * 2.2;
        const gp = ctx.createRadialGradient(x, y, 0, x, y, s);
        gp.addColorStop(0, rgba(blanc, a));
        gp.addColorStop(1, rgba(c, 0));
        ctx.fillStyle = gp;
        ctx.fillRect(x - s, y - s, s * 2, s * 2);
      }
      ctx.globalCompositeOperation = "source-over";
    }
    return { dessiner };
  }

  window.EmbryonPeaux = window.EmbryonPeaux || {};
  window.EmbryonPeaux.lumiere = { creer };
})();
