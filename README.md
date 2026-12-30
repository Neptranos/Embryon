# Embryon

IA personnelle, locale et évolutive : un cœur MoE multimodal (Gemma 4 26B-A4B ou Qwen4-35B-A3B, au choix) piloté par une
application Rust, enrichi d'experts LoRA qu'Embryon crée, évalue et retire elle-même pendant
les heures creuses. Tout reste sur le PC, chiffré ; Internet passe uniquement par son navigateur
intégré (moteur WebView2 + bloqueur des Shields de Brave, phase 4).

Plan complet : [architecture et feuille de route](https://claude.ai/artifact/WVuvHjCLNhpube29VQg4Jf).
Avancement et prochaine étape : [docs/PROGRESS.md](docs/PROGRESS.md). Historique, mesures et choix techniques :
[HISTORIQUE](docs/HISTORIQUE.md), [MESURES](docs/MESURES.md), [TECHNIQUE](docs/TECHNIQUE.md). Guide pour Claude : [CLAUDE.md](CLAUDE.md).

## Démarrer (Windows 11)

1. Télécharge le dépôt (bouton **Code → Download ZIP** sur GitHub) et décompresse-le (sur le PC de Jérémie : `L:\Embryon`).
   Pour que tout reste dans ce dossier, crée dedans un dossier vide `donnees` avant l'étape 2.
2. Double-clic sur **`INSTALLER.cmd`** : installe les outils, compile, télécharge les modèles (~27 Go). Compte 1 h environ.
3. Double-clic sur **`TESTER.cmd`** : test LoRA en Vulkan, puis mesure de vitesse. Le résumé est copié dans le presse-papiers.
4. Double-clic sur **`EMBRYON.cmd`** : ouvre la fenêtre de discussion (coffre, souvenirs, images, navigateur intégré
   avec les Shields de Brave, capteurs écran/caméra/micro/accessoires avec leurs interrupteurs).
5. Facultatif, **`RUNNER-GPU.cmd`** : ton PC exécute alors tout seul les tests GPU envoyés par GitHub à chaque modification.
6. Double-clic sur **`VOIX.cmd`** : conversation vocale (« Réveille-toi Embryon »). La première fois, il télécharge
   les modèles vocaux (~850 Mo) et te fait lire 5 phrases pour reconnaître ta voix.

Au quotidien : [docs/GUIDE.md](docs/GUIDE.md). Détails, dépannage et commandes : [docs/INSTALLATION-WINDOWS.md](docs/INSTALLATION-WINDOWS.md).

## Commandes

```text
embryon info                 état de l'installation (GPU, modèles, outils)
embryon chat                 discuter avec le cœur (Gemma 4 par défaut, ou Qwen4), avec mémoire persistante
embryon chat --reflex        discuter avec le modèle réflexe Gemma 4 E4B
embryon chat --lora X.gguf   discuter avec un expert LoRA activé
embryon bench                mesurer la vitesse des modèles sur la carte
embryon lora-test            entraîner un petit expert LoRA en Vulkan et vérifier qu'il marche
embryon memoire              voir / chercher / oublier des souvenirs ; --relire extrait ceux des conversations
embryon charte               voir ou modifier la charte de personnalité (--modifier fichier.md)
embryon coffre               changer le mot de passe du coffre (--secours si oublié)
embryon coffre --sauvegardes lister les sauvegardes (--sauvegarder, --restaurer derniere)
embryon docs ajouter <x>     ajouter des documents (texte, code, PDF) à sa base de savoir chiffrée
```

Dans `embryon chat` : `/image <fichier> [question]`, `/souvenirs [mots]`, `/retiens <texte>`, `/oublie <n°>`, `/reset`, `/quitter`.
Au premier lancement, Embryon crée son **coffre chiffré** et affiche un **code de secours** à noter.

## Organisation

| Dossier | Langage | Rôle |
|---|---|---|
| `crates/embryon-core` | Rust | configuration, chemins, charte par défaut (`config/charte.md`) |
| `crates/embryon-llm` | Rust → C/C++ | llama.cpp en Vulkan via `llama-cpp-2` : chargement, discussion Gemma 4 et Qwen4, mesures, LoRA, embeddings |
| `crates/embryon-memory` | Rust → C | coffre chiffré (Argon2id + XChaCha20-Poly1305), mémoire SQLCipher, recherche plein texte et vectorielle (sqlite-vec) |
| `crates/embryon-runtime` | Rust | l'agent : conversation, contexte, souvenirs, outils, travail de fond |
| `crates/embryon-evolution` | Rust | experts LoRA : exercices, banc, registre, aiguilleur |
| `crates/embryon-esprit` | Rust | humeur, initiatives et limites qu'elle choisit elle-même |
| `crates/embryon-epreuves` | Rust | tests exigeants : pièges, journée, endurance, examen, duel de modèles |
| `crates/embryon-voice` | Rust → C++ | voix (sherpa-onnx) : réveil, reconnaissance, synthèse, empreinte |
| `crates/embryon-naissance` | Rust | premier réveil, vies mises de côté |
| `crates/embryon-pocket` | Rust | voix « Estelle » (Pocket TTS de Kyutai), sans réseau |
| `crates/embryon-perception`, `-browser`, `-sandbox`, `-images`, `-medias`, `-avatar`, `-bureau` | Rust | capteurs et appareils, navigateur, bac à sable WASM, images et vidéos, lecture de documents, avatar, actions dans les applications du PC |
| `apps/embryon-ui` | Rust + JS | la fenêtre (`embryon-fenetre`, Tauri 2) et l'avatar |
| `apps/embryon-voix` | Rust | conversation vocale en console |
| `apps/embryon` | Rust | l'exécutable `embryon` en ligne de commande |
| `scripts/windows` | PowerShell | installation en un clic, tests |
| `scripts/dev` | JS, Python | essai de la fenêtre dans Chromium, modèle minuscule pour tester l'agent |
| `scripts/correctifs` | patch | corrections appliquées à QVAC Fabric à la compilation |
| `data/lora-test` | JSONL | jeu de données du test LoRA (généré par `tools/generer_lora_test.py`) |
| QVAC Fabric (téléchargé) | C++/Vulkan | fork de llama.cpp qui entraîne les LoRA en Vulkan, lancé par Embryon |

Licence : Apache 2.0, comme Gemma 4 et Qwen4.
