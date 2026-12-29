# Choix techniques et pièges connus

À lire avant de toucher à la compilation, au moteur, à la voix ou à l'intégration continue.

## Choix techniques à retenir

- Format de conversation Gemma 4 écrit à la main (`crates/embryon-llm/src/chat.rs`), repris du
  modèle Jinja officiel ; l'API C de llama.cpp ne connaît pas Gemma 4.
- QVAC Fabric figé au commit `e89ce354fa05f9452221c77c4175eb7bf6997e34` (`scripts/windows/commun.ps1`).
  Il annonce l'entraînement LoRA de Gemma 4 (dense et MoE) sur Vulkan, Windows compris.
- Gemma 4 E2B/E4B sont des modèles denses (pas MoE) ; le LoRA local se fait sur eux. Le cœur 26B-A4B
  démarre son entraînement sur la carte, mais il faut plus d'une heure par passe (17/12).
- Lavapipe est ignoré par défaut par llama.cpp : en CI, `GGML_VK_VISIBLE_DEVICES=0`.
- SQLCipher compilé avec OpenSSL embarqué (`rusqlite` feature `bundled-sqlcipher-vendored-openssl`) :
  sous Windows il faut Strawberry Perl (`OPENSSL_SRC_PERL`), installé par `INSTALLER.cmd`.
- Voix : sherpa-onnx est pris en bibliothèques partagées (DLL copiées à côté de l'exécutable). En
  statique, sous Windows il est compilé en /MT (Rust et llama.cpp en /MD), et sous Linux ses copies de
  la bibliothèque C++ (std::regex) entrent en conflit avec llama.cpp et font planter le programme.
  Les tests Windows ont besoin de `target\release` dans le PATH.
- Voix : le réveil n'utilise pas de modèle de mot d'éveil (il n'en existe pas de libre en français) :
  détection de parole + transcription Parakeet + comparaison phonétique. Aucun entraînement, aucun
  enregistrement nécessaire.
- Voix Pocket TTS : un mot tout en majuscules est lu lettre par lettre (« C'EST » → « cé apostrophe e
  esse té », « BIZARRES » → « bizarresse »). `embryon-voice/src/graphie.rs` les remet en minuscules
  après l'épellation des sigles, et décode entités HTML et échappements. Pour vérifier une
  prononciation, transcrire en phonèmes (`facebook/wav2vec2-xlsr-53-espeak-cv-ft`) : Parakeet
  corrige les fautes et les cache. `cargo run --example mesure` d'`embryon-pocket` écrit un .wav
  (`POCKET_TTS_SEED`, `TEMP_TTS`).
- Les souvenirs rappelés sont ajoutés au message de l'utilisateur (pas à l'invite système), ce qui
  garde le cache KV valide d'un tour à l'autre.

- Le cœur est au choix (Gemma 4, Qwen4) : tout ce qui dépend de la famille passe par `embryon-llm/src/format.rs` et
  `placement.rs`. Qwen4 ne revient pas en arrière dans son contexte : garder un repère (`SeqState`) avant toute
  lecture d'avance. Ses cadres d'image sont en x, y ; toujours écrire l'ordre et l'échelle 0-1000 dans la consigne.
- Le moteur est copié dans `vendor/` : lire `vendor/llama-cpp-sys-2/README.md` avant d'en changer la version.
- Le kit Vulkan fournit aussi Shaderc ; llama.cpp demande glslang 16.6.0 au moins, juste ce qu'a le kit 1.4.363.1.

- Agir dans Windows (`embryon-bureau`) : accessibilité (UI Automation) d'abord, souris et clavier en dernier recours.
  Une nouvelle action passe par `garde.rs`, avec un test du refus. Les applications lancées le sont par `explorer.exe` :
  un enfant d'Embryon compterait parmi ses propres fenêtres. Une action partie n'est jamais refaite à la souris (elle
  cliquerait deux fois). Chromium ne construit son contenu accessible qu'à la première lecture : attendre.
- Chromium et Electron (Claude, Tidal) : fenêtre réduite, aucun contenu accessible ; fenêtre entièrement couverte,
  contenu périmé. `Montree` (`win/saisie.rs`) la rend visible un instant sans lui donner le clavier, prévient Chromium
  par `NotifyWinEvent`, puis la remet à sa place. Un simple changement d'empilement ne suffit pas.
- Une application qui démarre montre souvent une fenêtre provisoire, et répond plusieurs secondes après un clic (Tidal :
  environ 10 s). L'outil attend une fenêtre stable, puis que Windows confirme la musique (12 s au plus), et ne rend
  qu'un statut : elle joue, ou pas encore. Une réponse ambiguë fait recommencer le modèle. Pas de clic sur le bouton après
  une commande acceptée : il sert aussi de pause et annulerait la demande.

## Points de vigilance CI

- Dépôt **public** depuis le 2026-12-15 (minutes Actions illimitées). Le runner GPU est verrouillé
  (garde locale + `github.actor` + aucun déclencheur `pull_request`).
- ggml doit être compilé avec AVX2 (`.cargo/config.toml`), sinon le processeur est ~100x plus lent.
- Windows : compiler llama.cpp avec **Ninja** (MSBuild lance l'install de vulkan-shaders-gen trop tôt).
- Pas d'entraînement LoRA sur Lavapipe (des heures) ni sur processeur (non pris en charge par QVAC Fabric).
