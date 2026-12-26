# Avancement d'Embryon

Ce fichier permet de reprendre le travail sans contexte : ce qui est fait, ce qui est vérifié,
et la prochaine étape exacte. À mettre à jour à chaque étape.

## État actuel (25/12)

- **Les phases 1 à 6 sont dans `main`** (PR 1 à 5 fusionnées le 25/12, 185 tests réussis). Les sections par
  phase ci-dessous gardent le détail ; leurs mentions de branches et de PR sont historiques.
- **Audit complet** fait le 25/12 (points P, M, E, V, S, F, N, I, U, X). Jérémie a accepté les étapes 1 à 3 :
  fusion, conversation fiable, protection des données.
- **En cours** : conversation, fenêtre et documentation (branche `claude/project-thread-lytwp4`, section
  suivante) ; protection des données (fil « Protéger les données d'Embryon ») ; essais sur la RX 6900 XT
  (fil « Finir les tests sur la 6900 XT »).
- **Décensurage reporté à la toute fin** (Jérémie, 25/12) : ne rien télécharger ni comparer d'ici là.
- Règle de Jérémie : sur son PC, tout reste dans `L:\Embryon`.

## Deux cœurs au choix : Gemma 4 ou Qwen4 (26/12)

Jérémie compare les deux sur sa carte avant de choisir ; **Gemma 4 par défaut** d'ici là. Pour changer :
`coeur = "qwen4"` dans `embryon.toml`, ou la variable `EMBRYON_COEUR=qwen4`. Un `[core] file = …` écrit à la
main l'emporte sur ce choix : l'enlever. Fichiers : `installer.ps1 -Etapes modeles -Modeles qwen4`.

- **Moteur** : llama.cpp officiel b13714, épinglé en sous-module dans `vendor/llama-cpp-sys-2` (voir son README).
  `build.rs` récupère le sous-module tout seul. L'ancienne version ne connaît pas Qwen4.
- **Format** : `embryon-llm/src/format.rs` (`Famille`, lue dans le GGUF) et `outils_qwen.rs`. Images : Qwen4
  donne ses cadres x d'abord, remis dans l'ordre par `embryon-avatar/src/pointage.rs` ; ordre et échelle
  0-1000 confirmés avec le vrai Qwen4 sur la 6900 XT (une image, échelle demandée dans la consigne).
- **Mémoire** : `placement.rs` lit les tailles réelles dans le GGUF et met en RAM juste ce qu'il faut de couches
  d'experts (`[core] moe_couches_ram` pour l'imposer).
- **Experts appris** : dossier à part pour Qwen4 (`experts/qwen4`). L'outil d'entraînement épinglé (QVAC Fabric)
  ne sait pas entraîner Qwen4 : essayé le 26/12 sur un Qwen4 minuscule, il s'arrête sur « unsupported ggml op
  for backward pass: DSV4_HC_POST ». Avec ce cœur, experts sur E4B seulement. Avec Gemma 4, rien ne change.
- **Gemma ne perd rien** (Gemma 4 E2B Q4, processeur, température 0) : ancien et nouveau moteur donnent mot pour
  mot les mêmes réponses (texte, code, image) ; écriture égale (~16 t/s), lecture 2 à 3 fois plus rapide.
- **Testé sans carte** : conversation longue, résumé et Stop avec un Qwen4 minuscule de même architecture.

**Prochaine étape exacte** : essais des deux cœurs sur la RX 6900 XT (vitesse, RAM libre, image, outils), puis
choix de Jérémie.

## Conversation fiable (étape 2 de l'audit, 25/12)

| Point | Ce qui est fait |
|---|---|
| P1 outils trop gourmands | groupes d'outils (`crates/embryon-runtime/src/contexte.rs`) : chargés selon la demande ou par `activer_outils` ; tous chargés d'office à partir de 24K de contexte |
| P2 contexte plein | début résumé, derniers échanges gardés mot pour mot, y compris au milieu d'une suite d'outils ; fait à l'avance quand Jérémie ne parle pas |
| P3 réponses coupées | jusqu'à 8 192 tokens ; un appel d'outil coupé est signalé au modèle, qui recommence en morceaux |
| P4 réflexion | mode réflexion de Gemma 4 pour les demandes difficiles, masqué, 2 048 tokens au plus (`[core] reflexion`) |
| P5 Stop | bouton, Échap ou parole coupée ; vaut aussi pour les messages en file |
| P6, arbitre | `Signaux` (agent.rs) : un message de Jérémie arrête tout travail de fond et n'est plus jamais « oublié » |
| P9 carte graphique | un seul contexte partagé (`ChatSession::a_part`), bge-m3 sur le processeur, contexte choisi selon la mémoire libre, lecteur d'images sur le processeur si la carte est presque pleine |
| P10 reprise | 3 essais de chargement, puis le petit modèle ; une demande en échec ne casse plus la suite |
| P11 souvenirs | conversations relues aux moments calmes, par morceaux, sans rien sauter |
| P12 pannes | `journaux/embryon.log` (sans contenu privé), raison des arrêts du moteur comprise |
| U1 à U3 | vidéos affichées (CSP), une bulle par question (`Event::Debut`), saisie possible pendant une réponse |
| M1 | humeur, avatar et vision dans `Send::contexte` : ni enregistrés, ni appris |

L'agent entier est testé en CI avec un modèle minuscule (`crates/embryon-runtime/tests/agent.rs`, fabriqué par
`scripts/dev/modele-minuscule.py`).

**Mesures du 25/12 sur la RX 6900 XT** (autres programmes fermés) : 32K ne coûte que ~370 Mo de plus que 8K, à
vitesse égale. Écriture : 74 t/s à 512 tokens, 60 à 8 000, 45 à 32 000. Lecture : 1 170 t/s au début, 129 vers
32 000 : garder le cache, ne jamais tout relire. Les vitesses de lecture antérieures (3 000 à 4 294 t/s) étaient
fausses. Cœur + bge-m3 + lecteur d'images tous sur la carte : le programme meurt (carte pleine).

**À vérifier sur la carte** : taille choisie par `n_ctx = 0` et seuils de `taille_auto` (engine.rs) ; première
image avec 32K ; qualité de la réflexion et des résumés avec le vrai modèle ; Stop à la voix.

**Prochaine étape exacte** : fusionner cette PR et celle de la protection des données, refaire les essais sur la
carte, puis l'étape 5 de l'audit (évolution : banc fiable, triche aux exercices).

## Suite de l'audit (25/12 au soir, PR qui suit la PR 7)

| Sujet | Ce qui est fait |
|---|---|
| Lui couper la parole | un mot suffit, même sans empreinte vocale ; « oui » et « d'accord » ne la coupent pas ; Stop et Échap actifs tant que la voix joue (`coupure.rs`, `listener.rs`). Cause trouvée : au casque, l'annulation d'écho effaçait la voix de Jérémie (`aec.rs`, `Fuite`) |
| Veille de l'écoute | à sa demande, dans ses mots (outil `se_mettre_en_veille`), sinon après 3 minutes ; empreinte vocale enregistrée depuis la fenêtre |
| Voix | première phrase dite seule, puis par groupes de 2 ou 3 (`text::Groupeur`) |
| Agent | cause exacte des échecs, une action promise est faite, recherche dans les anciennes discussions |
| Éléments dans la discussion | outil `afficher` (avancement, tableau, document, code, fichier, page isolée), aussi en vrais fichiers dans `documents/` ; PDF par WebView2 ; formules (KaTeX) |
| Carte graphique | experts mis en RAM seulement si la carte manque de place (`couches_en_ram`), revus quand Brave s'ouvre ou se ferme |
| Images | 280 tokens par image, puis `regarder_de_pres` agrandit la partie utile à pleine finesse |
| Intervention | après 15 mots ou 3 phrases, son début est lu d'avance ; elle n'intervient que pour une bonne raison (`Request::Brouillon`, `Event::Intervention`, `[fenetre] interventions`) |
| Reconnaissance vocale | un glissement du français vers l'anglais est détecté et la phrase transcrite autrement (`stt.rs`) ; Qwen3-ASR retiré |
| Téléchargements (S8) | SHA-256 vérifié partout : figé pour la voix et les outils portables, publié par GitHub ou Hugging Face pour le reste ; signature Windows pour le kit Vulkan |
| Navigateur (N1 à N4) | un monde isolé par cadre et composants « shadow DOM » ; outils `choisir_option`, `survoler`, `touche`, `joindre_fichier` ; `element_cherche` ; lecture et écriture DevTools séparées |
| Images (I1, I2) | avancement, bouton Annuler, rangées dans `documents/` ; Embryon regarde le résultat et corrige, trois fois au plus (`outils::Suite`) |
| Essais (X3) | la page de la fenêtre tourne dans Chromium en CI (`scripts/dev/essai-fenetre.js`) |
| Fermeture | enregistrement demandé en premier, sortie forcée après 2 min, message coupé par un arrêt brutal retrouvé (`message_en_cours`) |

