# Avancement d'Embryon

Où en est le projet et quoi faire ensuite. À tenir **court** : ce qui est fini part dans
[HISTORIQUE.md](HISTORIQUE.md), les chiffres de la carte dans [MESURES.md](MESURES.md), les pièges dans
[TECHNIQUE.md](TECHNIQUE.md). Mis à jour le 30/12/2026.

## Dans `main`

Phases 1 à 6 : discussion, mémoire chiffrée, voix, perception, navigateur intégré, bac à sable, images et vidéos,
apprentissage de nuit, avatar. S'y ajoutent les corrections de l'audit du 25/12 (PR 7 et 12), l'apprentissage
renforcé (PR 6), la voix « Estelle » (PR 9) et les tests exigeants (PR 8, `EPREUVES.cmd`), l'état d'esprit et le cœur au choix (PR 15), et la
deuxième version réunie (PR 23) : tâches plus rapides, écran en direct, main dans Windows, avatar autonome, apprendre
tout sujet, conscience et habitudes, images dans les réponses, voix Phonon, tests longs.
La troisième version réunie (PR 28, 30/12) y ajoute la naissance, le langage sonore, l'écoute de ce qui l'entoure, la
mémoire corrigée et le tour complet (place sur la carte, sécurité, premier mot) ; sa journée d'essai sur le PC a donné 25
points sur 26. Le reste est souvent **à essayer sur le PC** avec le vrai modèle.

## En cours

| Branche `claude/project-thread-…` | Sujet | État |
|---|---|---|
| `lytwp4` (PR 29) | page piégée résumée, sauvegardes à la fermeture et pendant l'éveil, attention plus rapide sur la carte, éveil qui finit seul, sons gardés après un résumé ; éteints : réflexion qu'elle décide seule, une note par échange | attention, éveil et mémoire du lendemain essayés sur la carte ; restent les contrôles, les sons après un résumé et une journée complète sur le PC. Ralentir et prévenir à 100 °C : écrit, à essayer sur la carte. Ensuite : garder l'assistant branché |

## Prochaines étapes, dans l'ordre voulu par Jérémie (26/12)

1. Fusion des branches : faite (PR 28).
2. **Essai au casque avec lui, vendredi 1er janvier** : couper la parole, veille, délai avant le premier mot, intervention, fermeture par
   la croix, création d'image.
3. **Choix du modèle** : fait le 26/12, Gemma 4 reste ; un autre modèle viendra dans une mise à jour.
4. **Tests longs** : `EPREUVES.cmd pieges`, puis `journee`, `endurance --heures 1`, `examen --rapide --heures 1`
   (à relancer jusqu'au bout).
5. **Naissance**, déclenchée seulement avec lui.

## À vérifier sur le PC

- Lancement par `EMBRYON.cmd`, mode portable, rien d'écrit hors de `L:\Embryon`.
- 32K sans aucune couche d'experts en RAM (ProtonVPN fermé), vraie naissance menée à son terme, voix avec un vrai micro.
- Taille choisie par `n_ctx = 0`, seuils de `taille_auto` (trop hauts le 25/12) et de `couches_en_ram`, Brave ouvert puis fermé.
- Qualité de la réflexion et des résumés avec le vrai modèle ; première image avec 32K ; longue conversation.
- PDF, page isolée, vidéo créée par Embryon, deuxième copie des sauvegardes.
- Embryon avec le vrai Qwen4, puis avec Gemma et le nouveau moteur : vitesse, RAM libre, image, outils.
- Avatar : le glisser sur l'autre écran, lui faire montrer quelque chose sur chacun ; une fenêtre privée noircie dans une
  capture ; `[avatar] ville` à remplir dans la configuration locale.
- Une nuit complète d'apprentissage ; installation du runner GPU (`RUNNER-GPU.cmd`).

## Reste à faire ensuite

- Quantification sur mesure et élagage des experts internes du cœur.
- Problèmes à entrée standard en Rust et dans les langages appris ; mesure des modèles candidats.
- Pixel 8a (phase 7), plus tard.
- Décensurage, tout à la fin : [sans-censure/PLAN.md](sans-censure/PLAN.md). D'ici là, ne rien télécharger ni comparer.
