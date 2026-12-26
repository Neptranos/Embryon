# Avancement d'Embryon

Où en est le projet et quoi faire ensuite. À tenir **court** : ce qui est fini part dans
[HISTORIQUE.md](HISTORIQUE.md), les chiffres de la carte dans [MESURES.md](MESURES.md), les pièges dans
[TECHNIQUE.md](TECHNIQUE.md). Mis à jour le 26/12/2026.

## Dans `main`

Phases 1 à 6 : discussion, mémoire chiffrée, voix, perception, navigateur intégré, bac à sable, images et vidéos,
apprentissage de nuit, avatar. S'y ajoutent les corrections de l'audit du 25/12 (PR 7 et 12), l'apprentissage
renforcé (PR 6) et la voix « Estelle » (PR 9). Presque tout reste **à essayer sur le PC** avec le vrai modèle.

## En cours

| Branche `claude/project-thread-…` | Sujet | État |
|---|---|---|
| `cwl5c5` (PR 13) puis `lytwp4` | état d'esprit, initiatives, limites choisies par elle ; branchement dans l'agent | PR 13 acceptée par Jérémie ; `lytwp4` contient la PR 13, PR à ouvrir |
| `vbtash` (PR 8) | tests exigeants, duel de modèles, journée complète, endurance | tests automatiques en cours |
| `q17k4j` (PR 11) | cœur au choix, Gemma 4 ou Qwen4 (`coeur = "qwen4"`), moteur llama.cpp récent | acceptée par Jérémie, fusion quand les tests sont au vert ; pas encore essayée sur la carte |
| `t7z5f8` (PR 10) | naissance | branchement écrit, à compiler et à essayer |
| `52s7mx` (sans PR) | avatar : lumière redessinée et libre, battement sur sa voix, gestes, déplacement, météo | couleurs décidées (26/12), à jour avec `main` ; entre dans la PR réunie |

Conflits connus avec `main` : PR 8 dans `apps/embryon` (`Cargo.toml`, `main.rs`) ; avatar dans `main.rs`,
`tauri.conf.json` et `audio.rs`.

## Prochaines étapes, dans l'ordre voulu par Jérémie (26/12)

1. Rangement du projet, puis fusion des branches ci-dessus, une à la fois.
2. **Essai au casque avec lui** : couper la parole, veille, délai avant le premier mot, intervention, fermeture par
   la croix, création d'image.
3. **Choix du modèle** d'après le duel sur sa carte.
4. **Tests longs** : journée complète, endurance.
5. **Naissance**, déclenchée seulement avec lui.

## À vérifier sur le PC

- Lancement par `EMBRYON.cmd`, mode portable, rien d'écrit hors de `L:\Embryon`.
- Taille choisie par `n_ctx = 0`, seuils de `taille_auto` (trop hauts le 25/12) et de `couches_en_ram`, Brave ouvert puis fermé.
- Qualité de la réflexion et des résumés avec le vrai modèle ; première image avec 32K ; longue conversation.
- PDF, page isolée, vidéo créée par Embryon, deuxième copie des sauvegardes.
- Embryon avec le vrai Qwen4, puis avec Gemma et le nouveau moteur : vitesse, RAM libre, image, outils.
- Une nuit complète d'apprentissage ; installation du runner GPU (`RUNNER-GPU.cmd`).

## Reste à faire ensuite

- Audit : V6 et V7 (applications exclues, plusieurs écrans), après la fusion de l'avatar.
- Quantification sur mesure et élagage des experts internes du cœur.
- Problèmes à entrée standard en Rust et dans les langages appris ; mesure des modèles candidats.
- Pixel 8a (phase 7), plus tard.
- Décensurage, tout à la fin : [sans-censure/PLAN.md](sans-censure/PLAN.md). D'ici là, ne rien télécharger ni comparer.
