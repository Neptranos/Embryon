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

Pour ajouter une peau : créer le dossier, ajouter une ligne
`<script src="peaux/<nom>/peau.js"></script>` dans `avatar.html`, puis choisir
`peau = "<nom>"`. Une peau inconnue retombe sur `lumiere`.

Sur le Pixel (phase 7), la même peau sera dessinée dans une vue Web superposée
aux autres applications ; le contrat ne change pas.
