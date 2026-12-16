# Avancement d'Embryon

Ce fichier permet de reprendre le travail sans contexte : ce qui est fait, ce qui est vérifié,
et la prochaine étape exacte. À mettre à jour à chaque étape.

## État actuel

- **Phase en cours** : 1 (fondations, validation CI) et 2 (MVP texte + image + mémoire) en parallèle.
- **Branche de travail** : `claude/project-thread-8vxk9i` (PR vers `main`).
- **Jérémie n'a pas accès à son PC pour l'instant** (retour prévu le 16 au soir ou le 17) : tout ce qui
  peut l'être est validé en CI (GitHub Actions Windows + Vulkan logiciel Lavapipe). Les mesures réelles
  sur la RX 6900 XT viendront du job `gpu-6900xt` dès qu'il aura lancé `INSTALLER.cmd` puis `RUNNER-GPU.cmd`
  (runner auto-hébergé ; job actif seulement si la variable de dépôt `GPU_RUNNER` = 1).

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
| Runner GPU auto-hébergé (`RUNNER-GPU.cmd`) + job CI `gpu-6900xt` | fait, en attente du PC de Jérémie |
| Mesures réelles sur la RX 6900 XT | en attente (job `gpu-6900xt`) |

Critère de sortie de la phase 1 : le cœur MoE répond depuis le programme Rust, avec une vitesse mesurée
(sur la carte de Jérémie).

## Phase 2 — MVP texte + image + mémoire

| Élément | État |
|---|---|
| Coffre chiffré : clé maîtresse enveloppée par mot de passe (Argon2id + XChaCha20-Poly1305) et code de secours (`crates/embryon-memory/src/vault.rs`) | fait, testé |
| Mémoire SQLCipher : conversations, souvenirs, FTS5 sans accents, index vectoriel sqlite-vec (`store.rs`) | fait, testé (Linux) |
| Embeddings bge-m3 via llama.cpp (`crates/embryon-llm/src/embed.rs`) | fait, non testé avec le vrai modèle |
| Rappel des souvenirs à chaque message + extraction en fin de discussion (`apps/embryon/src/souvenirs.rs`) | fait |
| Charte modifiable (`config/charte.md`, `embryon charte`) | fait |
| Commandes `embryon memoire`, `embryon coffre` | fait |
| Lecture d'images (`/image` dans le chat ; mtmd + `mmproj-F16.gguf` de Gemma 4, chargé à la demande) | fait, non testé avec le vrai modèle |
| Base documentaire (`embryon docs ajouter` : texte, code, PDF → morceaux + vecteurs dans le coffre ; extraits rappelés dans le chat) | fait, testé (stockage) |
| Essai de bout en bout `embryon essai` (mémoire par le sens, image, agent complet dans un coffre temporaire, rappel d'une conversation à l'autre) ; dans TESTER.cmd, le job GPU et le job CI `essai-agent` (`[essai]`, processeur, Gemma 4 E2B) | fait, **réussi en CI** (2026-12-15 : mémoire 4/5, souvenirs retenus puis rappelés ; E2B processeur 11 tokens/s) |
| Interface Tauri (`apps/embryon-ui`, `embryon-fenetre.exe`, lancé par `EMBRYON.cmd`) : coffre, discussion en flux, image jointe, panneau des souvenirs ; agent sur son propre fil (`crates/embryon-runtime/src/agent.rs`) | fait, compile (Linux) |

## Phase 3 — Voix

Constat clé (2026-12-15) : le llama.cpp embarqué par `llama-cpp-2` 0.1.161 sait **entendre** (Qwen3-ASR,
Gemma 4 E2B/E4B audio) et **parler** (Qwen3-TTS, Pocket TTS : API expérimentale `mtmd_gen_audio_*` /
`mtmd_helper_gen_audio_*`, déjà présente dans les liaisons). Toute la voix passe donc par le même moteur,
une seule copie de ggml, en Vulkan. Whisper (whisper-rs) est écarté : deux copies de ggml dans le même
exécutable entrent en conflit.

