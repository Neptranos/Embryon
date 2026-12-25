// Peau « lumière » : une boule de lumière dont on ne voit pas la source.
//
// Contrat d'une peau (voir ../LISEZMOI.md) :
//   EmbryonPeaux.<nom> = { creer(canvas) → { dessiner(etat, t, dt) } }
// `etat` vient du cerveau (Rust) : expression, regard {x, y}, eclat, echelle,
// chaleur (-1 froid … 1 chaud), envie, vitesse {x, y}, rayon (pixels CSS), et les
// réglages de sa lumière (automatiques ou choisis par Embryon elle-même, toujours
// bornés côté Rust) : couleur [r, v, b], couronne, rayons, nombre_rayons, finesse,
// vivacite, etincelles, pulsation. La forme ne change jamais.
//
// Dessin : un cœur blanc éblouissant qui se fond dans une couronne dorée serrée
// (décroissance rapide, comme l'éblouissement d'une vraie lumière), quelques rayons
// très fins et des étincelles proches. Rien de sombre ni de gris : sur un fond
// clair, c'est la couleur de la couronne qui la rend lisible, pas une ombre.
"use strict";

(function () {
  // Couleur de la couronne : froide (bleutée), neutre (or pâle), chaude (or).
  const FROID = [150, 196, 255];
  const NEUTRE = [255, 214, 150];
  const CHAUD = [255, 168, 72];
  const BLANC = [255, 255, 250];
  // Crème : le blanc qui commence à se colorer (évite un « trou » blanc sur fond blanc).
  const CREME = [255, 242, 214];

  function teinte(chaleur) {
    const c = Math.max(-1, Math.min(1, chaleur));
    const [a, b, k] = c < 0 ? [NEUTRE, FROID, -c] : [NEUTRE, CHAUD, c];
    return a.map((v, i) => Math.round(v + (b[i] - v) * k));
  }
  const rgba = (c, a) => `rgba(${c[0]},${c[1]},${c[2]},${Math.max(0, Math.min(1, a))})`;

  // Disque à dégradé radial (arrêts : [position 0-1, couleur, opacité]).
  function halo(ctx, x, y, rayon, arrets) {
    if (rayon <= 0) return;
    const g = ctx.createRadialGradient(x, y, 0, x, y, rayon);
    for (const [p, c, a] of arrets) g.addColorStop(p, rgba(c, a));
    ctx.fillStyle = g;
    ctx.beginPath();
    ctx.arc(x, y, rayon, 0, Math.PI * 2);
    ctx.fill();
  }

  // Rayon fin : un fuseau qui s'amincit et s'éteint vers sa pointe.
  function rai(ctx, x, y, angle, long, large, c, a, pointe = c) {
    const dx = Math.cos(angle), dy = Math.sin(angle);
    const g = ctx.createLinearGradient(x, y, x + dx * long, y + dy * long);
    g.addColorStop(0, rgba(c, a));
    g.addColorStop(0.35, rgba(pointe, a * 0.4));
    g.addColorStop(1, rgba(pointe, 0));
    ctx.fillStyle = g;
    ctx.beginPath();
    ctx.moveTo(x - dy * large, y + dx * large);
    ctx.lineTo(x + dx * long, y + dy * long);
    ctx.lineTo(x + dy * large, y - dx * large);
    ctx.closePath();
    ctx.fill();
  }

  function creer(canvas) {
    const ctx = canvas.getContext("2d");
    const etincelles = Array.from({ length: 20 }, () => nouvelle(Math.random()));
    function nouvelle(vie = 0) {
      return {
        angle: Math.random() * Math.PI * 2,
        distance: 0.75 + Math.random() * 0.75,
        vitesse: (Math.random() - 0.5) * 0.5,
        vie,
        duree: 2.5 + Math.random() * 4,
        taille: 0.5 + Math.random(),
      };
    }
    let rotation = Math.random() * Math.PI;
    // Ondes de voix : un anneau part à chaque syllabe appuyée.
    const ondes = [];
    let voixAvant = 0;
    let ecartOnde = 1;
    const decalage = { x: 0, y: 0 };

    function dessiner(e, t, dt) {
      const L = canvas.width, H = canvas.height, dpr = window.devicePixelRatio || 1;
      ctx.clearRect(0, 0, L, H);
      const cx = L / 2, cy = H / 2;
      // Rien ne touche le bord de la fenêtre (sinon une coupure nette se verrait).
      const bord = Math.min(L, H) * 0.46;

      // Respiration à peine visible ; un peu plus vive quand elle parle.
      const reg = (nom, defaut) => (typeof e[nom] === "number" ? e[nom] : defaut);
      const pulsation = reg("pulsation", 0.2);
      const vivacite = reg("vivacite", 1);
      // Pulsation lente (0,6 battement par seconde au plus) : l'éclat respire.
      const battement = Math.sin(t * Math.PI * 2 * 0.6);
      let souffle = 1 + 0.01 * Math.sin(t * (e.expression === "dort" ? 0.9 : 1.5)) + 0.012 * pulsation * battement;
      // Voix : la lumière bat au rythme du son réellement joué, comme des lèvres.
      // Plus ample quand elle parle fort, retenue quand elle est discrète.
      const voix = Math.max(0, Math.min(1, reg("voix", 0)));
      const force = Math.max(0, Math.min(1, reg("force", 0)));
      const ampleur = 0.35 + 0.65 * force;
      souffle += 0.035 * voix * ampleur;
      // Une onde seulement sur les syllabes appuyées, espacées, et à peine quand elle est discrète.
      ecartOnde += dt;
      if (voix > 0.75 && voixAvant <= 0.75 && ecartOnde > 0.45 && force > 0.3) {
        ondes.push({ age: 0, force: ampleur });
        ecartOnde = 0;
      }
      voixAvant = voix;
      const parle = e.expression === "parle";
      if (e.expression === "ecoute") souffle += 0.006 * Math.sin(t * 6);
      const r = e.rayon * dpr * e.echelle * souffle;
      // En parlant, la lumière s'abaisse entre les syllabes et monte sur chacune.
      const eclat = Math.max(0, Math.min(1,
        e.eclat * (1 + 0.22 * pulsation * battement) * (parle ? 0.78 + 0.22 * (1 - ampleur) : 1)
        + 0.38 * voix * ampleur));
      const c = Array.isArray(e.couleur) ? e.couleur : teinte(e.chaleur);

      // Le cœur penche (très peu) vers ce qu'elle regarde.
      const k = Math.min(1, dt * 4);
      decalage.x += (e.regard.x * r * 0.12 - decalage.x) * k;
      decalage.y += (e.regard.y * r * 0.12 - decalage.y) * k;
      const px = cx + decalage.x, py = cy + decalage.y;

      // 1. Couronne : serrée, décroissance rapide, colorée (lisible sur fond clair).
      // Même endormie, elle reste discernable sur un fond clair.
      const ec = 0.3 + 0.7 * eclat;
      const couronne = Math.min(bord, r * 1.55 * reg("couronne", 1));
      halo(ctx, cx, cy, couronne, [
        [0, c, 0.5 * ec],
        [0.22, c, 0.36 * ec],
        [0.45, c, 0.15 * ec],
        [0.7, c, 0.045 * ec],
        [1, c, 0],
      ]);

      ctx.globalCompositeOperation = "lighter";

      // 2. Rayons : une douzaine de fuseaux doux et lents (ceux que Jérémie a aimés),
      // plus longs vers ce qu'elle regarde, teintés de la couleur de la couronne.
      const vitesseRot = e.expression === "reflechit" ? 0.35 : e.expression === "curieuse" ? 0.2 : 0.06;
      rotation += dt * vitesseRot * vivacite;
      const regardA = Math.atan2(e.regard.y, e.regard.x);
      const regardL = Math.min(1, Math.hypot(e.regard.x, e.regard.y));
      const nb = Math.max(0, Math.min(24, Math.round(reg("nombre_rayons", 12))));
      const longueur = reg("rayons", 1);
      const finesse = Math.max(0.4, reg("finesse", 1));
      for (let i = 0; i < nb; i++) {
        const a = rotation + (i / nb) * Math.PI * 2 + 0.25 * Math.sin(t * 0.3 + i);
        const vers = Math.max(0, Math.cos(a - regardA)) * regardL;
        const long = Math.min(bord, r * longueur * (1.6 + 0.5 * Math.sin(t * 0.7 * vivacite + i * 1.7) + 0.7 * vers));
        if (long < r * 0.3) continue;
        const large = (0.09 + 0.03 * Math.sin(t + i)) / finesse;
        const g = ctx.createRadialGradient(px, py, r * 0.25, px, py, long);
        g.addColorStop(0, rgba(CREME, 0.2 * ec));
        g.addColorStop(0.45, rgba(c, 0.08 * ec));
        g.addColorStop(1, rgba(c, 0));
        ctx.fillStyle = g;
        ctx.beginPath();
        ctx.moveTo(px, py);
        ctx.arc(px, py, long, a - large, a + large);
        ctx.closePath();
        ctx.fill();
      }

      // 3. Faisceau quand elle montre quelque chose.
      if (e.expression === "montre" && regardL > 0.05) {
        rai(ctx, px, py, regardA, bord, r * 0.16, c, 0.55);
        rai(ctx, px, py, regardA, bord, r * 0.06, BLANC, 0.5);
      }

      // 4. Corps : blanc éblouissant qui se fond dans la couleur, sans bord net.
      halo(ctx, px, py, r * 0.8, [
        [0, BLANC, 0.9 * eclat + 0.1],
        [0.22, CREME, 0.7 * eclat],
        [0.5, c, 0.42 * eclat],
        [1, c, 0],
      ]);
      // 5. Cœur : minuscule, saturé de blanc (on n'y voit pas de source).
      halo(ctx, px, py, r * 0.26 * (1 + 0.55 * voix * ampleur), [
        [0, BLANC, 1],
        [0.35, BLANC, 0.6 * eclat + 0.3],
        [1, CREME, 0],
      ]);

      // 6. Écoute : anneaux fins qui viennent vers elle.
      if (e.expression === "ecoute") {
        for (let i = 0; i < 2; i++) {
          const p = 1 - ((t * 0.6 + i / 2) % 1);
          ctx.strokeStyle = rgba(c, 0.35 * (1 - p) * eclat);
          ctx.lineWidth = 1.2 * dpr;
          ctx.beginPath();
          ctx.arc(cx, cy, Math.min(bord, r * (0.8 + 0.8 * p)), 0, Math.PI * 2);
          ctx.stroke();
        }
      }

      // 6 bis. Ondes de voix : anneaux qui partent d'elle à chaque syllabe.
      for (let i = ondes.length - 1; i >= 0; i--) {
        const o = ondes[i];
        o.age += dt / 0.55;
        if (o.age >= 1) {
          ondes.splice(i, 1);
          continue;
        }
        ctx.strokeStyle = rgba(c, 0.28 * o.force * (1 - o.age) ** 2 * (0.4 + 0.6 * eclat));
        ctx.lineWidth = (0.8 + 0.8 * o.force) * dpr;
        ctx.beginPath();
        ctx.arc(px, py, Math.min(bord, r * (0.6 + 0.9 * o.age)), 0, Math.PI * 2);
        ctx.stroke();
      }

      // 6 ter. Réflexion : deux points vifs tournent autour d'elle, rapprochés.
      if (e.expression === "reflechit") {
        for (let i = 0; i < 2; i++) {
          const a = t * 2.4 * Math.max(0.5, vivacite * 0.6) + i * Math.PI;
          const d = Math.min(bord * 0.9, r * (0.95 + 0.08 * Math.sin(t * 3 + i)));
          halo(ctx, px + Math.cos(a) * d, py + Math.sin(a) * d * 0.55, r * 0.09, [
            [0, BLANC, 0.9],
            [0.4, c, 0.45],
            [1, c, 0],
          ]);
        }
      }

      // 7. Étincelles proches, plus nombreuses quand elle est curieuse ou parle.
      const part = Math.max(0, Math.min(1, reg("etincelles", Math.min(1, 0.3 + 0.5 * eclat + 0.4 * e.envie) * 0.6)));
      const actives = Math.round(etincelles.length * part);
      const tourne = e.expression === "reflechit" ? 1.1 : e.expression === "curieuse" ? 0.7 : 0.2;
      for (let i = 0; i < actives; i++) {
        const q = etincelles[i];
        q.vie += dt / q.duree;
        if (q.vie >= 1) Object.assign(q, nouvelle());
        q.angle += dt * (q.vitesse + tourne * 0.5) * vivacite;
        const d = Math.min(bord * 0.95, r * q.distance * (e.expression === "reflechit" ? 0.75 : 1));
        const x = cx + Math.cos(q.angle) * d - e.vitesse.x * 0.015 * dpr;
        const y = cy + Math.sin(q.angle) * d - e.vitesse.y * 0.015 * dpr;
        const a = Math.sin(q.vie * Math.PI) * 0.9 * eclat;
        halo(ctx, x, y, q.taille * dpr * 2.2, [
          [0, BLANC, a],
          [0.4, c, a * 0.5],
          [1, c, 0],
        ]);
      }
      ctx.globalCompositeOperation = "source-over";
    }
    return { dessiner };
  }

  window.EmbryonPeaux = window.EmbryonPeaux || {};
  window.EmbryonPeaux.lumiere = { creer };
})();