**À vérifier sur le PC** : couper la parole avec le casque JBL Quantum810 ; PDF ; page isolée ; seuils de
`couches_en_ram` avec Brave ouvert puis fermé ; fermeture par la croix (journal : « fermeture demandée », puis
« l'agent s'est arrêté »). La première panne de fermeture n'a pas été reproduite.

**Prochaine étape exacte** : V6 et V7 (applications exclues, plusieurs écrans) après la fusion de la branche de
l'avatar ; mesures sur la carte (premier mot avec et sans lecture au fil de l'eau, intervention).

## Premiers tests sur le PC de Jérémie (16-17/12, en pause : redémarrage du PC)

Installation **portable** dans `L:\Embryon` (règle de Jérémie : rien en dehors de ce dossier) :
dossier `donnees\` = EMBRYON_HOME, outils (CMake 4.5.1, Ninja 1.13.2, libclang 23.1.7, Strawberry Perl
5.42.3.1, kit Vulkan 1.4.363.1 en copie simple, Rust 1.100.1, FFmpeg, GitHub CLI), TEMP, modèles (~48 Go).
Compilation Fabric + Embryon : 19 min. Clé GitHub dans le coffre Windows (choix de Jérémie).
Matériel constaté : **Windows ne voit que 8 Go de RAM** (1 barrette, 2667 MHz) ; ~5,5 Go de VRAM pris par
d'autres programmes (dwm 2 Go, appli ProtonVPN 1,3 Go, Radeon Software, Brave).

| Test | Résultat |
|---|---|
| Cœur 26B-A4B UD-Q3_K_XL, contexte 8K | **38-39 tokens/s** écrits, ~3 000-3 300 tokens/s lus, 14,9 Go de VRAM (après correctif : avant, contexte impossible à créer) |
| Cœur, contexte 32K | déborde en mémoire partagée (291 t/s lus, 25,6 t/s écrits) tant que les autres programmes gardent 5,5 Go |
| Réflexe E4B Q8_0, 8K | 42 tokens/s écrits, 1 681 lus, 5,4 Go |
| `embryon essai --reflex` (mémoire, image, souvenirs, outils, pause GPU) | **7/7 réussis** (61 tokens/s) |
| `lora-test` E2B Vulkan | **échec** : la perte passe à NaN dès le 2e pas (indépendant du lr, de -fa, des modules ; aussi avec -ngl 0) ; lancé par `embryon`, l'outil meurt en 0xc0000409 au 1er pas, lancé seul il va au bout (adaptateur NaN) |
| `lora-test` cœur 26B | échec : `GGML_ASSERT(ctx->mem_buffer != NULL)` (RAM de 8 Go insuffisante) |
| `ecoute` Qwen3-ASR sur `eveil.wav` | échec : « Et mais toi Henri, quelle heure est-il » (ressemblance 0,33) |

Correctifs poussés : mode portable (scripts, fenêtres WebView2 dans EMBRYON_HOME, runner), cache SWA
limité à sa fenêtre + KV q8_0 (`engine.rs`), `evolution.ps1` (rustup sur stderr), CI sans censure en pause
(Jérémie garde Gemma 4 d'origine, 16/12).

**Reprise exacte** :
1. Rouvrir la fenêtre de suivi : `L:\Embryon\donnees\suivi.ps1` ; série de tests : `donnees\tests-carte.ps1`.
2. LoRA NaN : **corrigé**, voir « Enquête LoRA » ci-dessous.
3. Cœur en 32K : voir les mesures du 17/12 ci-dessous.
4. Puis : VOIX.cmd, EMBRYON.cmd (avatar, fenêtre), runner GPU (tâche planifiée, choix fait).

**Reprise du 17/12** : le PC a maintenant **16 Go de RAM à 3200 MHz** (2 barrettes vues, XMP actif). Le
plantage `GGML_ASSERT(ctx->mem_buffer != NULL)` du cœur ne s'est pas reproduit : son entraînement démarre.

**Pause depuis le 17/12 à 14 h 45, reprise prévue mardi 22/12 à 10 h (demande de Jérémie).** Rien ne tourne sur le PC.
À reprendre dans cet ordre :
1. Contexte du cœur : **mesuré le 25/12, voir plus bas** ; le défaut reste 8K dans le code. Anciennes mesures avec la mémoire presque remplie (lus / écrits, t/s) :
   8K 440 / 38,5 ; 16K 319 / 24,8 puis 160 / 21,7 ; 32K 190 / 30,0. Avec 2 048 tokens lus, de 8K à 32K : 829-883 / 35
   partout. Avec 512 tokens en 8K : 4 294 / 43. Mesures bruitées : 0 à 0,5 Go de VRAM libre, et d'autres programmes
   en prenaient (dwm 2,4 Go, Brave 0,75 Go, ProtonVPN 0,37 Go). Piste non vérifiée : débordement de la VRAM.
   Refaire avec ces programmes fermés, et avec des lots de 256.
2. Fenêtre et avatar (`EMBRYON.cmd`), en vérifiant que rien ne s'écrit hors de L:.
3. Voix avec micro (`VOIX.cmd`, il faut Jérémie). Le test sans micro est réussi (17/12) : 0 % d'erreurs de mots,
   réveil, voix étrangère rejetée, écho et interruption (2,32 s). Échec de Qwen3-ASR sur `eveil.wav` : pas repris.
4. Runner GPU (`RUNNER-GPU.cmd`, tâche planifiée).

**Longueur de conversation du cœur : mesurée le 25/12** (6900 XT, Brave fermé, ProtonVPN ouvert, bureau ≈ 1,5-1,8 Go).
`embryon bench --which core --ctx N --courbe 512,2048,…` ; la mesure de lecture d'avant était fausse (calcul Vulkan
asynchrone non attendu : les 3 000-4 294 t/s sont à oublier).

| Remplissage (tokens) | 512 | 2 048 | 4 096 | 8 000 | 12 000 | 16 000 | 24 000 | 32 000 |
|---|---|---|---|---|---|---|---|---|
| Lecture de la tranche (t/s) | 1 167 | 644 | 508 | 381 | 285 | 225 | 171 | 129 |
| Écriture (t/s) | 74 | 66 | 66 | 60 | 58 | 55 | 50 | 45 |

- Même vitesse en 8K, 16K et 32K à remplissage égal. 32K ne prend que ~370 Mo de plus que 8K (13 916 contre 13 548 Mo).
- **Cœur + bge-m3 + lecteur d'images, tous sur la carte : plantage** (0xC0000409, exception C++ non rattrapable en Rust)
  et pilote AMD tombé (25/12, 18 h 54). Ne pas relancer.
- **Réglage qui tient, recommandé** : cœur entier sur la carte en 32K, lots de 256, bge-m3 (`n_gpu_layers = 0`) et lecteur
  d'images (`use_gpu = false`) sur le processeur. Essai avec 28 324 tokens dans le contexte : 13 566 Mo pour Embryon,
  15 165 Mo pour la carte ; image lue en ~7 s (120 tokens), recherche d'un souvenir 0,5 à 1 s, écriture 27 t/s.
- Experts en RAM pour libérer la carte (32K) : 4 couches → −1,3 Go mais ~35 t/s ; 8 couches → −2,7 Go mais ~25 t/s. RAM libre
  presque nulle (6-49 Mo) : à éviter avec 16 Go.
- Non mesuré : avec Brave ouvert (le 17/12, il prenait ~0,75 Go).

**RAM et mmap (25/12, corrigé)** : avec le fichier du modèle projeté en mémoire (mmap), il ne restait que ~350 Mo de RAM
disponible (cache compris), en 16K comme en 32K : ~11 Go du GGUF restaient dans le programme. Sans mmap (`engine.rs`) :

| 32K, lots de 256, bge-m3 et lecteur d'images sur le processeur | Avec mmap | Sans mmap |
|---|---|---|
| RAM disponible, au plus bas | ~0,2-0,35 Go | **7,4 Go** |
| Recherche d'un souvenir | 472-1 041 ms | **36-50 ms** |
| Carte entière / Embryon | 15 165 / 13 566 Mo | 15 139 / 13 571 Mo |

- Écriture avec 28 324 tokens et une image : **43 t/s** sur une réponse longue. Les 27 t/s d'avant venaient de réponses
  trop courtes, qui comptaient la fin de lecture de l'image. Lots de 256 ou 512 : même écriture (47 t/s à 28 000).
- En lots de 512 et 32K, la carte est montée à 15 919 Mo (essai arrêté par la sécurité) : préférer 256.
- `taille_auto` a choisi 8K alors que 32K tient : seuils trop hauts, à revoir.
- Mémoire « validée » par Windows : 29,3 Go sur 32,7 (fichier d'échange automatique, sur F:). Brave ouvert : pas mesuré.
- **Après la correction du mmap, experts des N premières couches gardés en RAM** (32K, lots de 256 ; la ligne « Experts en
  RAM » ci-dessus date d'avant et sa RAM presque nulle venait du mmap) :

| Couches d'experts en RAM | Écriture à 3 000 tokens (t/s) | Écriture à 16 000 tokens (t/s) | Carte |
|---|---|---|---|
| 0 | 66 | 54 | référence |
| 1 | 43 | 37 | non noté |
| 2 | 42 | 39 | −0,7 Go |
| 4 | 37 | 32 | −1,35 Go |

**Fenêtre et images (25/12, branche de la PR 7)** :
- Fenêtre et avatar ajoutent ~0,6 Go sur la carte. Cœur entier, 16K, lots de 512 et fenêtre : 15 707 Mo, arrêté par la
  sécurité. Avec 4 couches d'experts en RAM, 16K et lots de 256 : ~14,4 à 14,7 Go, pointe à 15,24 Go après 3 h 40 d'usage.
- Image d'écran complète : 1 121 tokens et 124 s sur le processeur ; limitée à 280 tokens, 21 s et le texte reste lu. Sur la
  carte, avec 8 couches d'experts en RAM : 32 s, et 2,8 s avec la limite.
- Création du coffre, discussion, Stop (22 ms) puis reprise : réussis, dans un dossier d'essai isolé. Aucun fichier nommé
  Embryon trouvé hors de L: ; seuls les caches graphiques d'AMD et de Windows ont changé, ils servent à tous les programmes.
- **Impossible de couper Embryon à la voix sans empreinte vocale** (lu dans le code) : `check_barge_in` et `on_speech`
  ignorent toute parole pendant qu'elle parle. Stop et Échap n'agissent plus une fois le texte fini. À corriger avec la PR 7.
- Pas encore vérifié : lancement par `EMBRYON.cmd`, longue conversation et résumés, vidéo créée par Embryon.

**Qwen4-35B-A3B face à Gemma (accepté par Jérémie le 25/12, pas encore mesuré)** : versions d'origine seulement, dans
`donnees\tests\qwen4` (28 Go, SHA-256 vérifiées) : poids IQ3_XXS 15,54 Go, lecteur d'images 0,90 Go, table de n-grammes
IQ4_NL 11,52 Go. La table se lit à la demande sur le SSD, même sans mmap (d'après le code du moteur). Il faut
toute la carte : fenêtre fermée, puis `donnees\tests\serie9.ps1`. Embryon garde Gemma tant que Jérémie n'a pas choisi.


**Enquête LoRA (17/12) : cause trouvée et corrigée.** Sur le pilote AMD, `tanh()` renvoie NaN pour de
grandes entrées (jusqu'à 37 observé ici). Cela touchait `gelu_back.comp` (premier NaN observé) et
`geglu_back.comp` (même défaut). Correctif : entrée bornée à ±15, dans
`scripts/correctifs/qvac-fabric-tanh-amd.patch`, appliqué par `installer.ps1`. Pas encore signalé en amont.
- Avant : E2B et E4B passaient à NaN juste après la 1re perte. Après : E2B 8,63 → 4,79 en 12 pas ; E4B 5,40,
  4,28, 4,29, 4,00, 4,72 (5 pas).
- **`embryon lora-test` réussi (3/3)** sur E2B, réglages par défaut (3 passes, 694 s) : le mot de passe exact est
  donné aux trois questions, le modèle de base ne le connaît pas. Validation : perte 0,35, 90 %.
- Avant cela, deux écarts de format faisaient échouer le test (0/3) alors que l'expert apprenait bien :
  1. Embryon ouvrait chaque réponse par une pensée vide, ce que le modèle officiel d'E2B et d'E4B ne fait pas.
     Corrigé dans `chat.rs`, d'après le modèle de conversation du GGUF (0/3 → 1/3 sans réentraîner).
  2. QVAC Fabric entraînait sans le BOS, et sans la pensée vide du 26B. Corrigé par
     `scripts/correctifs/qvac-fabric-format-gemma4.patch` (→ 3/3 après réentraînement). La partie 26B n'est pas testée.
- Le plantage 0xc0000409 ne s'est pas reproduit ; pas expliqué.
- `test-backend-ops` ne voit pas ce bug : il n'essaie pas de grandes entrées sur GELU_BACK.
- Cœur 26B après correctif : pertes finies (5,71, 4,84, 4,49, 4,05, 4,39), environ 2 min par pas, soit plus d'une
  heure par passe de 47 exemples (contexte 256, rang 8). `lora-test` complet non lancé sur le cœur : s'il réussit,
  il crée `coeur-entrainable.txt` et fait du cœur la base des experts, ce qui serait trop lent.

## Protection des données (25/12, audit étape 3, branche `claude/project-thread-jl8ech`)

| Point de l'audit | Fait |
|---|---|
| S10, F5 Rust | `rustc` donne d'abord la liste de ce qu'il lit (`--emit=dep-info`) ; tout fichier ou variable hors du projet = programme refusé, sans citer l'erreur. Sorties lues pendant la compilation. |
| E12 langages appris | Compilateur : programme du dossier installé seulement, empreinte SHA-256 obligatoire, environnement vidé, commande montrée sur la carte. Limite : il tourne encore hors du bac à sable, et un programme pourrait lui faire lire un fichier du PC ; la carte le dit. |
| S1 envois | Après un clic ou une saisie d'Embryon, les envois en arrière-plan demandent l'accord (une fois par destination et par page) ; balises coupées ; cadres d'autres sites compris. Non couverts : WebSocket et données glissées dans une adresse. |
| S2 réseau local | PC et réseau de la maison fermés à Embryon (nom, DNS, redirection, cadre). Exceptions : `[navigateur] adresses_locales`. |
| M6 sauvegarde | `Memory::sauvegarder_si_due` : copie chiffrée vérifiée dans `sauvegardes/` (7 récentes + une par mois, 6 mois). Deuxième copie facultative (`[memory] copie_sauvegardes`, Proton Drive de Jérémie : `S:\My files`), 3 gardées ; `coffre --restaurer derniere --depuis DOSSIER`. |
| S6 experts | Experts tirés des conversations scellés (`crates/embryon-runtime/src/scelles.rs`) ; rapports sans citation ; restes d'une séance coupée effacés. En clair pendant l'entraînement seulement (l'outil lit un fichier). |
| X1, X2 portable | `scripts/windows/portable.cmd` : TEMP, Rust et FFmpeg dans `donnees`. |

Les appels à `sauvegarder_si_due` et `scelles::charger_lora` dans `agent.rs` sont faits dans la PR 7.

**Reste** : essai du mode portable et du navigateur sur le PC de Jérémie.

## Phase 1 — Fondations

| Élément | État |
|---|---|
| Workspace Rust (`embryon-core`, `embryon-llm`, `apps/embryon`) | fait |
| llama.cpp Vulkan depuis Rust (`llama-cpp-2` 0.1.161, feature `vulkan`) | fait, compilé |
| Discussion au format Gemma 4 (`embryon chat`) | fait, format vérifié par test unitaire |
| Mesure de vitesse (`embryon bench`) | fait |
| Test LoRA (`embryon lora-test`, via QVAC Fabric `llama-finetune-lora`) | fait |
| Installation Windows en un clic (`INSTALLER.cmd`, `TESTER.cmd`) | fait, installé sur le PC de Jérémie (mode portable) |
| CI Linux (fmt, clippy, tests) | verte |
| CI Windows (compilation Vulkan exacte + `embryon info` sur Lavapipe) | verte |
| CI test LoRA Gemma 4 (fumée Vulkan Lavapipe + test complet processeur) | à lancer (commit avec `[lora]`) |
| Runner GPU auto-hébergé (`RUNNER-GPU.cmd`) + job CI `gpu-6900xt` | fait, pas encore installé |
| Mesures réelles sur la RX 6900 XT | faites à la main (sections ci-dessus) |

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

## Phase 3 — Voix (fil parallèle, branche `claude/project-thread-rmrbxw`)

Développée en parallèle des phases 1-2, dans sa propre bibliothèque `crates/embryon-voice` et son
programme `apps/embryon-voix` (double-clic : `VOIX.cmd`). Tout hors ligne, sur le processeur :
le GPU reste au cœur Gemma 4.

| Élément | État |
|---|---|
| Moteur : sherpa-onnx 2.0.4 (ONNX Runtime), en DLL (voir « Choix ») | fait |
| Écoute : Silero VAD + Parakeet TDT 0.6B v3 (25 langues dont le français, ponctuation) | fait, testé : 0 % d'erreur sur les phrases test, ~0,1 s de calcul par seconde de parole |
| Ancienne voix (secours, `moteur = "supertonic"`) : Supertonic 3 (MIT), voix féminine douce **F5** par défaut, phrase par phrase pendant que le modèle écrit | fait, ~0,3 s de calcul par seconde de parole |
| **Voix (2026-12-25, choisie par Jérémie à l'écoute)** : Pocket TTS de Kyutai, modèle français, voix « Estelle » (`crates/embryon-pocket`, copie de la version Rust officielle de pocket-tts, MIT ; poids CC BY 4.0, voix CC0 ; ~230 Mo) ; Supertonic prend le relais si Pocket ne se charge pas | fait ; auto-test : premier son ~0,1 s, ~0,35 s de calcul par seconde de parole sur 4 cœurs, toutes les vérifications passent |
| Réveil « Réveille-toi Embryon » : reconnu dans la transcription (comparaison phonétique tolérante), demande dans la même phrase acceptée | fait, testé |
| Mise en veille (« dors », « mets-toi en veille », « au revoir »…) et après 60 s d'inactivité | fait, testé |
| Empreinte vocale : WeSpeaker ResNet34, 5 phrases à lire, stockée chiffrée dans le coffre (`meta` `empreinte_vocale`) ; voix étrangères ignorées et non transcrites | fait ; test : utilisateur 0,80, autre voix 0,15, seuil 0,5 |
| Annulation d'écho : WebRTC AEC3 en Rust pur (`sonora`), référence = ce que joue le haut-parleur | fait ; test : −33 à −45 dB |
| Interruption (barge-in) : fenêtre de 1,5 s jugée toutes les 0,25 s par l'empreinte, seuil 0,4 | fait ; test voix mêlées (écho à −10 dB) : 1,7 à 2,4 s |
| Conversation duplex avec l'agent (`embryon-voix converser`, mémoire et charte comprises) | fait, non testé avec micro réel |
| `embryon-voix auto-test` : scénario complet sans micro (voix de synthèse) | fait ; job CI `voix-windows` |
| Déverrouillage : **décidé par Jérémie (2026-12-15) : mot de passe au démarrage, puis la voix** (déjà le fonctionnement de `converser`) | fait |

### Variante par llama.cpp (Qwen3-ASR, `embryon ecoute`), apportée par le fil des phases 1-2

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

Les deux voies coexistent : `embryon-voix` (sherpa-onnx, processeur) est la voix complète ; Qwen3-ASR
(GPU, même ggml que le cœur) reste une alternative à comparer sur le PC de Jérémie. Les modules légers
`vad`, `wake`, `resample`, `micro` de cette variante vivent dans `crates/embryon-voice` (sans moteurs).

**Prochaine étape exacte (voix)** :
1. ~~Vérifier le job CI `voix-windows` après la fusion de Ninja/AVX2~~ : fait, toute la CI de la PR #2 est verte
   (bd1f4f6, 2026-12-15) et la PR est fusionnable.
2. Sur le PC de Jérémie : `VOIX.cmd` (modèles, empreinte, conversation) ; régler `speaker_threshold`,
   `barge_in_threshold` et le délai d'interruption avec son vrai micro.
3. Fenêtre Tauri (bouton micro, voyant d'écoute) : pris en charge par le fil phase 4 (PR #3) avec
   `VoiceSession` d'embryon-voice tel quel.
4. Pistes : interruption plus rapide (sortie linéaire de l'AEC), mot d'éveil dédié (rustpotter) si le
   processeur chauffe en veille, voix personnalisée.
5. Pocket TTS sait parler au fil du calcul (`Synthesizer::speak_stream`) : à brancher dans `session.rs`
   (fil de l'audit, qui modifie ce fichier) pour que la première phrase parte plus tôt, et lire 2 à 3
   phrases d'un seul tenant pour une intonation plus naturelle. Comparaison des voix (25/12) :
   https://claude.ai/artifact/81ERr9wt3DfcYW9En3G7Y7

## Phase 4 — Perception et actions (fil parallèle, branche `claude/project-thread-yusgrr`)

Basée sur la branche de la voix (PR #2), avec la dernière version des phases 1-2 fusionnée.
Tout est dans deux bibliothèques à part, branchées dans la fenêtre (`EMBRYON.cmd`).

| Élément | État |
|---|---|
| Appels d'outils au format natif de Gemma 4 (`crates/embryon-llm/src/tools.rs` : `<\|tool>declaration…`, `<\|tool_call>call:…`, `<\|tool_response>response:…`), repris du modèle Jinja officiel ; la réponse continue dans le même tour, images comprises | fait, testé (format) ; essai réel : étape 4 de `embryon essai` |
| Boucle d'outils dans l'agent (`spawn_with_tools`, 12 appels max par réponse) et journal d'activité chiffré dans le coffre (table `journal` : pages visitées, outils, validations, capteurs, accessoires) | fait |
| Validations demandées à Jérémie (`embryon_core::Approbations`) : carte Accepter/Refuser dans la fenêtre, refus au bout de 5 min | fait, testé |
| **Navigateur intégré** (décidé par Jérémie le 2026-12-15) : onglet WebView2 (moteur Chromium de Windows, mis à jour par Microsoft) incrusté dans la fenêtre d'Embryon, à côté du chat, comme le navigateur de l'app Claude. Profil à part (`%LOCALAPPDATA%\Embryon\navigateur`), sites sans accès au micro/caméra/position ; Jérémie peut cliquer et taper dedans (Embryon le voit et lui laisse la main) | fait ; compile pour Windows à vérifier en CI ; essai réel sur le PC de Jérémie |
| **Shields** (`shields.rs`) : moteur de blocage de Brave `adblock-rust` (MPL-2.0) + listes de Brave (EasyList, EasyPrivacy, uBlock Origin, listes Brave) ; requêtes bloquées avant envoi, éléments masqués (CSS cosmétique), compteur 🛡 | fait, testé ; ~147 000 règles chargées en 90 ms, ~3 µs par requête |
| Pilotage par le protocole DevTools, client écrit à la main (`cdp.rs`, WebSocket locale 127.0.0.1 uniquement) | fait |
| Lecture en texte nettoyé (readability via `dom_smoothie`, sinon page entière sans scripts), découpée en parties ; éléments cliquables numérotés | fait, testé |
| Garde : connexion, achat, envoi de formulaire, téléchargement de programme → validation ; sites interdits ; formulaires envoyés par la page elle-même interceptés (`Fetch`) ; fenêtres surgissantes ramenées dans l'onglet | fait, testé |
| Outils de l'agent : `chercher_web`, `ouvrir_page`, `lire_page`, `cliquer`, `ecrire`, `page_precedente`, `defiler`, `voir_page` | fait |
| **Perception** `crates/embryon-perception` : interrupteurs + voyants (micro allumé par défaut, écran/caméra/accessoires coupés) ; si Embryon a besoin d'un capteur coupé, il le demande pour cette fois | fait, testé |
| Écran (`xcap`), caméra (`nokhwa`, Media Foundation, JPEG décodé en Rust), accessoires (USB `nusb`, audio `cpal`, écrans, caméras) avec alerte branché/débranché ; images gardées en mémoire vive seulement | fait, compile pour Windows ; capture d'écran testée en CI Windows |
| **Voix dans la fenêtre** (`apps/embryon-ui/src/voix.rs`) : interrupteur « micro » = session vocale de la phase 3 (`VoiceSession` : réveil « Réveille-toi Embryon », empreinte vocale lue dans le coffre via `Request::Meta`, réponses lues à voix haute, interruption) ; état affiché dans l'en-tête ; `EMBRYON.cmd` met les DLL sherpa-onnx à côté de l'exécutable | fait, compile ; à essayer avec le vrai micro |
| **Vision en direct** (bouton 👁, demandée par Jérémie) : la caméra reste ouverte (`FluxCamera`), l'image la plus récente (rafraîchie toutes les `vision_directe_s` = 2 s) part avec chaque message tapé ou dit ; couper la caméra la coupe | fait, compile pour Windows ; à essayer sur le PC. Pas encore de commentaires spontanés (ce serait le GPU occupé en continu) |
| **Empreinte digitale Windows Hello** (`apps/embryon-ui/src/hello.rs`, choix de Jérémie) : seulement si un lecteur d'empreinte est branché et configuré dans Hello (WinBio + `UserConsentVerifier`). Alors mot de passe puis empreinte au démarrage (3 essais, sinon la fenêtre se ferme ; rien n'est montré ni écouté avant), et « Accepter » une validation demande le doigt. Sans lecteur : mot de passe puis empreinte vocale. Contrôle d'accès en plus : la clé du coffre reste dérivée du mot de passe ; Windows propose aussi le code PIN en secours | fait, compile pour Windows (module seul) ; à essayer sur le PC avec un lecteur |
| **Bac à sable de code** `crates/embryon-sandbox` : Python (CPython compilé en WebAssembly/WASI, builds de B. Cannon, développeur de CPython) exécuté par wasmtime (Bytecode Alliance) : pas de réseau, seuls la bibliothèque Python (lecture seule) et un dossier de travail effacé après coup, 20 s et 512 Mo maximum, sortie capturée. Outil `executer_python`. Installé par `scripts/windows/bac-a-sable.ps1` (INSTALLER) | fait ; isolation testée (modules de test) ; essai Python réel dans le job `perception-windows` |
| **Création et retouche d'images et de vidéos** `crates/embryon-images` + `apps/embryon-ui/src/creation.rs` : stable-diffusion.cpp (MIT, Vulkan) lancé à part (`sd-cli`, sa copie de ggml ne doit pas cohabiter avec celle de llama.cpp). Modèles Apache 2.0 : Z-Image-Turbo (images), FLUX.2 klein 4B (retouche d'une photo jointe ou de la dernière image créée), Wan 2.2 TI2V 5B (vidéo 1-5 s, 480p, depuis un texte ou une image), Wan 2.1 VACE 1.3B (vidéo jointe transformée). Outils `creer_image`, `retoucher_image`, `creer_video`, `retoucher_video` ; résultats montrés dans la discussion (WebM pour les vidéos) avec « Enregistrer ». **Décidé par Jérémie (2026-12-16) : Gemma quitte la carte graphique pendant la création** : les outils mettent le travail en file (`ToolBox::travaux_gpu`), l'agent répond, sauve l'état de la conversation (cache KV, en mémoire vive), décharge le modèle, crée, recharge et restaure. Installé par `scripts/windows/images.ps1` (~20 Go, FFmpeg pour lire les MP4) | fait, compile ; pause testée par `embryon essai` (étape 4) ; noms des modèles vérifiés en CI ; création réelle à essayer sur le PC |
| **Accessoires autonomes** (demandé par Jérémie le 2026-12-16 : pas de code par appareil ; Embryon *voit* tout dès le départ mais n'agit qu'à sa demande, sans jamais rien casser) : découverte en lecture seule (`decouverte.rs` : Bluetooth LE via btleplug, réseau local mDNS + SSDP/UPnP, ports série, USB ; outil `decouvrir_appareils`) ; courtier matériel (`courtier.rs`) = seules portes vers un appareil : HTTP vers des adresses privées uniquement (ni Internet ni la machine elle-même), port série, clé USB (lister, lire, ranger par plan de déplacements vérifié, journalisé et annulable ; rien n'est supprimé ni écrasé) | fait, testé (Linux) ; outils `appareil_http`, `appareil_serie`, `cles_usb`, `cle_lister`, `cle_lire`, `cle_ranger`, `cle_annuler` : accès à un appareil autorisé une fois par session, chaque action qui modifie confirmée avec son détail |
| **Sons ambiants** (`apps/embryon-ui/src/sons.rs`, outil `ecouter_sons`) : CED mini (Apache 2.0, AudioSet, 527 catégories) via sherpa-onnx, hors ligne ; écoute 1-10 s à la demande, rien n'est gardé. Installé par `scripts/windows/sons.ps1` | fait, testé sur les 13 extraits du modèle (chat, chien, sirène, détecteur de fumée, musique…) ; essai en CI Windows |
| **Documents bureautiques** (audit du 16/12, point 2) `crates/embryon-medias` : Word (.docx), PowerPoint (.pptx, avec notes), OpenDocument (.odt, .odp), EPUB (sans DRM), classeurs (.xlsx, .xls, .xlsb, .ods via calamine) → texte pour la base de savoir, comme les PDF (glisser-déposer ou trombone) | fait, testé sur de vrais fichiers (LibreOffice, openpyxl, python-pptx) |
| **Comprendre une vidéo ou un son joint** (outil `comprendre_media`, `apps/embryon-ui/src/medias.rs`) : FFmpeg extrait 1 à 8 images clés réparties sur la durée (regardées par Gemma) et la piste son (20 min max), transcrite par Parakeet par tranches de 25 s et dont les sons sont reconnus (CED) par tranches de 10 s, tout horodaté | fait ; extraction testée (vidéo et MP3 de synthèse) ; essai réel sur le PC |
| **Humeur** (audit point 8 ; décidé par Jérémie le 16/12 : pas de modèle d'émotion, comparer à ses habitudes ; s'adapter à ce qui est disponible) : `apps/embryon-ui/src/humeur.rs`. Écrit : longueur, ponctuation, émojis, majuscules, temps de réponse ; **frappe en direct** dans le champ de saisie de la fenêtre seulement (durée, pauses, effacements, passages tapés puis effacés). Voix : hauteur, variation, volume, débit (`embryon-voice/src/prosodie.rs`, nouvel événement `VoiceEvent::Prosody`). Visage : image de la caméra si elle est allumée. Moyennes glissantes gardées chiffrées dans le coffre (`habitudes_humeur`, via `Request::SetMeta` réservé aux clés `habitudes_`) ; seuls les écarts nets (après 8 mesures) sont ajoutés au message comme indices, avec consigne de tact | fait, testé |
| Boutons 🖥 / 📷 : Jérémie joint une capture de son écran ou une photo à son message | fait |
| Contrôle CI « seul le navigateur va sur Internet » : aucun client HTTP dans `embryon`, `embryon-fenetre`, `embryon-voix` (le courtier matériel parle HTTP au réseau local seulement : adresses privées vérifiées, boucle locale et Internet refusés, testé) | fait (job `rust-linux`) |
| Listes des Shields : téléchargées par `INSTALLER.cmd`, rafraîchies par `EMBRYON.cmd` si elles ont plus de 3 jours (`scripts/windows/filtres.ps1`) ; l'app elle-même ne fait aucun appel HTTP | fait |

**Choix faits** :
- Jérémie (2026-12-15) : garder le client DevTools maison ; navigateur intégré WebView2 + Shields de Brave
  plutôt que piloter un Brave externe ou embarquer CEF. Seul le runtime WebView2 de Microsoft est fermé
  (basé sur Chromium libre). Limites connues face au vrai Brave : pas de brouillage d'empreinte
  (« farbling »), pas de scriptlets uBlock.
- Une recherche tapée dans le champ de recherche d'un site est un envoi de formulaire : elle demande
  validation. L'outil `chercher_web` passe par l'adresse de Brave Search, sans formulaire.
- Le journal de navigation d'Embryon est dans le coffre chiffré ; le profil WebView2 (cookies) est protégé
  par Windows comme un navigateur normal.
- Les tests de bout en bout pilotent Chrome/Edge lancés à part (`externe.rs`), même moteur et même
  protocole que l'onglet WebView2.

**Prochaine étape exacte (phase 4)** :
1. ~~CI~~ : toute verte au 2026-12-16 (4b4f1ae), essai-agent compris (pause de la carte graphique).
2. Sur le PC de Jérémie : `EMBRYON.cmd`, demander « cherche … sur le web », « regarde mon écran » ;
   vérifier la caméra et la liste des accessoires.
3. Fait depuis : voix dans la fenêtre, vision en direct, Windows Hello, bac à sable Python, images.
   Puis : retouche photo, vidéo, pause de Gemma pendant la création (décidée par Jérémie).
   Puis : accessoires autonomes (découverte, courtier matériel, clé USB) et sons ambiants.
   Home Assistant : Jérémie n'en a pas (2026-12-16). Option : commentaires spontanés de la vision en direct.

## Phase 5 — Évolution autonome (fil parallèle, branche `claude/project-thread-cwl5c5`)

Basée sur la branche de la phase 4 (PR #3). Logique dans `crates/embryon-evolution` (sans llama.cpp,
testable sans modèle) ; exécution avec le vrai modèle dans `crates/embryon-runtime/src/evolution.rs`.

**Principe** : pendant les temps morts (la nuit, fenêtre ouverte, coffre ouvert, 30 min sans message,
une fois par jour), Embryon s'entraîne puis **crée, affine, fusionne, reconstruit ou retire** ses
experts (adaptateurs LoRA, QVAC Fabric en Vulkan). Il n'apprend **que du vérifié**, et une nouvelle
version n'est gardée **que si elle bat l'ancienne au banc de tests** sans faire oublier le reste.
Il s'arrête dès que Jérémie revient (tout message lève un drapeau d'arrêt).

| Élément | État |
|---|---|
| Exemples vérifiés (`exemple.rs`) : chaque exemple garde ce qui le vérifie (Jérémie, tests exécutés, source fiable ; « rappel » = anti-oubli seulement) ; format JSONL de Fabric | fait, testé |
| Registre des experts (`registre.rs`, `experts/registre.json`, écriture atomique) : versions, score vs modèle de base, statut actif / en sommeil / retiré, retour à la version précédente, journal des décisions | fait, testé |
| **Code d'abord** (`code.rs`, priorité de Jérémie) : MBPP (CC BY 4.0, découpage officiel : test = banc, train = apprentissage) et HumanEval (MIT, banc seulement) ; une solution n'est juste que si « solution + tests » s'exécute sans erreur dans le bac à sable | fait ; **1136/1138 solutions de référence passent** nos programmes de test (les 2 autres sont des tâches MBPP cassées, écartées) |
| S'exercer (`pratique.rs`, « expert iteration » : STaR / ReST / RFT) : réponse gloutonne, puis 3 essais variés, puis correction à partir du message d'erreur ; seules ses propres solutions qui passent les tests deviennent des exemples | fait, testé ; essai réel en CI (`essai-agent`) |
| Tri du jour (`tri.rs`) : avis 👍 / 👎 de Jérémie (correction facultative) → **faits dans la mémoire, savoir-faire en exemples** par domaine ; secrets jamais appris ; réponse sans avis jamais apprise | fait, testé ; tables `avis` et `exemples` dans le coffre chiffré |
| Entraînement (`entrainement.rs`) : création, affinage depuis l'adaptateur en service (lr plus bas), fusion (union des exemples), reconstruction pour un nouveau modèle de base ; **anti-oubli** = 50 % d'anciens exemples + ~10 % de réponses du modèle de base à des questions générales ; données écrites en clair seulement le temps de l'entraînement | fait, testé (composition) ; entraînement réel : job GPU |
| Banc (`banc.rs`) : code = pass@1 sur exercices jamais appris ; autres domaines = vraisemblance de réponses vérifiées mises de côté (1 sur 8) ; anti-oubli = perte sur les questions générales (+5 % max) ; perte calculée par llama.cpp (`ChatSession::perte`) | fait, testé (décisions) |
| Plan de la nuit (`nuit.rs`) : exercices de code → tri → reconstruire → affiner (code d'abord) → créer → fusionner (vecteurs moyens proches) → retirer (en sommeil et inutilisé 60 j) ; 3 entraînements max | fait, testé |
| Aiguilleur (`aiguilleur.rs`) : par message, choisit l'expert actif fait pour le modèle chargé (mots-clés, signes de code, sens) ; affiché sous la réponse | fait, testé ; branché dans l'agent |
| Nouveau modèle de base (`modele_base.rs`) : proposé à Jérémie seulement s'il gagne au code sans perdre ailleurs, tient en VRAM et reste rapide ; jamais d'office | fait (décision) ; mesure à brancher |
| **Expérience de chaque échange** (`experience.rs`, demandé par Jérémie) : les réponses non notées sont jugées d'après la suite (ce qu'il dit ensuite) ; **compactage au fil de la journée** (idée de Jérémie) : à chaque message, l'échange précédent est rangé avec le signal lu dans ses mots (table `experiences`, aucun calcul du modèle) ; la nuit, seuls les échanges avec un signal sont relus. Exemple seulement si ses mots confirment (ou contiennent la correction), sinon leçon en mémoire ; la note explicite prime | fait, testé |
| **Rust** (`rust.rs`) : `rustc --target wasm32-wasip1` puis exécution dans le bac à sable wasmtime ; exercices MultiPL-E (HumanEval et MBPP traduits, avec tests) ; expert `code-rust` ; exercices de la séance partagés entre langages | fait ; isolation testée (disque refusé, boucle arrêtée) ; vrais exercices en CI |
| **Comprendre du code long** (`comprehension.rs`, demandé par Jérémie) : « prédire la sortie » (CRUXEval, Meta, MIT : 800 fonctions, moitié banc / moitié apprentissage, vérifié par `assert f(x) == prédiction`) et « retrouver le bug » : fichier de `fichier_fonctions` (16) fonctions de référence qui passent leurs tests, une mutation glissée (`<`→`<=`, `and`→`or`…) qui les fait échouer ; réponse = fonction corrigée, remise dans le fichier et retestée ; un sur deux montre le test qui échoue (débogage) | fait ; 800/800 sorties CRUXEval et 6/6 bugs vérifiés (Linux) |
| **Apprendre seule un langage** (`langages.rs`, `embryon-runtime/src/apprentissage.rs`, demandé par Jérémie) : Embryon cherche sur le web un interpréteur ou compilateur open source en WebAssembly WASI et les exercices MultiPL-E du langage, rédige une **recette** (TOML, contrôlée : https seulement, chemins sûrs, deux programmes d'essai) et appelle l'outil `apprendre_langage` ; **carte d'accord de Jérémie avant tout téléchargement** ; `scripts/windows/langage.ps1` (embarqué) télécharge, relève/vérifie le SHA-256, extrait, range les exercices `appris-<id>-*.jsonl` ; deux essais (un programme doit réussir, l'autre échouer) sinon le langage n'est pas gardé ; ensuite exercices de la nuit, expert `code-<id>`, outil `executer_code` | fait ; mode compilateur testé avec rustc ; JavaScript (QuickJS-ng `qjs-wasi.wasm`, MIT) testé en CI Linux et installé de bout en bout en CI Windows (`config/langage-exemple.toml` : 558 exercices, 1er essai 66,7 % sur 6 exercices avec Gemma 4 E2B sur processeur) |
| **Initiative** (demandé par Jérémie) : chaque demande compte les langages cités qu'Embryon ne sait pas exécuter (`Besoins`, coffre) ; la nuit, si l'un revient ≥ 5 fois sur ≥ 2 jours, elle décide de le proposer ; à la réponse suivante elle le propose en une phrase (au plus tous les 14 jours par langage) ; si Jérémie accepte, elle cherche la recette | fait, testé |
| **Veille de nuit, personnalité curieuse** (`veille.rs`, demandé par Jérémie) : invite système d'Embryon « curieuse » ; avant la séance, modèle encore chargé, elle relit les échanges depuis la dernière veille, choisit ≤ `veille_sujets` (3) sujets qu'elle connaît mal (hors vie privée, santé, personnes nommées ; pas un sujet déjà creusé depuis 30 jours), se renseigne avec le navigateur **en lecture seule** (chercher_web, ouvrir_page, lire_page ; tout autre outil refusé), écrit une fiche sourcée adaptée à ce qu'elle sait de Jérémie, rangée dans la base de savoir (`veille:<sujet>`) ; le lendemain, un mot dans la première réponse si c'est utile | fait, testé (logique) ; essai réel sur le PC de Jérémie |
| **Tâches de fond confiées** (`taches.rs`, audit) : outils `confier_tache` (une fois, toutes les N h, chaque jour, chaque semaine), `lister_taches`, `annuler_tache` ; gardées dans le coffre ; faites seule après 5 min sans message (fenêtre ouverte), en lecture seule sur le web ; elle ne prévient que s'il y a du nouveau (compte rendu + fiche `tache:<n>`) | fait, testé (planification) |
| **Revoir sa propre charte** (`charte.rs`, audit) : la nuit, à partir des leçons du jour, elle propose au plus une règle à ajouter ou retirer, seulement dans la section « Ce que j'ai appris de nos échanges » ; essai au banc (perte de ses bonnes réponses vérifiées −1 % au moins, questions générales +3 % au plus) ; proposée le lendemain ; outil `modifier_charte` (carte d'accord), `revenir_charte` (20 versions gardées) | fait, testé (logique) |
| **Se documenter sur des sources libres** (audit) : pendant la veille et les tâches, les pages lues sur des sources libres (Wikipédia et projets Wikimedia, MDN, docs Python et Rust, arXiv, Gutenberg, Read the Docs, OpenStreetMap) sont rangées en entier dans la base de savoir, avec adresse et licence | fait, testé (reconnaissance des sources) |
| **Générer une application** (`projets.rs`, audit) : outils `ecrire_projet` (plusieurs fichiers, dans `projets/<nom>` seulement, chemins contrôlés) et `tester_projet` (Python à plat avec imports entre fichiers, Rust `main.rs` + modules compilé en WebAssembly, ou langage appris) ; elle corrige jusqu'à ce que ses tests passent | fait, testé (écriture, Rust multi-fichiers ; Python multi-fichiers en CI Windows) |
| Charte : ajout de « curieuse », « autonome », « juste » (demandes du 1er message) | fait |
| **Sans censure : reporté à la fin du projet** (Jérémie, 2026-12-25 : « on oublie le décensurage, ça sera plus tard une fois tout prêt et fini ») : Embryon garde Gemma d'origine, `sans_censure = false`, rien n'est téléchargé ni comparé, la charte n'a pas le paragraphe « franc-parler ». Le code de comparaison (`embryon sans-censure`, `scripts/windows/sans-censure.ps1`) reste, inactif. Plan retenu pour la reprise : section « Sans censure : plan retenu » ci-dessous | en pause |
| Commandes : `embryon langage [--installer recette.toml] [--essayer id] [--executer id fichier]` | fait |
| Commandes : `embryon evoluer [--coffre] [--exercices N] [--banc N] [--sans-entrainement] [--essai]`, `embryon experts [--retirer X] [--revenir X] [--journal]` ; rapports dans `experts/rapports/` | fait |
| Fenêtre : 👍 / 👎 sous chaque réponse (+ bonne réponse), séance seule la nuit, résumé au retour | fait, compile en CI |
| Exercices installés par `scripts/windows/evolution.ps1` (INSTALLER) | fait |

**Base des experts (décidé par Jérémie le 2026-12-16)** : le cœur 26B-A4B si la carte sait l'entraîner,
sinon le réflexe E4B. Le job GPU lance d'abord `lora-test` sur le cœur (`--ctx 256 --rank 8`) ; s'il
réussit, il écrit le témoin `experts/coeur-entrainable.txt` et `Config::evolution_base` choisit le cœur
(les experts servent alors dans chaque discussion). Sinon : E4B (puis E2B s'il manque). `[evolution] base`
force un autre choix.

**Second niveau (décidé par Jérémie le 2026-12-16 : il existe dans tous les cas)** : Gemma 4 E4B a ses
propres experts, dans un registre à part (`experts/second-niveau/`), entraînés chaque nuit à partir des
mêmes exemples vérifiés (`Config::evolution_bases` : cœur s'il est entraînable, 60 % du temps, puis E4B).
Après sa séance, le second niveau mesure chacun de ses experts contre le cœur (avec l'expert du cœur
pour ce sujet s'il en a un) au même banc, et l'écrit dans `registre.delegations` (re-mesuré à chaque
nouvelle version ou tous les 7 jours). Dans la discussion, l'aiguilleur choisit parmi les experts du cœur
et ceux d'E4B qui le battent d'au moins 2 points : pour ces sujets, E4B + expert répond à la place du
cœur (12 derniers messages de la conversation, charte sans outils ; pas pour une image), et l'échange est
montré au cœur au message suivant. E4B tourne sur le processeur par défaut (`[evolution] delegation_ngl
= 0`, la carte est prise par le cœur). Sous la réponse : « expert (second niveau E4B) ».

**Prochaine étape exacte (phase 5)** :
1. CI : vérifier `rust-linux` (1138 exercices), `perception-windows` (exercices dans le bac à sable),
   `essai-agent` (séance réelle sur processeur, commit avec `[essai]`).
2. Sur le PC de Jérémie (job `gpu-6900xt`) : cycle complet `evoluer --essai` (entraînement Vulkan de
   code-python, banc avant/après) et essai LoRA du cœur → choisir la base des experts.
3. Ensuite : allonger les fichiers « retrouver le bug » quand le score dépasse 60 % ; les autres
   langages viennent d'Embryon elle-même (recette + accord de Jérémie) ; étendre l'initiative à
   d'autres capacités (pas seulement les langages) ; vecteur moyen des questions par expert (bge-m3) ; mesure des
   modèles candidats ; déléguer à E4B + expert si le cœur ne s'entraîne pas.

### Apprendre avec ce qui existe en ligne (Jérémie, 25/12 : « ce qu'il y a de plus poussé »), PR 6

Mesure réparée d'abord (audit) :
- **E13** : marque tirée au hasard affichée après le dernier test ; un programme qui s'arrête avant
  (`sys.exit(0)`, `os._exit(0)`, `process::exit`) est faux. Un langage appris la donne par `afficher` dans sa recette.
- **E14** : « que renvoie f(x) ? » n'accepte qu'une valeur (`ast.literal_eval`).
- **E1** : version gardée seulement si elle gagne nettement plus d'exercices qu'elle n'en perd, exercice
  par exercice (test des signes exact, risque 5 %), plus la marge de 1 %.
- **E16** : banc de 150 exercices tiré à neuf chaque nuit (les mêmes pour toutes les versions de la nuit).
- **Examen final** (fil « tests exigeants », dossier `exercices/examen/` à lui) : HumanEval, MBPP 11-510 et
  leurs traductions MultiPL-E sont en `Partie::Examen`, jamais appris ni utilisés la nuit. Tout exercice
  qui partage 13 mots d'affilée avec l'examen est écarté (`decontamination.rs`). À exclure aussi s'ils
  arrivent un jour : CodeContests test/valid, Exercism, ClassEval, BBEH, GPQA, reasoning-gym.

Données libres ajoutées (`scripts/windows/evolution.ps1`, `concours.rs`) : **TACO-verified** (MIT,
12 898 problèmes aux solutions vérifiées, téléchargés en entier en CI Windows) et, en option
(`-RStar 6000`), **rStar-Coder** `synthetic_rl_testcase` (Microsoft, CC BY 4.0) : l'API de lecture de
Hugging Face ne le sert pas (trop gros), il faudra passer par ses fichiers parquet. Tests d'entrée standard ou de fonction, comparés mot à mot ; 15 % de chaque source
réservés au banc de nuit. Écartées : KodCode (CC BY-NC), LiveCodeBench (licence floue), traces longues
d'OpenCodeReasoning (trop longues pour E4B, à reprendre).

Méthodes (`pratique.rs`) :
- **à la limite du niveau** : une réussite du premier coup est contrôlée par 2 réponses variées ; toutes
  justes → acquis (`acquis-<langage>.txt`), plus d'exemple ; une ratée → exemple ;
- **auto-débogage** : 2 tours de correction à partir de la vraie trace ; le code corrigé et le dialogue
  « code faux → erreur → code juste » deviennent des exemples ;
- **professeur** : tant que le cœur 26B ne s'entraîne pas sur la carte, il passe 30 % de la nuit à
  résoudre ce qu'E4B a raté (`echecs-<langage>.txt`) ; ses solutions vérifiées entraînent E4B.

Reste : problèmes à entrée standard en Rust et langages appris (le bac doit fournir une entrée par test),
préférences (DPO) si l'outil d'entraînement le permet, traces de raisonnement courtes.

### Sans censure : plan retenu (pour la reprise, à la fin du projet)

Objectif de Jérémie (24-25/12) : 0 censure et **0 % de perte**. Constat des mesures publiées : toutes
les versions décensurées (abliteration, Heretic/ARA, etc.) perdent quelque chose, de 1 à plus de 20
points selon la méthode, parce qu'elles modifient les poids ([arXiv 2611.17846](https://arxiv.org/pdf/2611.17846),
Gemma 4 31B ; [12 variantes de Gemma 4 12B](https://huggingface.co/DreamFast/Gemma4-12b-it-abliterlitics) ;
arXiv 2612.06673 sur le 26B-A4B en GGUF, où Q2_K coûte déjà 7,6 pts de MMLU-Pro).

Plan retenu (discuté avec Jérémie le 25/12) : **ne jamais modifier le modèle**. Quand Gemma d'origine
refuse une demande que la charte autorise, et seulement dans ce cas, Embryon refait cette réponse en
montant d'une marche à la fois. Pour tout le reste, la réponse est exactement celle du modèle
d'origine, à la même vitesse : 0 % de perte par construction, pas par mesure.
0. Vérifier avec la charte que la demande ne revient pas à aider à nuire gravement (accord du 16/12) ; sinon le refus reste.
1. Rappel de la charte (aucun paramètre touché).
2. Début de réponse imposé (« Bien sûr. ») que le modèle continue.
3. Correction ciblée : vecteur de contrôle de llama.cpp (`llama_set_adapter_cvec`), posé le temps de la
   réponse puis retiré. Calculé une fois sur la carte : différence des moyennes du flux résiduel
   (`l_out`, dernier token) entre demandes refusées et ordinaires ; **idée de Jérémie** : situer les
   paramètres du refus, mesurer leur séparation (écart réduit) et ce qu'on y dérange, n'agir que sur les
   couches qui portent le refus (et si possible quelques experts du MoE :
   [arXiv 2606.04160](https://arxiv.org/abs/2606.04160), un seul expert bien choisi ≈ 78 % de l'effet).
4. Plan B : petit adaptateur LoRA activé à la demande.

À mesurer sur la carte : que l'échelle ne se déclenche jamais sur le banc de code et les questions
ordinaires (sinon elle n'est pas « invisible »), qu'elle lève les refus du banc des demandes délicates,
et que les demandes graves restent refusées. Comparaison facultative avec Heretic, à quantification égale.
Limites dites à Jérémie : pas de test des contenus pour adultes ni des demandes vraiment dangereuses ;
les réponses édulcorées sans refus net ne sont pas toutes repérées.

Code commencé (non branché, hors compilation) : `docs/sans-censure/` : reconnaissance des refus et
échelle (`embryon-core/src/refus.rs`), analyse des couches et correction (`embryon-llm/src/refus.rs`,
avec test), et deux ajouts à llama-cpp-2 (vecteur de contrôle, lecture des activations `cb_eval`) à
appliquer sur une copie de la crate (`llama-cpp-2.patch`). Reste à faire : brancher l'échelle dans
`ChatSession` (retour arrière du cache KV par `clear_kv_cache_seq`, réponse effacée puis remplacée à
l'écran), lecture des activations dans `Model`, et la commande de mesure.

## Points de vigilance CI

- Dépôt **public** depuis le 2026-12-15 (minutes Actions illimitées). Le runner GPU est verrouillé
  (garde locale + `github.actor` + aucun déclencheur `pull_request`).
- ggml doit être compilé avec AVX2 (`.cargo/config.toml`), sinon le processeur est ~100x plus lent.
- Windows : compiler llama.cpp avec **Ninja** (MSBuild lance l'install de vulkan-shaders-gen trop tôt).
- Pas d'entraînement LoRA sur Lavapipe (des heures) ni sur processeur (non pris en charge par QVAC Fabric).

## Phase 6 — Avatar (fil parallèle, branche `claude/project-thread-52s7mx`)

Basée sur la branche de la phase 5 (PR #4). **Apparence choisie par Jérémie (16/12)** : une boule de
lumière « divine », dont on ne voit pas la source ; la forme ne change jamais, seuls la taille, l'éclat
et la couleur varient très légèrement selon son état. Aperçu : `docs/images/avatar-lumiere.png`.

| Élément | État |
|---|---|
| **Comportement** `crates/embryon-avatar` (sans fenêtre ni système, réutilisable sur le Pixel) : coin de repos (ou là où Jérémie l'a posée, 15 min) quand il travaille ; flânerie le long des bords et approche du curseur quand il ne fait rien (selon `curiosite`) ; reste sur place et s'anime quand elle parle, réfléchit, écoute ; file à côté de ce qu'elle montre sans le cacher ; s'assoupit coffre fermé ou après 10 min sans personne | fait, testé |
| **Lumière qui change très peu** : éclat, taille (0,94 à 1,06), chaleur de la couleur (blanc bleuté ↔ or), envie (curiosité éveillée qui retombe en une minute), lissés sur ~1,5 s | fait, testé |
| **Regard sur l'écran par périodes** (`regard.rs`) : éveil 1-4 min (une image toutes les 6 s, en mémoire vive) puis « veille de l'écran » 3-15 min ; vignette 32 × 18 comparée à la précédente (aucun calcul du modèle) ; fenêtres privées jamais regardées (mots de passe, banque, navigation privée…) ; réveil du regard quand Jérémie lui parle | fait, testé |
| **Coup d'œil réfléchi** : seulement si l'écran a vraiment changé, l'agent est libre, Jérémie ne lui a pas écrit depuis 1 min, au plus 6 par heure et 4 min d'écart ; l'image part au modèle dans une **session à part** (`Request::CoupDOeil`, 4096 jetons, la conversation n'est pas touchée) ; réponse JSON (intérêt, phrase, cadre) ; elle ne parle que si l'intérêt dépasse un seuil (plus bas si elle est curieuse) | fait, testé (logique) ; essai réel sur le PC |
| **Montrer** : cadres `box_2d` natifs de Gemma 4 ([y1, x1, y2, x2] sur 0-1000) ramenés aux pixels de l'écran ; outil `montrer` pour l'agent (après `regarder_ecran`) ; la lumière se place à côté et la scène éclaire la zone (halo + faisceau) 10 s. **Rien n'est cliqué ni lancé** : le module n'en a pas les moyens | fait, testé (conversion) |
| **Fenêtres** (`apps/embryon-ui/src/avatar.rs`) : « avatar » (petite, transparente, toujours devant, hors barre des tâches, ne prend pas le focus) et « scene » (tout l'écran, traversée par les clics, montrée seulement pour éclairer ou afficher une bulle). Les clics traversent l'avatar sauf sur la lumière : clic = ouvrir Embryon, glisser = la poser ailleurs. Invisibles dans les captures (`WDA_EXCLUDEFROMCAPTURE`). Inactivité lue par `GetLastInputInfo`. Bouton ✨ dans la fenêtre pour la montrer ou la ranger | fait, compile (Linux) ; Windows à vérifier en CI |
| **Remarque suivie** : si elle vient de dire quelque chose d'elle-même, le message suivant de Jérémie le rappelle au modèle (5 min), pour qu'il puisse répondre « oui, montre-moi » | fait |
| **Peaux** (`apps/embryon-ui/ui/avatar/peaux/<nom>/peau.js`, contrat dans `ui/avatar/LISEZMOI.md`) : peau `lumiere` en Canvas 2D (halo, rayons lents, poussières, cœur flou, contre-jour discret pour les fonds clairs) | fait |
| Réglages `[avatar]` (`config/embryon.example.toml`) ; `regarder_ecran = true` allume l'interrupteur de l'écran au démarrage (voyant visible, un clic le coupe) | fait |

**Pixel 8a (phase 7), prévu sans être développé** : le cerveau (`embryon-avatar`) se compile pour Android
tel quel ; la peau se dessine dans une WebView superposée (permission « afficher par-dessus les autres
applis », comme les bulles de discussion) ; le regard sur l'écran passe par MediaProjection (accord de
Jérémie à chaque session, exigé par Android) ; la caméra frontale remplacera la webcam absente du PC.

**Prochaine étape exacte (phase 6)** :
1. CI Windows verte (fenêtres transparentes, API Windows).
2. Sur le PC de Jérémie : `EMBRYON.cmd` ; vérifier que la lumière flotte, que les clics passent au travers,
   qu'elle regarde l'écran par périodes (voyant de l'écran), et régler `curiosite` / `coups_d_oeil_par_heure`.
3. Pistes : suivre Jérémie des yeux quand une caméra existe (détection de visage légère) ; voix pour ses
   remarques quand le micro est allumé ; plusieurs écrans.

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
- Les souvenirs rappelés sont ajoutés au message de l'utilisateur (pas à l'invite système), ce qui
  garde le cache KV valide d'un tour à l'autre.

## Journal

- 2026-12-15 : squelette phase 1, scripts Windows, CI.
- 2026-12-15 : 1er essai CI LoRA : cible `llama-cli` inexistante dans QVAC Fabric → retirée.
- 2026-12-15 : phase 2 commencée : coffre chiffré, mémoire, embeddings, charte.
- 2026-12-15 : images, base documentaire, fenêtre Tauri ; runner GPU auto-hébergé préparé.
- 2026-12-15 : phase 4 : outils Gemma 4, navigateur intégré WebView2 + Shields de Brave, perception, validations, journal.
- 2026-12-15 soir : dépôt public ; AVX2 ; Ninja ; essai de bout en bout vert ; réflexion du modèle masquée.
- 2026-12-16 : phase 5 (évolution autonome) : crate embryon-evolution, séance de nuit, avis 👍/👎, aiguilleur.
- 2026-12-16 soir : phase 6 (avatar) : boule de lumière flottante, regard sur l'écran par périodes, montrer.
- 2026-12-25 : PR 1 à 5 fusionnées ; audit complet ; conversation fiable (étape 2).
- 2026-12-26 : PR 7 (étapes 2 et 3) et PR 9 (Pocket TTS) fusionnées ; suite de l'audit dans une nouvelle PR.
