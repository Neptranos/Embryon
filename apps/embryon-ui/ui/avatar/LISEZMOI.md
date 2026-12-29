# Avatar d'Embryon : les peaux

L'apparence de l'avatar est une **peau** : un seul fichier JavaScript dans
`peaux/<nom>/peau.js`, choisi par `peau = "<nom>"` dans la section `[avatar]` de
`embryon.toml`. Le comportement (où aller, quand regarder l'écran, quoi montrer)
ne dépend pas de la peau : il vient de la bibliothèque Rust `embryon-avatar`.

## Contrat

```js
window.EmbryonPeaux = window.EmbryonPeaux || {};
window.EmbryonPeaux.<nom> = {
  creer(canvas) {          // canvas transparent qui remplit la fenêtre de l'avatar
    return {
      dessiner(etat, t, dt) { /* ~60 fois par seconde */ },
    };
  },
};
```

`etat` :

| champ | sens |
|---|---|
| `expression` | `dort`, `repos`, `curieuse`, `regarde`, `ecoute`, `reflechit`, `parle`, `montre` |
| `regard` | `{x, y}`, direction de ce qu'elle regarde (longueur 0 à 1 ; 0 = droit devant, vers Jérémie) |
| `eclat` | 0 à 1 |
| `echelle` | taille relative, 0,94 à 1,06 (la forme ne change pas) |
| `chaleur` | couleur, -1 (froid, bleuté) à 1 (or chaud) |
| `envie` | curiosité éveillée, 0 à 1 |
| `vitesse` | `{x, y}` en pixels par seconde |
| `rayon` | rayon de la partie cliquable, en pixels CSS |
| `couleur` | `[r, v, b]` de la couronne |
| `couronne` | taille de la couronne (1 = départ, 0,7 à 1,8) |
| `rayons` | longueur des rayons (1 = départ, 0 à 1,6) |
| `nombre_rayons` | 0 à 24 (12 au départ) |
| `finesse` | finesse des rayons (1 = départ, 0,4 à 2,5) |
| `vivacite` | vitesse de rotation (1 = départ, 0,2 à 3,5) |
| `etincelles` | 0 à 1 |
| `pulsation` | pulsation lente de l'éclat, 0 à 1 (0,6 battement par seconde) |
| `voix` | battement de sa voix, syllabe par syllabe, 0 à 1 (le son réellement joué ; 0 en silence) |
| `ondes` | compteur : une onde part de la lumière quand il change (gestes) |
| `force` | force de sa voix sur ~1,5 s, 0 (discrète) à 1 (forte) |

Ces réglages viennent du cerveau (Rust) : automatiques (humeur, effort, heure) ou
choisis par Embryon elle-même avec l'outil `changer_apparence`, toujours ramenés
dans le cadre (`crates/embryon-avatar/src/apparence.rs`).

**Règle de toute peau (Jérémie, 26/12)** : Embryon est libre de régler toute son
apparence en temps réel et d'apprendre à le faire (couleurs, rayons, cœur, ondulations,
rythme, transparence, douceur, ovale…) ; nos valeurs ne sont qu'un point de départ. Elle
garde seulement une forme cohérente et reconnaissable (aujourd'hui une lumière ronde),
qui pourra évoluer d'elle-même avec le temps. Une peau lit ses réglages libres dans
`etat.libre` (absents : ses propres valeurs de départ) et ne dessine jamais jusqu'au
bord de sa fenêtre.

Pour ajouter une peau : créer le dossier, ajouter une ligne
`<script src="peaux/<nom>/peau.js"></script>` dans `avatar.html`, puis choisir
`peau = "<nom>"`. Une peau inconnue retombe sur `lumiere`.

Sur le Pixel (phase 7), la même peau sera dessinée dans une vue Web superposée
aux autres applications ; le contrat ne change pas.
