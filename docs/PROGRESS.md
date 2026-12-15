# Avancement d'Embryon

Ce fichier permet de reprendre le travail sans contexte : ce qui est fait, ce qui est vérifié,
et la prochaine étape exacte. À mettre à jour à chaque étape.

## État actuel

- **Phase en cours** : 1 — Fondations.
- **Branche de travail** : `claude/project-thread-8vxk9i` (PR vers `main`).
- **Jérémie n'a pas accès à son PC pour l'instant** : tout ce qui peut l'être est validé en CI
  (GitHub Actions Windows + Vulkan logiciel Lavapipe). Les mesures réelles sur la RX 6900 XT
  attendent qu'il lance `INSTALLER.cmd` puis `TESTER.cmd`.

## Phase 1 — Fondations

| Élément | État |
|---|---|
| Workspace Rust (`embryon-core`, `embryon-llm`, `apps/embryon`) | fait |
| llama.cpp Vulkan depuis Rust (`llama-cpp-2` 0.1.161, feature `vulkan`) | fait, compilé |
| Discussion au format Gemma 4 (`embryon chat`) | fait, format vérifié par test unitaire |
| Mesure de vitesse (`embryon bench`) | fait |
| Test LoRA (`embryon lora-test`, via QVAC Fabric `llama-finetune-lora`) | fait |
| Installation Windows en un clic (`INSTALLER.cmd`, `TESTER.cmd`) | fait, non testé sur le PC |
| CI Linux (fmt, clippy, tests) | à vérifier sur la PR |
| CI Windows (compilation Vulkan exacte + `embryon info` sur Lavapipe) | à vérifier sur la PR |
| CI test LoRA Gemma 4 (fumée Vulkan Lavapipe + test complet processeur) | à lancer (commit avec `[lora]`) |
| Mesures réelles sur la RX 6900 XT | en attente de Jérémie |

Critère de sortie de la phase 1 : le cœur MoE répond depuis le programme Rust, avec une vitesse mesurée
(sur la carte de Jérémie).

## Prochaine étape exacte

1. Faire passer la CI de la PR (jobs `rust-linux`, `windows`), puis le job `lora-gemma4`.
2. Commencer la phase 2 sans attendre le GPU : mémoire persistante (SQLCipher + index vectoriel),
   coffre chiffré déverrouillé par mot de passe, charte de personnalité, interface Tauri.

## Choix techniques à retenir

- Format de conversation Gemma 4 écrit à la main (`crates/embryon-llm/src/chat.rs`), repris du
  modèle Jinja officiel ; l'API C de llama.cpp ne connaît pas Gemma 4.
- QVAC Fabric figé au commit `e89ce354fa05f9452221c77c4175eb7bf6997e34` (`scripts/windows/commun.ps1`).
  Il annonce l'entraînement LoRA de Gemma 4 (dense et MoE) sur Vulkan, Windows compris.
- Gemma 4 E2B/E4B sont des modèles denses (pas MoE) ; le LoRA local se fait sur eux, le cœur
  26B-A4B ne tient pas en entraînement sur 16 Go.
- Lavapipe est ignoré par défaut par llama.cpp : en CI, `GGML_VK_VISIBLE_DEVICES=0`.

## Journal

- 2026-12-15 : squelette phase 1, scripts Windows, CI.
