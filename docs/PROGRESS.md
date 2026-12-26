# Avancement d'Embryon

Où en est le projet et quoi faire ensuite. À tenir **court** : ce qui est fini part dans
[HISTORIQUE.md](HISTORIQUE.md), les chiffres de la carte dans [MESURES.md](MESURES.md), les pièges dans
[TECHNIQUE.md](TECHNIQUE.md). Mis à jour le 26/12/2026.

## Dans `main`

Phases 1 à 6 : discussion, mémoire chiffrée, voix, perception, navigateur intégré, bac à sable, images et vidéos,
apprentissage de nuit, avatar. S'y ajoutent les corrections de l'audit du 25/12 (PR 7 et 12), l'apprentissage
renforcé (PR 6), la voix « Estelle » (PR 9) et les tests exigeants (PR 8, `EPREUVES.cmd`). Presque tout reste **à essayer sur le PC** avec le vrai modèle.

## En cours

| Branche `claude/project-thread-…` | Sujet | État |
|---|---|---|
| `lytwp4` (PR réunie) | état d'esprit et initiatives (PR 13), cœur au choix Gemma 4 ou Qwen4 et moteur llama.cpp récent (PR 11), avatar libre (`52s7mx`), plusieurs écrans, fenêtres privées noircies | tests automatiques en cours ; à accepter par Jérémie ; rien d'essayé sur la carte |
| `navigateur-ecran-…` (sur `lytwp4`) | retours de l'essai du 26/12 : navigateur qui bloquait (onglet caché, pages anti-robot), écran en direct, accord pour l'écran donné une fois | navigateur essayé sur le PC (5/5) ; écran en direct compilé, pas encore essayé sur le PC |
| `9skflb` | agir dans les applications du PC, même cachées (`embryon-bureau`) | essai sur un vrai Windows en CI ; rien d'essayé sur le PC (Tidal, Claude) |
| `vbtash` | épreuves sur photos, documents et vidéos | prêtes, PR à ouvrir |
| `t7z5f8` (PR 10) | naissance | vient après la PR réunie, par-dessus |

## Prochaines étapes, dans l'ordre voulu par Jérémie (26/12)

1. Fusion des branches ci-dessus (le rangement est fait).
2. **Essai au casque avec lui** : couper la parole, veille, délai avant le premier mot, intervention, fermeture par
   la croix, création d'image.
3. **Choix du modèle** d'après le duel sur sa carte (`EPREUVES.cmd duel`).
4. **Tests longs** : journée complète, endurance (`EPREUVES.cmd tout --endurance 2`).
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