| Élément | État |
|---|---|
| Reconnaissance vocale Qwen3-ASR 0.6B (`crates/embryon-llm/src/asr.rs`, ggml-org/Qwen3-ASR-0.6B-GGUF) | fait, à tester en CI |
| Micro (cpal/WASAPI), rééchantillonnage, détection de parole par l'énergie (`crates/embryon-voice`) | fait, testé (signaux synthétiques) |
| Phrase d'éveil « Réveille-toi Embryon » : transcription + ressemblance sans accents (`wake.rs`) | fait, testé |
| `embryon ecoute [fichier] [--toujours] [--attendre-eveil]` ; `data/essai/eveil.wav` (espeak-ng) | fait |
| Voix de synthèse (Qwen3-TTS 0.6B/1.7B en français, ou Pocket TTS français) | à faire |
| Voix dans l'agent et la fenêtre (micro ↔ réponse parlée) | à faire |
| Verrou par empreinte vocale | à faire |

## Prochaine étape exacte

1. Jérémie (retour le 16 au soir ou le 17) : `INSTALLER.cmd` puis `RUNNER-GPU.cmd` ; ensuite chaque
   envoi lance le job `gpu-6900xt` (LoRA Vulkan, essai avec image, mesures de vitesse).
2. Lire les résultats du job GPU et ajuster (VRAM du cœur 26B-A4B, `moe_on_cpu`, contexte).
3. Le test LoRA ne peut être validé que sur le GPU : le moteur processeur de QVAC Fabric n'a pas
   OUT_PROD pour le gradient de l'attention de Gemma 4 (vu en CI le 2026-12-16) ; le job `lora-gemma4`
   vérifie seulement que les outils se compilent et démarrent.
4. La phase 3 (voix) est menée par un autre fil (PR #2) ; ne pas toucher à `crates/embryon-voice`,
   `asr.rs`, `ecoute.rs` ici.

## Points de vigilance CI

- Dépôt **public** depuis le 2026-12-15 (minutes Actions illimitées). Le runner GPU est verrouillé
  (garde locale + `github.actor` + aucun déclencheur `pull_request`).
- ggml doit être compilé avec AVX2 (`.cargo/config.toml`), sinon le processeur est ~100x plus lent.
- Windows : compiler llama.cpp avec **Ninja** (MSBuild lance l'install de vulkan-shaders-gen trop tôt).
- Pas d'entraînement LoRA sur Lavapipe (des heures) ni sur processeur (non pris en charge par QVAC Fabric).

## Feuille de route (mise à jour du 2026-12-15)

1. Fondations · 2. MVP texte + image + mémoire · 3. Voix · 4. Perception et actions ·
5. Évolution autonome : Embryon **crée, modifie (affine par entraînement continu) et retire** ses experts LoRA ·
6. **Avatar** · 7. **Embryon mobile** (Pixel 8a).
Pour la phase 5 : `llama-finetune-lora` accepte `--lora <adaptateur existant>` (affiner un expert) et
`--resume-from` ; un expert affiné n'est gardé que s'il bat sa version précédente au banc de tests.

## Choix techniques à retenir

- Format de conversation Gemma 4 écrit à la main (`crates/embryon-llm/src/chat.rs`), repris du
  modèle Jinja officiel ; l'API C de llama.cpp ne connaît pas Gemma 4.
- QVAC Fabric figé au commit `e89ce354fa05f9452221c77c4175eb7bf6997e34` (`scripts/windows/commun.ps1`).
  Il annonce l'entraînement LoRA de Gemma 4 (dense et MoE) sur Vulkan, Windows compris.
- Gemma 4 E2B/E4B sont des modèles denses (pas MoE) ; le LoRA local se fait sur eux, le cœur
  26B-A4B ne tient pas en entraînement sur 16 Go.
- Lavapipe est ignoré par défaut par llama.cpp : en CI, `GGML_VK_VISIBLE_DEVICES=0`.
- SQLCipher compilé avec OpenSSL embarqué (`rusqlite` feature `bundled-sqlcipher-vendored-openssl`) :
  sous Windows il faut Strawberry Perl (`OPENSSL_SRC_PERL`), installé par `INSTALLER.cmd`.
- Les souvenirs rappelés sont ajoutés au message de l'utilisateur (pas à l'invite système), ce qui
  garde le cache KV valide d'un tour à l'autre.

## Journal

- 2026-12-15 : squelette phase 1, scripts Windows, CI.
- 2026-12-15 : 1er essai CI LoRA : cible `llama-cli` inexistante dans QVAC Fabric → retirée.
- 2026-12-15 : phase 2 commencée : coffre chiffré, mémoire, embeddings, charte.
- 2026-12-15 : images, base documentaire, fenêtre Tauri ; runner GPU auto-hébergé préparé.
- 2026-12-15 soir : dépôt public ; AVX2 ; Ninja ; essai de bout en bout vert ; réflexion du modèle masquée.
