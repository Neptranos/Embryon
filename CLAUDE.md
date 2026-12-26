# Guide pour Claude

Embryon : IA personnelle locale de Jérémie. Rust, Tauri 2, llama.cpp en Vulkan, Windows 11, RX 6900 XT 16 Go,
16 Go de RAM. Réponses, commentaires, messages de commit et documents en français.

## Règles

- **Dépôt public** : aucun détail personnel (nom complet, e-mail, ville, conversations), aucun secret, y compris dans les commits.
- Sur son PC, tout reste dans `L:\Embryon`. Rien d'écrit ni d'installé ailleurs sans son accord.
- Lui soumettre avant d'agir tout compromis ou choix contraire à ses demandes ; décider seul du reste.
- Seul le navigateur intégré va sur Internet : aucun client HTTP dans les programmes (vérifié en CI). Les
  téléchargements passent par `scripts/windows/`, avec SHA-256.
- Une action sensible d'Embryon demande l'accord de Jérémie ; une action sans risque, non.
- Exercices d'examen (HumanEval, MBPP 11-510, `exercices/examen/`) : jamais dans l'entraînement ni le banc de nuit.
- Décensurage reporté à la fin du projet : ne rien télécharger ni comparer.
- Runner GPU : propriétaire seulement, jamais de déclencheur `pull_request` ni `pull_request_target`.
- Dire ce qui a été vérifié et ce qui ne l'a pas été. « Testé en CI » ne veut pas dire « essayé sur la carte ».

## Où est quoi

| Besoin | Fichier |
|---|---|
| État, branches ouvertes, prochaine étape | `docs/PROGRESS.md` (à mettre à jour avec chaque PR, à garder court) |
| Pièges de compilation, de moteur, de voix, de CI | `docs/TECHNIQUE.md` |
| Vitesses et mémoire mesurées sur la carte | `docs/MESURES.md` |
| Pourquoi c'est fait ainsi, par phase | `docs/HISTORIQUE.md` (chercher dedans, ne pas tout lire) |
| Mode d'emploi, installation | `docs/GUIDE.md`, `docs/INSTALLATION-WINDOWS.md` |
| Rôle de chaque crate | `README.md`, section Organisation |

Fichiers très partagés : `crates/embryon-runtime/src/agent.rs`, `apps/embryon-ui/src/outils.rs` et `main.rs`,
`apps/embryon-ui/ui/app.js`, `crates/embryon-voice/src/session.rs`. Une seule branche à la fois dessus ; du
nouveau code va dans son propre module, avec un branchement minimal ici.

## Vérifier avant de pousser (Linux, sans carte)

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --no-default-features -- -D warnings
cargo test -p <crate modifiée> --no-default-features            # puis --workspace une fois, à la fin
cargo test -p embryon-runtime --no-default-features --test agent   # agent entier, modèle minuscule
node scripts/dev/essai-fenetre.js <dossier de captures>         # page de la fenêtre (Playwright)
```

- Il faut les bibliothèques de Tauri et sherpa-onnx (`SHERPA_ONNX_LIB_DIR`, `LD_LIBRARY_PATH`) : voir le job
  `rust-linux` de `.github/workflows/ci.yml`.
- Tout `.ps1` garde son BOM UTF-8 : Windows PowerShell 5.1 abîme les accents sinon.
- La CI met 40 à 60 min : regrouper les commits avant de pousser. Elle ne tourne pas si seule la documentation change.
- À la demande, dans le message de commit : `[paquet]` (ZIP à partager, `paquet/`), `[essai]` (agent complet, ~2 h), `[lora]`, `[gpu]` (carte de Jérémie).

## Branches et PR

- Partir de `main` à jour, une PR par sujet, fusion seulement avec l'accord de Jérémie.
- Dans chaque PR : ligne de `docs/PROGRESS.md`, `docs/GUIDE.md` si l'usage change, détail durable dans `docs/HISTORIQUE.md`.
- Supprimer une branche seulement après `git rev-list --count origin/main..origin/<branche>` égal à 0.
