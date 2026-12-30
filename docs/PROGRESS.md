# Avancement d'Embryon

Où en est le projet et quoi faire ensuite. À tenir **court** : ce qui est fini part dans
[HISTORIQUE.md](HISTORIQUE.md), les chiffres de la carte dans [MESURES.md](MESURES.md), les pièges dans
[TECHNIQUE.md](TECHNIQUE.md). Mis à jour le 29/12/2026.

## Dans `main`

Phases 1 à 6 : discussion, mémoire chiffrée, voix, perception, navigateur intégré, bac à sable, images et vidéos,
apprentissage de nuit, avatar. S'y ajoutent les corrections de l'audit du 25/12 (PR 7 et 12), l'apprentissage
renforcé (PR 6), la voix « Estelle » (PR 9) et les tests exigeants (PR 8, `EPREUVES.cmd`), l'état d'esprit et le cœur au choix (PR 15), et la
deuxième version réunie (PR 23) : tâches plus rapides, écran en direct, main dans Windows, avatar autonome, apprendre
tout sujet, conscience et habitudes, images dans les réponses, voix Phonon, tests longs. Presque tout reste **à essayer sur le PC** avec le vrai modèle.

## En cours

| Branche `claude/project-thread-…` | Sujet | État |
|---|---|---|
| `lytwp4` | tour complet avant l'essai au casque : place sur la carte qui s'adapte dans les deux sens, page piégée et souvenirs, mode portable sans `EMBRYON.cmd`, langage sonore branché | testé sur Linux ; à mesurer sur le PC |
| `rmrbxw` (PR 25, dans `lytwp4`) | langage sonore : elle invente ses sons (`exprimer_son`), les range dans un carnet et les fait évoluer selon ses réactions ; `[voix] expression = "parole"` remet la voix | gestes valides écrits par un petit Gemma ; pas encore entendu |
| `t7z5f8` (PR 10) | naissance ([NAISSANCE.md](NAISSANCE.md)) : une intelligence neuve qui se découvre | lue en entier avec Gemma 4 E4B ; à accepter par Jérémie, puis à essayer avec le vrai cœur |
| `claude/ecoute-ambiante-…` | écoute de ce qui l'entoure, micro allumé : fond appris, sons nouveaux ou bizarres retenus par empreinte, voix comptées, sons du PC écartés | compilé et testé sous Linux sur des sons de synthèse ; pas essayé sur le PC |
| `vbtash` | défauts trouvés par les tests longs : faits corrigés, jours de la semaine, réflexion coupée en plein mot, réponses qui tournent en rond | faits corrigés justes sur le PC le 29/12 ; `EPREUVES.cmd reflexion` à lancer ; à accepter par Jérémie |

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
