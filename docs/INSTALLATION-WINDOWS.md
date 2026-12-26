# Installer et tester Embryon sous Windows 11

Cible : Windows 11, AMD Radeon RX 6900 XT (16 Go), Ryzen 5 5600X, 16 Go de RAM.
Tout passe par **Vulkan** : pas besoin de ROCm.

## Tout dans un seul dossier (mode portable)

Sur le PC de Jérémie, tout Embryon reste dans `L:\Embryon`. Pour cela, décompresse le dépôt dans le
dossier voulu et crée dedans un dossier vide nommé **`donnees`** avant de lancer `INSTALLER.cmd` : les
outils, les modèles, le coffre et les fichiers temporaires y vont, et rien n'est installé par `winget`.
Sans ce dossier, Embryon s'installe comme un programme ordinaire (outils par `winget`, données dans
`%LOCALAPPDATA%\Embryon`).

Dans la suite, `<données>` désigne `L:\Embryon\donnees` en mode portable, `%LOCALAPPDATA%\Embryon` sinon.

## En bref (2 doubles-clics)

1. **`INSTALLER.cmd`**
   - installe les outils (dans `<données>\outils` en mode portable, avec `winget` sinon) : Git, CMake, Ninja, LLVM, Rust, Strawberry Perl, Visual Studio 2022 Build Tools (C++), Vulkan SDK ;
   - compile **QVAC Fabric** (llama.cpp + entraînement LoRA) en Vulkan dans `<données>\outils` ;
   - télécharge les modèles dans `<données>\modeles` :
     | Rôle | Fichier | Taille |
     |---|---|---|
     | cœur | `gemma-4-26B-A4B-it-UD-Q3_K_XL.gguf` | 12,9 Go |
     | cœur Qwen4, au choix (`-Modeles qwen4`) | `Qwen4-35B-A3B-GSQ-RCO-IQ3_XXS-0000?-of-00002.gguf` et son `mmproj` | 28 Go |
     | réflexe | `gemma-4-E4B-it-Q8_0.gguf` | 8,2 Go |
     | test LoRA | `gemma-4-E2B-it-Q8_0.gguf` | ~5 Go |
     | mémoire (embeddings) | `bge-m3-Q8_0.gguf` | 0,6 Go |
   - compile Embryon (`target\release\embryon.exe`) et lance `embryon info`.

   Windows peut demander d'autoriser des installations (fenêtres administrateur) : accepte-les.
   Si une étape échoue (coupure réseau…), relance simplement `INSTALLER.cmd` : ce qui est fait est sauté.

2. **`TESTER.cmd`**
   - `embryon lora-test` : entraîne en Vulkan un mini-expert sur Gemma 4 E2B (quelques minutes),
     puis pose 3 questions sans et avec l'expert. Verdict attendu : **RÉUSSI**.
   - `embryon bench` : vitesse de Gemma 4 E4B et 26B-A4B (lecture et génération, en tokens/s) et VRAM utilisée,
     puis le cœur avec un contexte de 32K.
   - le résumé est copié dans le presse-papiers : colle-le dans la discussion avec Claude.

Ensuite, pour discuter : double-clic sur **`EMBRYON.cmd`** (fenêtre), ou dans un terminal
`target\release\embryon.exe chat` (ou `chat --reflex` pour le petit modèle).

## Tests GPU automatiques (`RUNNER-GPU.cmd`, facultatif)

Double-clic sur **`RUNNER-GPU.cmd`** après `INSTALLER.cmd`. Une page GitHub s'ouvre une fois : valide avec
le code affiché. Ton PC devient alors un « runner » GitHub Actions **pour ce dépôt seulement**
(étiquette `gpu-6900xt`) : à chaque modification poussée par Claude, le test LoRA et les mesures de
vitesse tournent sur ta RX 6900 XT, et les résultats arrivent dans GitHub. Rien à copier-coller.

- Il démarre à l'ouverture de ta session Windows (tâche planifiée « Embryon - runner GitHub (GPU) »),
  sous ton compte, fenêtre cachée. PC éteint : les tests attendent qu'il revienne.
- Il utilise `%LOCALAPPDATA%\Embryon-ci` pour ses essais et réutilise tes modèles sans les modifier
  (ton coffre et tes souvenirs ne sont jamais touchés).
- Pendant un test, la carte graphique est occupée (quelques minutes à ~1 h).
- Pour le retirer : `RUNNER-GPU.cmd -Desinstaller`.

### Sécurité (le dépôt est public)

Personne d'autre que toi ne peut faire exécuter du code sur ton PC. Il y a trois verrous :

1. **Garde locale** (installée par `RUNNER-GPU.cmd`, `C:\actions-runner-embryon\garde-embryon.ps1`) :
   avant chaque job, le runner vérifie qu'il s'agit d'un envoi (`push`) ou d'un lancement manuel,
   fait par toi, sur `Neptranos/Embryon`. Tout le reste (PR d'un fork, autre auteur) est refusé
   avant la première commande, même si quelqu'un modifie les workflows dans sa PR.
2. **Workflows** : ils ne réagissent qu'aux `push` et lancements manuels (aucun `pull_request` ni
   `pull_request_target`), le job GPU exige `github.actor == propriétaire`, et le jeton des jobs
   est en lecture seule (`permissions: contents: read`).
3. **Réglages GitHub**, posés par `RUNNER-GPU.cmd` via GitHub CLI. Si le script affiche « ! Règle à
   cocher à la main », va dans **Settings → Actions → General** du dépôt et :
   - « Approval for running fork pull request workflows from contributors » :
     coche **Require approval for all external contributors** ;
   - « Workflow permissions » : coche **Read repository contents and packages permissions**
     et décoche **Allow GitHub Actions to create and approve pull requests**.

