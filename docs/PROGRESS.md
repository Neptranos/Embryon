# Avancement d'Embryon

Où en est le projet et quoi faire ensuite. À tenir **court** : ce qui est fini part dans
[HISTORIQUE.md](HISTORIQUE.md), les chiffres de la carte dans [MESURES.md](MESURES.md), les pièges dans
[TECHNIQUE.md](TECHNIQUE.md). Mis à jour le 29/12/2026.

## Dans `main`

Phases 1 à 6 : discussion, mémoire chiffrée, voix, perception, navigateur intégré, bac à sable, images et vidéos,
apprentissage de nuit, avatar. S'y ajoutent les corrections de l'audit du 25/12 (PR 7 et 12), l'apprentissage
renforcé (PR 6), la voix « Estelle » (PR 9) et les tests exigeants (PR 8, `EPREUVES.cmd`), l'état d'esprit et le cœur au choix (PR 15). Presque tout reste **à essayer sur le PC** avec le vrai modèle.

## En cours

| Branche `claude/project-thread-…` | Sujet | État |
|---|---|---|
| `lytwp4` | deuxième version réunie : tâches avec outils plus rapides, petit modèle d'écriture, réponse vide, place sur la carte, avatar autonome (`52s7mx`), prononciation (PR 18), navigateur et écran en direct (PR 19), agir dans les applications (`9skflb`), apprendre tout sujet, conscience de son environnement et habitudes (PR 16), images dans les réponses (PR 20), voix Phonon, tests longs (PR 22) | essayé sur de petits modèles ; rien d'essayé sur la carte |
| `t7z5f8` (PR 10) | naissance ([NAISSANCE.md](NAISSANCE.md)) : une intelligence neuve qui se découvre | lue en entier avec Gemma 4 E4B ; à accepter par Jérémie, puis à essayer avec le vrai cœur |

## Prochaines étapes, dans l'ordre voulu par Jérémie (26/12)

1. Fusion des branches ci-dessus (le rangement est fait).
2. **Essai au casque avec lui** : couper la parole, veille, délai avant le premier mot, intervention, fermeture par
   la croix, création d'image.
3. **Choix du modèle** : fait le 26/12, Gemma 4 reste ; un autre modèle viendra dans une mise à jour.
4. **Tests longs** : `EPREUVES.cmd pieges`, puis `journee`, `endurance --heures 1`, `examen --rapide --heures 1`
   (à relancer jusqu'au bout).
5. **Naissance**, déclenchée seulement avec lui.

## À vérifier sur le PC

- Lancement par `EMBRYON.cmd`, mode portable, rien d'écrit hors de `L:\Embryon`.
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
