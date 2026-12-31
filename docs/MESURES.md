# Mesures et essais sur la RX 6900 XT

Chiffres relevés sur le PC de Jérémie, à relire avant de changer un réglage de la carte. Les plus récents font foi ;
les phrases « à faire » ou « pause » datent du jour où elles ont été écrites. Suite du travail : [PROGRESS.md](PROGRESS.md).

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

**Qwen4-35B-A3B face à Gemma : vitesse et mémoire mesurées le 26/12, qualité pas encore** (accepté par Jérémie le 25/12).
Versions d'origine, dans `donnees\tests\qwen4` (28 Go) : poids IQ3_XXS 15,54 Go, lecteur d'images 0,90 Go, table de
n-grammes IQ4_NL 11,52 Go (fichier d'Unsloth `…-00002-of-00002`, SHA-256 vérifiée).
- **Le moteur d'Embryon ne chargeait pas Qwen4 avant la PR 11** : llama-cpp-sys-2 0.1.161, dernière version publiée, connaît l'architecture mais
  pas le découpage du texte `qwen4`, et son `qwen4exp.cpp` diffère beaucoup de la version actuelle.
- Mesuré à part avec llama.cpp officiel b13714 (Vulkan), `llama-bench`, même réglage pour les deux : lots de 256, cache q8_0,
  sans mmap, 2 passages. Bureau et autres programmes : ~2,4 Go.

| Écriture (t/s) à N tokens déjà lus | 512 | 3 000 | 8 000 | 15 800 | Lecture à 15 800 | Modèle sur la carte | RAM libre min |
|---|---|---|---|---|---|---|---|
| Qwen4, 8 couches d'experts en RAM | 56,6 | 55,4 | 52,5 | 54,4 | 585 | 12 286 Mo | 3,6 Go |
| Gemma, 4 couches en RAM (même mémoire) | 58,6 | 54,4 | 50,8 | 46,6 | 186 | 12 111 Mo | 6,4 Go |
| Gemma, 8 couches en RAM | 42,5 | 41,7 | 38,5 | 36,3 | 180 | 10 919 Mo | 5,1 Go |

- Gemma avec le moteur d'Embryon, 8 couches en RAM, 16K : 32 à 28 t/s. Le moteur récent semble donc plus rapide (outils de
  mesure différents : écart indicatif).
- Embryon garde Gemma tant que Jérémie n'a pas choisi.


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

## Essai au casque et place sur la carte (26/12)

- Fenêtre ouverte : 15 602 Mo en moyenne, pointe à 15 997 Mo ; RAM libre 4,1 Go au plus bas ; point chaud 98 °C.
- Contexte choisi seul : 32 768 tokens avec 2 015 Mo libres, 16 384 avec 1 722 Mo.
- Petit modèle, contexte 16K, cache q8_0, sans la fenêtre (tokens/s) :

| Tokens devinés | Conversation | Code | Liste | Carte |
|---|---|---|---|---|
| sans | 90 | 90 | 90 | 14 882 Mo |
| 1 | 104 | 120 | 101 | 15 088 Mo |
| 2 | 93 | 120 | arrêté, carte pleine | 15 767 Mo |
| 3 | 89 | 128 | 82 | 15 569 Mo |

- Fenêtre affichée en 0,5 à 1,1 s, cœur chargé 11 à 12 s après le mot de passe, fermeture en 2,0 et 6,5 s.

## Essais du 29/12 (9c20f82 et 9b62886)

- Sans fenêtre : 15 071 Mo avec le petit modèle, 14 773 sans. Avec la fenêtre : pointes à 15 806 et 15 843 Mo.
- Embryon seule : 12 977 à 13 789 Mo ; les autres programmes : environ 3 540 Mo.
- Écriture : 80 à 91 tokens/s avec le petit modèle, 67 à 71 sans. Image : 9 à 10 s, lecteur sur le processeur.
- Recherche web : 25,7 s, dont 12,8 s de chargement de la page et 9,6 s pour lire 2 697 tokens.
- Endurance : 416 messages en une heure sans plantage.

## Attention sur RDNA2 (30/12)

`llama-bench`, 4 couches en RAM, cache q8_0, sans puis avec nos réglages (têtes 512 et 256), en tokens/s :

