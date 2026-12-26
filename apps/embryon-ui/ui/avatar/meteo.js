// Météo qui joue sur l'humeur d'Embryon : environ une fois par heure, le moteur web
// de cette fenêtre lit Open-Meteo (libre, sans compte ni clé) pour la ville réglée
// dans [avatar] ville. Seul le nom de la ville (puis ses coordonnées) sort du PC.
// Ville vide : aucune requête. La politique de sécurité de l'app n'autorise que
// ces deux adresses.
"use strict";

(() => {
  const { invoke } = window.__TAURI__.core;
  const HEURE = 60 * 60 * 1000;
  let lieu = null; // { ville, latitude, longitude }

  async function json(url) {
    const r = await fetch(url, { cache: "no-store", credentials: "omit", referrerPolicy: "no-referrer" });
    if (!r.ok) throw new Error(`HTTP ${r.status}`);
    return r.json();
  }

  async function situer(ville) {
    if (lieu && lieu.ville === ville) return lieu;
    const q = new URLSearchParams({ name: ville, count: "1", language: "fr", format: "json" });
    const g = await json(`https://geocoding-api.open-meteo.com/v1/search?${q}`);
    const p = g.results && g.results[0];
    if (!p) throw new Error(`ville « ${ville} » introuvable`);
    lieu = { ville, latitude: p.latitude, longitude: p.longitude };
    return lieu;
  }

  async function relever() {
    let ville = null;
    try {
      ville = await invoke("avatar_lieu");
    } catch (_) {
      return;
    }
    if (!ville) return; // pas de ville : pas de météo, aucune requête
    try {
      const l = await situer(ville);
      const q = new URLSearchParams({
        latitude: l.latitude.toFixed(2),
        longitude: l.longitude.toFixed(2),
        current: "temperature_2m,weather_code,cloud_cover,wind_speed_10m,is_day",
        timezone: "auto",
      });
      const m = await json(`https://api.open-meteo.com/v1/forecast?${q}`);
      const c = m.current || {};
      await invoke("avatar_meteo", {
        meteo: {
          code: Number(c.weather_code) || 0,
          temperature: Number(c.temperature_2m) || 0,
          nuages: Number(c.cloud_cover) || 0,
          vent: Number(c.wind_speed_10m) || 0,
          jour: c.is_day !== 0,
        },
      });
    } catch (e) {
      console.warn("météo :", e);
    }
  }

  // Un peu après le démarrage, puis toutes les heures (avec un léger décalage).
  setTimeout(relever, 20000);
  setInterval(relever, HEURE + Math.round(Math.random() * 5 * 60 * 1000));
})();