Un compte GitHub personnel n'a pas de « runner groups » (réservés aux organisations) : le runner
est enregistré sur ce seul dépôt, ce qui revient au même.

**Premier lancement de `chat`** : Embryon crée son coffre chiffré. Tu choisis un mot de passe, puis
elle affiche un **code de secours** (25 caractères) : note-le sur papier, il ne sera plus affiché.
Ensuite, à chaque lancement, elle demande le mot de passe. En quittant (`/quitter`), elle relit la
conversation et retient ce qui compte ; tu peux voir ses souvenirs avec `/souvenirs` ou `embryon memoire`.

## Version à partager

Un commit dont le message contient `[paquet]` fabrique `Embryon.zip` (onglet Actions, « embryon-paquet ») : programmes
déjà compilés, sans prénom ni donnée personnelle. La personne extrait le ZIP, lance `INSTALLER.cmd` (le modèle est
choisi selon sa carte), puis `EMBRYON.cmd`. Pas d'apprentissage de nuit dans cette version. Mode d'emploi :
`paquet/LISEZMOI.txt`.

## Où sont les fichiers

| Quoi | Où |
|---|---|
| Modèles | `<données>\modeles` |
| Outils QVAC Fabric | `<données>\outils\qvac-fabric\bin` |
| Experts LoRA et rapports de test | `<données>\experts\tests` |
| Mesures de vitesse | `<données>\mesures` |
| Résumés de `TESTER.cmd` | `<données>\resultats` |
| Journal technique (pannes) | `<données>\journaux\embryon.log` |
| Coffre chiffré (mémoire, charte) | `<données>\coffre` |
| Sauvegardes du coffre (chiffrées, une par jour) | `<données>\sauvegardes` |
| Deuxième copie des sauvegardes (facultative, 3 gardées) | sous-dossier `Embryon` du dossier réglé dans `[memory] copie_sauvegardes`, par ex. `'S:\My files'` |
| Configuration (facultative) | `%APPDATA%\Embryon\embryon.toml` (modèle : `config/embryon.example.toml`) |

Le **journal technique** (`<données>\journaux\embryon.log`) garde la trace des pannes de la fenêtre. Il ne
contient ni tes messages, ni tes souvenirs, ni tes pages visitées.

## Discuter

- **Stop** (ou Échap) arrête la réponse en cours. Tu peux écrire le message suivant pendant qu'elle répond.
- Quand la conversation devient longue, Embryon en résume le début et continue ; « Nouvelle discussion »
  repart de zéro, sans toucher à ses souvenirs.
- Pour une demande difficile, elle affiche « Je réfléchis… » avant de répondre.
- La taille de la conversation est choisie selon la mémoire libre de la carte (`[core] n_ctx = 0`). Un
  ancien `embryon.toml` avec `n_ctx = 8192` garde 8K : efface cette ligne pour profiter du réglage automatique.

## Relancer une seule étape

```powershell
powershell -ExecutionPolicy Bypass -File scripts\windows\installer.ps1 -Etapes modeles -Modeles coeur
powershell -ExecutionPolicy Bypass -File scripts\windows\installer.ps1 -Etapes embryon
powershell -ExecutionPolicy Bypass -File scripts\windows\tester.ps1 -Etapes bench
```

Étapes : `prerequis`, `fabric`, `modeles`, `embryon`, `verif`. Modèles : `lora`, `reflexe`, `coeur`, `memoire`, `tous`.

## Dépannage

| Symptôme | Solution |
|---|---|
| `winget` introuvable | Installe « App Installer » depuis le Microsoft Store. |
| `embryon info` ne montre pas de ligne `[Vulkan]` | Mets à jour le pilote AMD Adrenalin, redémarre, relance `INSTALLER.cmd -Etapes embryon`. |
| Erreur `libclang` pendant la compilation | Ferme et rouvre la fenêtre (la variable `LIBCLANG_PATH` vient d'être créée), relance. |
| « VRAM insuffisante » sur le cœur | Dans `embryon.toml`, baisse `[core] n_ctx` (4096) ou mets `moe_on_cpu = true`. |
| La fenêtre se ferme toute seule | Regarde la fin de `<données>\journaux\embryon.log` et envoie-la dans la discussion avec Claude. |
| `lora-test` : ÉCHEC | `target\release\embryon.exe lora-test --epochs 6`, puis envoie le rapport `.md` et le `.log`. |
| `lora-test` : erreur de mémoire | `target\release\embryon.exe lora-test --ctx 256`. |
| Erreur `openssl-src` / `perl` à la compilation | Relance `INSTALLER.cmd` (étape prérequis : Strawberry Perl). |
| Mot de passe du coffre oublié | `target\release\embryon.exe coffre --secours` avec le code de secours. |
| Coffre abîmé ou effacé | Ferme Embryon, puis `target\release\embryon.exe coffre --restaurer derniere` (ajoute `--secours` pour utiliser le code de secours). L'ancien coffre est gardé à côté. |
| Disque d'Embryon perdu | Réinstalle Embryon, puis `target\release\embryon.exe coffre --restaurer derniere --depuis "S:\My files\Embryon"`. |

## Compiler à la main (développeurs)

Prérequis : Rust (MSVC), Visual Studio 2022 Build Tools (C++), CMake, LLVM (`LIBCLANG_PATH`), Vulkan SDK (`VULKAN_SDK`),
Strawberry Perl (`OPENSSL_SRC_PERL`).

```powershell
cargo build --release              # Vulkan activé par défaut
cargo build --no-default-features  # sans GPU (processeur seulement)
cargo test --workspace
```