| Déjà lus | Lot | Lecture | Écriture |
|---|---|---|---|
| 0 | 256 | 968 → 1 070 | 62 → 64 |
| 0 | 512 | 1 335 → 1 520 | 61 → 64 |
| 8 192 (tête 512 seule) | 256 | 285 → 513 | non mesuré |
| 16 000 | 256 | non fiable (pauses) | 45 → 55 |
| 16 000 | 512 | environ 697 avec, référence inconnue | 47 → 57 |
| 24 000 | 256 | non fiable (pauses) | 43 → 55 |
| 24 000 | 512 | référence arrêtée à 100 °C | 55 avec |

- Lecture en temps compté par la carte (512 derniers tokens, un seul passage ; un plafond, pas la vitesse vécue) :
  à 16 000, 200 → 676 tokens/s par 256 et 217 → 801 par 512 ; à 24 000, 144 → 519 par 256, et 615 par 512 avec réglage.
  Temps d'attention à 16 000 : tête 512, 1 972 → 427 ms ; tête 256, 295 → 34 ms.
- Justesse (`test-backend-ops`, `FLASH_ATTN_EXT`) : tête 512, 41 sur 41 ; tête 256, 145 sur 145.
- Lots de 512 : carte à 14 129 Mo à vide, 14 480 à 16 000, 14 579 à 24 000, sans le petit modèle ni la fenêtre.
- Tableau fait avec le patch d'essai. Dans Embryon (`embryon bench --courbe`) : écriture +5 % à 1 000, +22 % à 16 000
  (45 → 54,7) et +27 % à 24 000 (41,5 → 52,8).

### Chaleur d'une lecture

`llama-bench`, 3 couches en RAM, lots de 288 sauf mention : 1 000 lus, 2 000 écrits, puis 4 000 lus et mesurés. Trois passes.

| Tête 512 / tête 256 | Pic (°C) | Lecture (tokens/s) | Énergie |
|---|---|---|---|
| réglages gardés | 95, 94, 96 | 1 368 | 1,2 kJ |
| gardé / `256,8,32,4,8,32,128` | 95, 95, 95 | 1 378 | 0,9 à 1,2 kJ |
| gardé / `256,8,32,2,8,32,64` | 92, 92, 92 | 765 | 1,6 kJ |
| réglages gardés, lots de 128 | 94, 94, 95 | 636 | non relevé |
| réglages gardés, lots de 64 | 93, 95, 95 | 466 | non relevé |
| origine / origine | 90, 92, 91 | 435 | 2,5 kJ |

- Les réglages gardés montent 4 °C plus haut, mais lisent environ 3 fois plus vite avec deux fois moins d'énergie.
- Le script fait une pause dès 90 °C : le pic sans pause est inconnu pour les deux, et les vitesses, pauses retirées,
  sont un peu flattées. Les trois variantes de la tête 512 presque aussi rapides ne chauffent pas moins.
- À 100 °C, Embryon souffle entre deux lots (`chaleur.rs`) : pas encore mesuré sur la carte. À relever, avec
  `EMBRYON_CHALEUR=88` pour rester loin de 100 : le dépassement pendant un lot, le temps perdu, le retard de la lecture.

## Place pour les autres programmes (31/12, c10f935)

Une passe par placement, même texte, départ à 45 °C, aucun autre programme. Lecture non mesurée (pauses du script).

| Couches en RAM | Écriture (t/s) | Watts | J/token | Point chaud | Embryon sur la carte | RAM libre min |
|---|---|---|---|---|---|---|
| 3 + assistant, table des mots en double | 59,5 | 168 | 2,83 | 77 °C | 12 679 Mo | 3 955 Mo |
| 3 + assistant (réglage normal) | 59,4 | 170 | 2,87 | 78 °C | 12 674 Mo | 5 050 Mo |
| 7 sans assistant (mode travail) | 38,8 | 128 | 3,31 | 67 °C | 11 109 Mo | 3 990 Mo |
| 9 + assistant | 38,3 | 112 | 2,94 | 64 °C | 10 906 Mo | 3 211 Mo |

- Table des mots en une seule copie : environ 1 Go de mémoire vive rendu, même vitesse.
- ONLYOFFICE, vidéo et onglets ouverts avant elle : 9 couches + assistant choisies seule, 41 à 44 t/s, 15 154 Mo de carte au total,
  1 534 Mo de RAM libres au plus bas, tout reste fluide. Ouverte avant ONLYOFFICE, l'essai a été coupé par sa garde de mémoire.
- ONLYOFFICE prend jusqu'à 2 618 Mo pendant 5 à 8 s à l'ouverture, puis 830 à 1 410 Mo.
