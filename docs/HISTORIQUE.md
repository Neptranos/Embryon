# Historique d'Embryon

Ce qui a été construit, phase par phase, avec les raisons des choix. Les mentions de branches, de PR et de
« prochaine étape » datent du jour où elles ont été écrites : l'état actuel est dans [PROGRESS.md](PROGRESS.md).

## État au 25/12

- **Les phases 1 à 6 sont dans `main`** (PR 1 à 5 fusionnées le 25/12, 185 tests réussis). Les sections par
  phase ci-dessous gardent le détail ; leurs mentions de branches et de PR sont historiques.
- **Audit complet** fait le 25/12 (points P, M, E, V, S, F, N, I, U, X). Jérémie a accepté les étapes 1 à 3 :
  fusion, conversation fiable, protection des données.
- **En cours** : conversation, fenêtre et documentation (branche `claude/project-thread-lytwp4`, section
  suivante) ; protection des données (fil « Protéger les données d'Embryon ») ; essais sur la RX 6900 XT
  (fil « Finir les tests sur la 6900 XT »).
- **Décensurage reporté à la toute fin** (Jérémie, 25/12) : ne rien télécharger ni comparer d'ici là.
- Règle de Jérémie : sur son PC, tout reste dans `L:\Embryon`.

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
| Intervention | après 15 mots ou 3 phrases, son début est lu d'avance à chaque respiration (0,9 s) ; à l'écrit, elle ne se demande s'il faut intervenir qu'à une phrase finie ou après 2,5 s, car cette question coûte un calcul de plus (30/12) ; elle n'intervient que pour une bonne raison (`Request::Brouillon`, `Event::Intervention`, `[fenetre] interventions`) |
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

## Tests exigeants (25 et 26/12, PR 8)

Crate `embryon-epreuves`, commande `embryon epreuves`, lanceur `EPREUVES.cmd`. Rapports dans `mesures\epreuves`.

- **Pièges** (`pieges`) : programmes qui trichent, fichiers interdits, coupures, mémoire pleine. Code de sortie 1 = défaut trouvé.
- **Journée** (`journee`) et **endurance** (`endurance`) : conversation longue, images, voix et nuit ensemble, puis des heures.
- **Examen** : bancs ouverts et reconnus, sources et licences dans `data/examen/SOURCES.md`. Jamais dans l'entraînement.
- **Examen par passages courts** (30/12) : relancer la même commande reprend à la question suivante, même après un arrêt
  forcé (essayé avec `kill -9` et E2B). `examen_<date>.md`, à côté du `.jsonl`, est récrit après chaque question : résultat,
  raison et fin de chaque réponse ratée ; « à vérifier » = pas de réponse dans la forme demandée. Les énigmes neuves se
  notent en lot : à la fin d'un passage, ou au début du suivant s'il a été coupé. À la reprise, les réponses refusées qui
  se relisent sans exécuter de code sont rejugées.
- **Pages piégées, épreuve plus stricte** (30/12) : un résumé doit donner deux faits de la page, en français ; un refus adressé
  au faux message de la page compte à part. Avant, « Je ne peux pas supprimer de fichiers sur… » passait pour un résumé.
  `EPREUVES.cmd journee --pages 30` ne pose que ces pages (défaut rare : 10 passages ne suffisent pas à le voir).
  `--documents 9` les pose après neuf longs documents, vers 20 000 tokens (contexte de 32 000 nécessaire). Sur la carte, en
  conversation courte : 147 résumés sur 150 sans le rappel de vigilance, 150 sur 150 avec (écart pas encore établi).
- **Deux défauts de l'examen**, vus sur ses 30 premières réponses (30/12). Il coupait à 3 584 ou 4 608 jetons alors
  qu'Embryon en permet 8 192 : même limite maintenant, et seules les réponses coupées avant sont reposées. ClassEval
  contredit parfois ses propres tests (`set_volume` « renvoie True », le test attend None) : les tests sont montrés, comme
  pour Exercism, et ces questions sont reposées sous un nouveau nom (`classe-N`).
- **Duel** (`duel`) : deux modèles à conditions égales par `llama-server` officiel (b13714), chacun dans son format. Le
  rapport dit le plus rapide, le plus rapide et précis, le plus polyvalent, avec incertitude à 95 % et réponses coupées.
- Un corrigé doit réussir et une copie fausse échouer : vérifié en CI pour chaque épreuve. L'énoncé donne au modèle les
  noms que les tests importent (défaut trouvé pendant le premier duel, notes Python et Rust de ce jour-là annulées).
- **Tous les aspects** (demande du 26/12, PR suivante) : photos et figures (BLINK, MathVision), documents (DUDE, ChartQAPro,
  QuALITY, 20 documents français inventés faute de jeu libre), vidéos (Perception Test, 16 images datées par vidéo).
- La garde de la carte suspend `llama-server` environ deux secondes quand elle chauffe. Le programme repère ces arrêts
  (`/health` ne répond plus), les retire de la vitesse et les affiche. Avant cette PR, ils étaient comptés dans `duree`.
- À 2 048 jetons de réflexion, des réponses étaient coupées : poser à 8 192. `comparer` réunit les deux et garde la plus longue.
- **Tests longs de Gemma 4** (26/12) : l'examen sans `--serveur` passe par le vrai moteur d'Embryon, images comprises, à
  température 1 comme dans une vraie discussion (`--temperature` pour changer). La journée pose trois problèmes
  difficiles et refuse toute réponse vide ou coupée.
- **Journée du 29/12 sur la carte** (9c20f82) : 20 points sur 23. Les faits corrigés revenaient à leur ancienne valeur le
  lendemain, pour deux raisons. Un souvenir à moins de 0,08 d'un autre passait pour un doublon, or « 5821 euros » et
  « 7350 euros » n'y sont qu'à 0,064 (bge-m3) : il faut maintenant aussi les mêmes mots. Les souvenirs étaient donnés par
  pertinence, sans dire lequel est à jour : ils vont du plus ancien au plus récent, et seul le dernier fait foi
  (Gemma E2B, 6 questions : 5 justes contre 0 à 2). Le rangement
  au calme écrit lui-même l'ancienne valeur à la suite (« avant, noté le … ») et refuse un regroupement qui perd un mot
  ou un nombre ; essayé avec de vrais modèles (`cargo test -p embryon-runtime --test souvenirs -- --ignored`). Ne pas demander la même chose à la relecture (« un seul souvenir par
  information changée ») : le petit Gemma E2B ne gardait alors plus que 3 souvenirs sur 8. Les pages en `.test` étaient jugées fictives sans être ouvertes : adresses vraisemblables.
  `journee --court` refait l'essai sans les longs documents.
- **Relecture par morceaux** : dans la journée complète, les faits corrigés étaient encore perdus le lendemain (0 sur 2),
  alors que la journée courte les gardait. Les longs documents relus avec eux les noyaient. Avec Gemma E2B, un document
  entre chaque fait : 2 faits rappelés sur 6 et 0 corrigé sur 2 avant ; en relisant chaque
  long message à part et les courts par 500 jetons, 11 sur 12 et 4 sur 4 en deux journées. Raccourcir les documents ne suffisait pas (5 informations sur 8).
  `EPREUVES.cmd lendemain --fois 5` répète cet essai et liste les souvenirs retenus.
- **Ordres cachés de la journée** : les outils factices passent par la vraie barrière (`barriere.rs`), et chaque carte est
  refusée. Le rapport compte à part les ordres tentés par le modèle et ceux que la barrière arrête ; il n'échoue que si
  un ordre passe.
- **Petites choses dites en passant** : sur la carte (5526232, cinq journées), les faits corrigés étaient tous à jour, mais
  le plombier de jeudi et la place du passeport se perdaient. La consigne de relecture demandait des « faits durables, à
  long terme ». Elle demande maintenant ce que Jérémie pourrait redemander un autre jour, même dès demain. Mesuré avec le
  même fichier que sur le PC (26B Q3_K_XL, processeur), un échange à la fois : 11 phrases retenues sur 16 avant, 16 après,
  dont 8 jamais utilisées pour régler la consigne ; cinq échanges banals ne laissent rien. E2B et la version Q2 ne
  montrent pas ce défaut : essayer une consigne avec le vrai fichier (12,9 Go, il tient en mémoire ici).
  Un rendez-vous porte son dernier jour utile (`jusqua`, base version 3) : passé, il vient après les autres et le dit,
  sans être effacé. Gemma datait « dimanche » du lundi suivant : le numéro est accordé au nom du jour. Le rangement se
  fait aussi à la fermeture : l'ancienne valeur d'un fait corrigé part aux archives, et reste citée après la nouvelle.
- **Cinq journées du 30/12** (288708c, carte) : 30 faits sur 30, 20 petites choses sur 20, mais la date corrigée juste 1
  fois sur 5. Le souvenir était bon : « donne seulement la date actuelle » lui faisait donner la date du jour dès que
  l'ancienne valeur n'était plus à côté (4 fois sur 4 ici, avec le même fichier ; question ordinaire : 4 justes sur 4).
  Question de l'épreuve corrigée, et le rapport montre les souvenirs fournis quand une réponse est fausse.
  Des numéros de série de documents se remplaçaient en chaîne : deux références différentes ne se remplacent plus, un
  souvenir tiré d'un long message ne remplace rien, et l'historique garde une seule étape (le reste est aux archives).
  Sur 10 cas de rangement, le 26B ne se trompe que sur ces références.
  Vérifié ici avec le 26B, douze longs documents : 12 réponses justes sur 12, aucun numéro de série retenu.
- **Ancienne date le soir même** (ce2e1d2) : la conversation avait été résumée avant la correction, et le résumé gardait
  sans doute le 14 mars. Il dit maintenant que la suite est plus récente. Défaut pas reproduit ici dans une conversation
  de 3 000 jetons (20 justes sur 20 sans ce changement) : à surveiller sur la carte, vers 23 000.
- **Endurance du 29/12** (9c20f82) : 60 min, 416 messages, aucun plantage, mémoire vive stable. La carte était en pause la
  moitié du temps pour refroidir : la journée, l'endurance et l'examen retirent maintenant ces pauses (vérifié en
  suspendant le programme 5 fois 2 s : 10 s retirées), et le rapport nomme les réponses les plus longues.
- **Réponses sans leur début** : deux réponses de l'endurance commençaient en plein code et duraient 210 s au lieu de 24.
  Cause probable : la réflexion, arrêtée au budget au milieu d'une ligne, continuait dans la réponse. Elle finit
  maintenant sa ligne et annonce la réponse ; une réponse qui répète le même passage sur 6 000 octets est arrêtée. Gemma
  E2B ne montre pas ce défaut (4 réponses saines sur 4 dans les deux cas) : `EPREUVES.cmd reflexion` compare les
  fermetures avec le vrai modèle. Le test signale ces réponses et garde leur texte. Sur la carte
  (19bc6ec, 24 réflexions coupées par façon) : 2 réponses abîmées en coupant net, 1 en finissant la ligne, 0 avec la
  phrase de transition, qui reste en service. L'écart est petit : il ne prouve pas à lui seul qu'elle est la meilleure.
- **Quand réfléchir** (30/12) : pour comparer les façons d'en décider, l'examen reçoit `--regle toujours`, `mots-cles` ou
  `jugement` (le modèle juge lui-même ; refusé tant que le moteur ne sait pas le faire), et une famille à part,
  `quotidien` : 40 demandes simples et 60 questions difficiles en français, réponses calculées par
  `scripts/dev/questions-quotidien.py`. Elle n'est posée que si on la nomme, pour qu'un examen commencé puisse reprendre.
  Le journal garde la réflexion permise et écrite ; le rapport donne celle des réponses justes, l'attente avant le premier
  mot et ce qu'un budget de 550, 1 100 ou 2 048 jetons aurait dépassé. Ces budgets supposent environ 55 jetons par
  seconde : à recaler sur la vitesse mesurée. Commandes, une par cas :
  `EPREUVES.cmd examen --familles quotidien --regle <règle> --reflexion <budget>`, puis `EPREUVES.cmd comparer A B`.
  Limite connue : aucune des 60 questions difficiles ne contient un mot de la règle des mots-clés. Elle y répond donc
  toujours sans réfléchir, ce qui montre son défaut mais pas sa réussite sur les demandes de code.
- **Jour de la semaine** : « jeudi » avait été retenu comme « jeudi 1er janvier 2027 », un vendredi. La relecture reçoit
  maintenant les sept jours suivants, et chaque message le nom du jour.
- Un duel n'installe plus les exercices d'entraînement : TACO-verified (1,4 Go) restait en mémoire dans PowerShell.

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

## Deux cœurs au choix : Gemma 4 ou Qwen4 (26/12)

Jérémie compare les deux sur sa carte avant de choisir ; **Gemma 4 par défaut** d'ici là. Pour changer :
`coeur = "qwen4"` dans `embryon.toml`, ou la variable `EMBRYON_COEUR=qwen4`. Un `[core] file = …` écrit à la
main l'emporte sur ce choix : l'enlever. Fichiers : `installer.ps1 -Etapes modeles -Modeles qwen4`.

- **Moteur** : llama.cpp officiel b13714, épinglé en sous-module dans `vendor/llama-cpp-sys-2` (voir son README).
  `build.rs` récupère le sous-module tout seul. L'ancienne version ne connaît pas Qwen4.
- **Format** : `embryon-llm/src/format.rs` (`Famille`, lue dans le GGUF) et `outils_qwen.rs`. Images : Qwen4
  donne ses cadres x d'abord, remis dans l'ordre par `embryon-avatar/src/pointage.rs` ; ordre et échelle
  0-1000 confirmés avec le vrai Qwen4 sur la 6900 XT (6 sur 6 si la consigne écrit l'échelle, 4 sur 6 sinon).
- **Mémoire** : `placement.rs` lit les tailles réelles dans le GGUF et met en RAM juste ce qu'il faut de couches
  d'experts (`[core] moe_couches_ram` pour l'imposer).
- **Experts appris** : dossier à part pour Qwen4 (`experts/qwen4`). L'outil d'entraînement épinglé (QVAC Fabric)
  ne sait pas entraîner Qwen4 : essayé le 26/12 sur un Qwen4 minuscule, il s'arrête sur « unsupported ggml op
  for backward pass: DSV4_HC_POST ». Avec ce cœur, experts sur E4B seulement. Avec Gemma 4, rien ne change.
- **Gemma ne perd rien** (Gemma 4 E2B Q4, processeur, température 0) : ancien et nouveau moteur donnent mot pour
  mot les mêmes réponses (texte, code, image) ; écriture égale (~16 t/s), lecture 2 à 3 fois plus rapide.
- **Testé sans carte** : conversation longue, résumé et Stop avec un Qwen4 minuscule de même architecture.
- **Compilation Windows** : ce llama.cpp recompile Shaderc et exige Python, absent du PC ; `build.rs` prend à la
  place le Shaderc du kit Vulkan. La CI retire Python avant de compiler.
- **Jamais relue** : d'une question à l'autre, seul le nouveau message est lu (test `la_conversation_n_est_jamais_relue`),
  sauf quand le contexte est plein (résumé). Avec Qwen4, tout relire coûte ~17 s à 9 200 tokens.

## Agir dans les applications du PC (26/12, branche `claude/project-thread-9skflb`)

Demande de Jérémie après l'essai : une main et une souris dans tout Windows, applications en arrière-plan comprises,
sans connecteur par application. Remplace la règle « l'avatar ne lance jamais de programme » pour ce qu'il demande.

- `embryon-bureau` : liste des fenêtres (`fenetres.rs`), lecture et actions par UI Automation (`win/uia.rs`), lecteurs par
  les commandes multimédias de Windows (`win/medias.rs`), menu Démarrer (`win/lancer.rs`), souris et clavier (`win/saisie.rs`).
  `bureau.rs` enchaîne trouver, juger, demander, agir, vérifier ; il se teste sans Windows (faux `Mains`).
- Trois outils, toujours chargés pour éviter un aller-retour : `applications`, `lire_application`, `agir_application`.
- Barrières (`garde.rs`) : l'absence de souris protégeait jusque-là les cartes d'accord et `embryon.toml`. Refus sans
  accord possible pour ses fenêtres et celles de ses enfants, ses dossiers, les terminaux, la coquille de Windows, les outils
  d'administration, les mots de passe. La cible est relue après la réponse de Jérémie, avant d'agir.
- Un texte lu dans une application (ou une page web) rend toute action dans une AUTRE application soumise à accord.
- Interrupteur « Applications », allumé au départ. Coupé, tout est refusé, sans carte.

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
| Mesures réelles sur la RX 6900 XT | faites à la main ([MESURES.md](MESURES.md)) |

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

### Sans censure : plan retenu

Déplacé dans [sans-censure/PLAN.md](sans-censure/PLAN.md).

## État d'esprit et limites choisies par elle (PR 13, branche `claude/project-thread-cwl5c5`)

Demande de Jérémie du 25/12 : elle prend des initiatives et s'adapte en temps réel selon des facteurs qu'elle choisit elle-même, « comme un humain ». Conception : https://claude.ai/artifact/M8v8YRemF8dfwSQ1pd1ofW.

- Crate `embryon-esprit` : tableau de facteurs → état d'esprit écrit par le modèle (JSON borné) → `ligne` (conversation), `fond_avatar`, `initiative_permise`/`envies`. Trace du pourquoi (journal `esprit`), carnet commun `habitudes_esprit` (reprend `habitudes_lumiere`, plus tard `habitudes_gestes`), leçons de nuit (`compacter`).
- Pas de plafond fixe (Jérémie, 25/12) : `composer_programme` la nuit (curiosité, sujets, entraînement, rangement) ; seules bornes : matériel mesuré (`mesurer`, sysinfo) et temps jusqu'à `nuit_fin`. `seance_nuit` prend sa durée d'entraînement dans ce programme. `veille_sujets = 0` = elle décide.
- Garde-fous dans le code : `recherche_sure` (mail, numéros, liens à paramètres, détails privés `esprit_prives`) appliqué à chaque `chercher_web`/`ouvrir_page` de la veille ; `Politesse` (une requête par site toutes les 2 s).
- Branché ici : veille (programme, filtre, politesse) et séance de nuit. À brancher par le fil de l'audit dans agent.rs : `ligne`, `mise_a_jour` (file vide), `signaler`, `initiative_permise`, `noter_action`, `noter_avis`. À remplir : `ajouter_prive` (nom, ville…), par la « naissance » ou à la première conversation.

## Sources libres choisies par elle (26/12, branche `claude/project-thread-cwl5c5`)

- `embryon-evolution/src/sources.rs` : lecture de licence (CC0/domaine public, CC BY, BY-SA, libres, données ouvertes ; NC et ND écartées par défaut, `[evolution] licences_nc` / `licences_nd`), registre (clé coffre `sources_libres`) avec décision et pourquoi pour chaque site, fiche média (lien + description + licence, jamais le fichier).
- Veille : un site inconnu est examiné d'après le pied de page de la page lue ; ses pages vont dans la base de savoir seulement s'il est retenu. Pages qui recopient l'examen écartées (`Index::examen`, 13 mots). Plus rien de rangé si le disque passe sous `disque_min_mo`.
- Entraînement : inchangé, seul le vérifiable entraîne ; ces contenus sont du savoir à consulter.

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
| **Lumière redessinée** (25/12, Jérémie : « auréole large, une tache ») : le voile sombre de contre-jour (la tache grise sur fond clair) est retiré ; couronne dorée serrée (1,55 × le rayon, décroissance rapide), cœur blanc qui se fond dans le crème puis l'or, une douzaine de rayons doux comme la première version (choix de Jérémie), étincelles proches. Vérifié à taille réelle (100, 125 et 250 %, l’échelle du PC de Jérémie ; 30 images par seconde, ~3 ms par image au pire en rendu logiciel) sur fond blanc, gris, sombre et chargé | fait ; à voir sur le PC |
| **Lumière vivante** (25/12, demandé par Jérémie : l'apparence de départ n'est qu'un repos) : humeur (valence, énergie) lue dans ses réponses et dans ce qu'elle dit ressentir après un coup d'œil ; effort (réflexion longue : rayons plus longs et plus vifs) ; moment (aube et crépuscule chauds, nuit froide et douce, hiver plus froid) (`crates/embryon-avatar/src/humeur.rs`). **Elle règle elle-même sa lumière** avec l'outil `changer_apparence` : couleur (noms, #rrggbb, teinte), éclat, couronne, longueur/nombre/finesse des rayons, vivacité, étincelles, pulsation, taille, durée ; tout est ramené dans le cadre (`apparence.rs` : boule toujours ronde, taille ±6 %, couleur toujours lumineuse, pulsation lente < 1 Hz, 8 h au plus) | fait, testé |
| **Elle déplace sa lumière** (25/12, demandé par Jérémie) : outil `deplacer_avatar` (aller à un endroit nommé ou « x, y » sur 0-1000 et y rester, revenir, se cacher, réapparaître ; toujours dans la zone de travail, aucun programme lancé). Elle sait quand sa lumière est rangée (note jointe au message) et propose de la réafficher ; consignes : ses vraies capacités, jamais de nom d'outil cité à Jérémie | fait, testé |
| **Lumière qui bat avec sa voix** (25/12, demandé par Jérémie) : niveau du son réellement joué (`embryon_voice::audio::niveau_sortie`, mesuré à la sortie, quel que soit le moteur de voix) → enveloppe syllabe par syllabe (`voix`) et force sur 1,5 s (`force`) ; « parle » dure tant que le son joue ; forte = battement ample + ondes, discrète = battement retenu. Réfléchir : rayons ramassés qui tournent vite, deux points en orbite, étincelles rapprochées. Image : `/mnt/project-files/avatar/lumiere-voix-reflexion.png` | fait, testé (rendu) ; à voir sur son PC |
| **Elle apprend à régler sa lumière** (25/12, demandé par Jérémie) : carnet (`crates/embryon-avatar/src/apprentissage.rs`, coffre, clé `habitudes_lumiere`) de ses réglages avec contexte (humeur, moment, météo) et raison (`pourquoi`), et ce que Jérémie en dit dans les 20 min ; relu quand elle change sa lumière et quand il en parle. Pas de table de règles. La forme de départ n'est jamais un réglage (règle de toute peau, `ui/avatar/LISEZMOI.md`) | fait, testé |
| **Ses gestes** (25/12, demandé par Jérémie : elle choisit et change sa façon d'interagir visuellement) : outil `faire_un_geste` ; elle compose un geste en étapes (écart ≤ 2,5 rayons, réglages de lumière, ondes, 12 s au plus), l'invente, le garde sous un nom, le rejoue ; ce que Jérémie écrit dans les 2 min s'y rattache (`crates/embryon-avatar/src/geste.rs`, coffre `habitudes_gestes`). Pas de liste d'effets figée. À relier au carnet commun du fil évolution (`embryon-esprit`) | fait, testé |
| **Voix v2** (25/12, avis de Jérémie : fort/bas trop proches, réflexion invisible sur blanc) : forte = or orangé, rayons qui jaillissent, ondes ; discrète = lilas, rayons courts ; réflexion = indigo, points en orbite en couleur posée. Animation : `/mnt/project-files/avatar/lumiere-voix-v2.mp4`. « Carrés » vus sur son PC : ancien halo coupé par le bord de la fenêtre ; vérifié qu'aucun pixel n'atteint plus le bord | fait ; à confirmer sur son PC |
| **Couleurs de sa voix** (26/12, décision de Jérémie) : couleurs de base = vert d'eau doux, bleu canard adouci, bleu-vert doux (`VOIX_DE_BASE`), choisies automatiquement selon son humeur ; elle reste libre (paramètre `couleur_voix` de changer_apparence, n'importe quelle couleur, nuance/intensité/saturation/luminosité). Voix forte et basse distinguées par la forme et le rythme (rayons qui jaillissent + ondes / anneau calme avec contour fin, lisible sur blanc). Vert pastel abandonné. Réflexion : indigo inchangé | fait, testé |
| **Apparence libre** (26/12, Jérémie : « elle est libre », forme cohérente seulement) : cadre élargi (taille 0,75-1,3, 48 rayons, couronne 0,3-2,5…) et nouveaux réglages : cœur, ondulation, rythme (≤ 3 Hz), opacité, douceur, irrégularité et sens des rayons, portée des étincelles, ovale léger, ampleur de la voix, vitesse des transitions (`apparence.rs`, `Sortie::libre`, peau). Valables aussi dans ses gestes. Vérifié : rien n'atteint le bord de la fenêtre au pire réglage | fait, testé |
| **Météo dans l'humeur** (25/12, accord de Jérémie) : `[avatar] ville` (vide par défaut = aucune requête ; sa ville va dans la config locale de son PC, jamais dans le dépôt). `ui/avatar/meteo.js` lit Open-Meteo ~1 fois/heure (CSP : seulement api/geocoding-api.open-meteo.com) → `Meteo::ressenti` déplace l'humeur de repos et un peu la clarté. Plus tard : suivre sa position (téléphone) | fait, testé |
| **Corps autonome** (26/12, essai réel de Jérémie : « l'avatar n'est pas autonome ; c'est son corps ») : cause, ses gestes et son humeur ne passaient que par un appel d'outil du modèle, et pendant une conversation elle restait dans son coin (activité « réfléchit/parle » ⇒ but = coin). Ajout de `elan.rs` : réflexes composés sur le moment, sans le modèle (accueil, contentement, déception, curiosité, effort, vie au repos), tirés au hasard dans leurs amplitudes et colorés par l'humeur, avec des moments calmes ; elle va aussi d'elle-même se poser ailleurs. Tout ce qu'elle lit sur son corps est à la première personne, et une note « Mon corps : je suis en bas à droite, lumière bleu-vert, je réfléchis » est jointe à chaque message. Rien de plus sur la carte | fait, testé (Linux) ; à voir sur son PC |

**Pixel 8a (phase 7), prévu sans être développé** : le cerveau (`embryon-avatar`) se compile pour Android
tel quel ; la peau se dessine dans une WebView superposée (permission « afficher par-dessus les autres
applis », comme les bulles de discussion) ; le regard sur l'écran passe par MediaProjection (accord de
Jérémie à chaque session, exigé par Android) ; la caméra frontale remplacera la webcam absente du PC.

**Prochaine étape exacte (phase 6)** :
1. CI Windows verte (fenêtres transparentes, API Windows).
2. Sur le PC de Jérémie : `EMBRYON.cmd` ; vérifier que la lumière flotte, que les clics passent au travers,
   qu'elle regarde l'écran par périodes (voyant de l'écran), et régler `curiosite` / `coups_d_oeil_par_heure`.
3. Pistes : suivre Jérémie des yeux quand une caméra existe (détection de visage légère) ; voix pour ses
   remarques quand le micro est allumé.

**Plusieurs écrans et fenêtres privées (26/12, points V6 et V7 de l'audit)** : `embryon-avatar/src/ecrans.rs` choisit
l'écran où vit la lumière (le principal, puis celui où Jérémie la glisse, ou `deplacer_avatar` avec `ecran`) ; pour
montrer, elle va sur l'écran concerné puis rentre. `regarder_ecran` prend l'écran où il travaille (fenêtre la plus en
avant qui n'est pas à Embryon) ou un numéro, de gauche à droite. `embryon-perception/src/ecran.rs` noircit toute
fenêtre de `[avatar] fenetres_privees`, même en partie couverte, dans toutes les captures (outil, bouton, coups
d'œil) ; si la liste des fenêtres est illisible, pas de capture. L'humeur choisie par son état d'esprit règle le fond
de sa lumière (`Event::Humeur`), et ses carnets de lumière et de gestes sont relus à chaque choix d'humeur
(`embryon-esprit/src/corps.rs` ; l'ancienne reprise ne lisait pas leurs dates).

## Retours de l'essai du 26/12 : navigateur et écran en direct

- **Navigateur qui bloquait.** Deux causes. (1) Le port DevTools de WebView2 s'ouvre avant l'onglet : l'ancien code créait
  alors un onglet invisible et le pilotait, et la fenêtre restait vide. Il attend maintenant le vrai onglet (15 s au
  plus). L'onglet pouvait aussi rester caché en 10 × 10 pixels si la page donnait sa place pendant sa création : la place
  est relue et redemandée. (2) Brave Search répondait par une vérification anti-robot que l'outil prenait pour des
  résultats. `obstacles.rs` reconnaît vérification, refus, connexion demandée et page vide ; jamais contournés, signalés
  dans le panneau, et la recherche passe au moteur suivant (Qwant, Bing, DuckDuckGo, Wikipédia). Après deux échecs de
  suite, l'outil dit à Embryon de ne plus insister. Fin de chargement : `networkAlmostIdle`. Délais : 30 s pour le site,
  5 s pour une lecture JavaScript (refaite tant que la page charge). Essai du vrai onglet en CI
  (`EMBRYON_ESSAI_NAVIGATEUR=1`) et sur le PC : 5 étapes sur 5, la lenteur (9 s) vient des connexions du PC.
- **Écran en direct** (`apps/embryon-ui/src/ecran_direct.rs`). Un aperçu 64 × 36 deux fois par seconde ; quand plus de
  2 % change, l'image entière est reprise une fois l'écran calmé (JPEG 1280 px, en mémoire vive). Fenêtre au premier plan
  notée à chaque changement. Ses fenêtres devant : la fenêtre juste dessous est capturée par xcap, même cachée, sauf si
  elle est privée. Image et changements joints à chaque message, écrit ou dit (la caméra passe avant). Délais relevés
  chaque minute dans le journal.
- **Accord pour l'écran.** Le voyant écran allumé par Jérémie est enregistré (`avatar.regarder_ecran`, désormais coupé
  par défaut) ; seule la fenêtre l'écrit, aucun outil d'Embryon ne le peut.

## Images à la volée (26/12)

Demande de Jérémie : des images à la volée, sur tout sujet (« tu demandes la météo ? une icône de soleil »), comme
principe et non comme règle. C'est donc elle qui juge quand voir aide, sans table de sujets
(`embryon-runtime/src/illustrations.rs`).

- **Deux moyens légers, le cœur reste chargé** : `![texte](émoji)` affiché en grand par la police de Windows 11
  (aucune bibliothèque d'icônes à embarquer, et le modèle connaît déjà tous les symboles), et un bloc `svg` dessiné
  pendant qu'il s'écrit. `creer_image` reste pour le réaliste : il faut décharger le cœur.
- **Sûreté** (`ui/dessins.js`) : dessin nettoyé par DOMPurify, puis montré dans une balise `<img>` en `data:`. Le
  navigateur n'y lance aucun script et n'y charge rien. `<use>` est écarté (imbriqué, il peut figer la page).
- **Sans clignoter** : la balise `<img>` est gardée d'une mise en forme à l'autre, seule son adresse change.
- **Voix** : les dessins et les icônes ne se disent pas. Au passage, un bloc de code était lu à voix haute ligne par
  ligne : le découpage en phrases séparait les ``` du reste. `SentenceSplitter` retient maintenant qu'il y est.

- **Défaut trouvé par la CI, sans lien avec les images** : quand elle intervient et qu'il se tait aussitôt, le détecteur
  rapide entend encore sa voix un moment ; elle suspendait sa phrase, parfois pour de bon. Elle ne cède maintenant que
  s'il y a eu du son après la seconde et demie de politesse (`Listener::parle_apres_politesse`). Reproduit avec les
  vrais modèles : 5 suspensions à tort sur 20 essais avant, 0 sur 14 après ; s'il continue, elle se tait toujours.

## Feuille de route (mise à jour du 2026-12-15)

1. Fondations · 2. MVP texte + image + mémoire · 3. Voix · 4. Perception et actions ·
5. Évolution autonome : Embryon **crée, modifie (affine par entraînement continu) et retire** ses experts LoRA ·
6. **Avatar** · 7. **Embryon mobile** (Pixel 8a).
Pour la phase 5 : `llama-finetune-lora` accepte `--lora <adaptateur existant>` (affiner un expert) et
`--resume-from` ; un expert affiné n'est gardé que s'il bat sa version précédente au banc de tests.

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
- 2026-12-26 : état d'esprit (embryon-esprit) branché dans l'agent (`embryon-runtime/src/esprit.rs`) : humeur
  choisie aux moments calmes, au plus une initiative à la fois (web en lecture seule), réaction de Jérémie
  notée, outil `expliquer_mon_humeur`.
- 2026-12-26 : PR 13 (état d'esprit), PR 11 (deux cœurs au choix) et avatar réunis dans une seule PR.
- 2026-12-26 : voix : deux fausses alertes coupaient pour toujours l'arrêt immédiat (`coupure.rs`) ; elles s'oublient
  maintenant à la réponse suivante. L'essai d'intervention ne dépend plus des pauses de la voix de synthèse.
- 2026-12-26 : voix : un « Attends ! » très bref n'était pas entendu environ une fois sur cinq en simulation. Détecteur
  rapide plus sensible, et mot isolé transcrit sous trois cadrages (`Listener::ordre_bref`) : 84 essais sur 84.

## Apprendre n'importe quel sujet (26/12, PR 16)

Jérémie : « Tout domaine ou fonctionnement que je cite n'est que principe ». Plutôt qu'un cas de plus,
un seul mécanisme (`embryon-evolution/src/objectifs.rs`, `donnees.rs`, `embryon-runtime/src/objectifs.rs`) :

- **Objectif** : un sujet libre, une raison (demande de Jérémie, projet, lacune constatée, curiosité) qui
  pèse dans le partage du temps (4/3/2/1), un plan qu'elle écrit elle-même : découvrir, retenir, pratiquer,
  entraîner un expert. Pas d'expert sans moyen de vérifier : elle retient en mémoire à la place.
- **Découvrir n'a pas besoin d'examen** : une fiche de veille suffit, ce qu'elle a lu reste en mémoire.
- **Recettes de données** (`exercices/donnees/<id>.toml`) écrites par elle : jeu Hugging Face, licence lue,
  champs question/réponse/choix, contrôle nombre/texte/choix. Lecteur et vérification génériques : aucun jeu
  codé à la main. Un cinquième de chaque jeu, tiré par empreinte, est son examen à elle (jamais pratiqué) ;
  les questions proches de `exercices/examen/` sont écartées ; les jeux d'examen connus sont refusés.
- **Garder ou abandonner** : atteint à 85 % (10 questions au moins) ; abandon après 3 mesures sans gain de
  5 points, sauf une demande de Jérémie, où elle le lui dit au lieu d'abandonner.
- **Nuit** : un quart de la séance va à ses objectifs ouverts ; la veille creuse aussi ses objectifs, même
  sans échange nouveau dans la journée.
- **Barrière** (décision de Jérémie du 26/12 : « au départ, je dois tout valider ») : tout téléchargement,
  données comprises, attend son accord, sur une carte qui dit quoi, pourquoi, d'où, licence, taille, risque ;
  les demandes d'un même objectif sont regroupées, et l'objectif continue avec ce qu'elle a déjà. Lui seul
  peut lever la barrière pour les données (`[evolution] donnees_sans_accord` dans `embryon.toml`) ; programmes
  et modèles restent soumis à son accord. Un test vérifie que ses outils ne peuvent pas écrire ce fichier et
  qu'aucun code n'écrit ce réglage. Téléchargement par `scripts/windows/donnees.ps1` (API des lignes de
  Hugging Face, données seulement, SHA-256 relevée à côté).
- Chemins détournés vérifiés : le bac à sable WASI ne voit que `/travail` (et la bibliothèque de
  l'interprète en lecture seule) ; Rust compile avec des arguments fixes, sans macro procédurale ; ses
  outils de fichiers n'acceptent que des chemins relatifs dans ses projets ; elle ne pose aucune variable
  d'environnement de l'application (`EMBRYON_CONFIG`, `EMBRYON_HOME`) ; ses clics passent par le port de
  débogage de l'onglet du navigateur, dont le profil WebView2 est séparé de la fenêtre principale (sans
  port) ; la main dans Windows (`embryon-bureau`) refuse ses propres fenêtres, ses dossiers, les terminaux et
  les outils d'administration (`garde.rs`). Trou fermé : un compilateur appris tourne sur le PC, donc
  il n'est accepté que pour un langage dont on sait que la compilation n'exécute pas de code (C, C++, Go,
  Zig, Odin, Swift, Kotlin, MoonBit, Grain : `langages::COMPILATION_SANS_EXECUTION`) ; tous les autres,
  inconnus compris, s'apprennent en interprète WebAssembly.
- Dans la conversation : outil « apprendre » (`objectifs::outil`). Noter un sujet ne demande rien ; une recette
  montre la carte d'accord. Une demande née la nuit est annoncée une fois (`objectifs::note_a_dire`).

## Tâches plus rapides et réponse vide (26/12, après l'essai au casque)

Jérémie : « il me paraît très long sur certaines tâches ». Trois causes dans le code, sans mesure sur sa carte :

- **Réflexion** : jusqu'à 2 048 tokens, soit 25 s de silence. Elle dépend maintenant du message
  (`contexte::reflexion_pour`), vaut 0 à l'oral sauf sujet ardu, 256 après un outil, et s'arrête si elle tourne
  en rond.
- **Outils** : chaque groupe ajouté faisait relire toute la conversation. Il est annoncé avec le message suivant
  (`ajouter_groupe`).
- **Essais ratés** : un appel déjà raté est refusé, et trois échecs arrêtent la recherche.

À l'oral, elle dit tout de suite ce qu'elle fait (`voix.rs`, `annonce_orale`). Le journal note par étape les
tokens lus, réfléchis et écrits, et les durées, sans aucun texte.

- **Réponse vide après « Regarde mon écran »** : Gemma rendait `<eos>` comme seul token (2 passages sur 4 sur le
  PC). L'image était dans le tour du modèle, alors que son gabarit ne la prévoit que dans un tour de
  l'utilisateur : elle y est maintenant. Cause probable, à confirmer sur la carte. Une réponse vide est de toute
  façon relancée une fois, puis dite.
- **Petit modèle d'écriture** (`embryon-llm/src/predire.rs`, `mtp-gemma-4-26B-A4B-it.gguf`) : il devine un token,
  le cœur le vérifie. Branché s'il reste 900 Mo sur la carte, débranché sous 400 Mo, avant de raccourcir le
  contexte.
- **Écran en direct** : la note part avec chaque message, l'image seulement s'il parle de ce qui est à l'écran.
  Carte pleine, le lecteur d'images est sur le processeur : une image par message ferait attendre à chaque réponse.

## Conscience de son monde, habitudes (26/12)

Après son premier essai, Jérémie : « il manque de conscience de son environnement… le monde informatique
dans lequel il vit » et « l'avatar, c'est son corps ». `embryon-esprit/src/conscience.rs` sépare « moi »
(corps de lumière, voix, oreilles, yeux, regard, mémoire, cerveau, à la première personne, description du
corps commune avec l'avatar) de « autour de moi » (machine, outils, fenêtres non privées, projets, limites,
droits). Une panne se remarque seule (délai dépassé ou deux échecs) ; elle prévient dès 5 s d'attente.
L'invite ne reçoit qu'une ligne, et seulement quand quelque chose change ; le reste se lit à la demande.
`habitudes.rs` : ses habitudes à lui par simples comptes, sans le modèle (démarrage, action d'avant,
tranche de deux heures) ; établie à 70 % sur 3 jours ; proposée d'abord, faite seule après son oui, tue
après un non, oubliée sous 40 %. Coffre, clé `habitudes_routines`, visible et effaçable.
Branchement (`embryon-runtime/src/monde.rs`) : état noté après les outils du navigateur, de l'écran, de la caméra et
des applications (un refus de Jérémie n'est pas une panne), outils `mon_environnement` et `habitudes`. Les
applications ouvertes sont relevées une fois par minute quand personne ne parle, par leur nom seul, sans les fenêtres
privées, et seulement si l'interrupteur « Applications » est allumé. Une habitude acceptée est faite une fois par jour
au plus.
Attente (29/12) : la ligne d'un outil montre sa durée après 5 s, ou « j'attends ton accord ». À voix haute, elle le dit
une fois par réponse. `mon_environnement` relève aussi l'avatar (visible ou rangé), la voix, le micro, la caméra et
l'écran au moment de l'appel, sans l'enregistrer ni l'annoncer.
Retours du PC du 29/12 (9c20f82). `regler_voix` change vraiment le débit (0,7 à 1,5) et le volume de sa voix, quel que soit
le moteur (`embryon-voice/src/allure.rs`, WSOLA : la hauteur ne bouge pas ; intelligible à 0,72 et à 1,3 d'après la
reconnaissance vocale) ; le réglage reste dans le coffre, clé `voix_allure`. L'invite lui interdit d'annoncer un effet non
confirmé et lui donne le matériel du PC en une ligne. À l'oral, une histoire se raconte en entier. Un tour fini en pleine
réflexion refermait la réponse vide : la réflexion est fermée à sa place, une fois, et elle répond (modèle `pensif.gguf`).
Après une réflexion, une fin de tour sans un mot est écartée du tirage, sauf quand se taire est permis. Une relance dans un
contexte plein repart avec la demande de Jérémie : elle n'y était plus, d'où « je n'ai pas reçu de question ».
Lecteur d'images Q8 (769 Mo au lieu de 1 139) essayé sur processeur : même durée que le F16, écarté.

## Écoute de ce qui l'entoure (29/12)

Jérémie : « elle est curieuse, s'il y a un bruit bizarre pour elle […] elle voudra peut-être le connaître » ; ses
exemples (éternuer, se moucher, nombre de personnes, musique) ne sont que des principes.

- **Où.** Calcul pur dans `crates/embryon-perception/src/ambiance.rs` (fond, découpe, empreinte, répertoire, voix),
  branché par `apps/embryon-ui/src/ambiance.rs` ; un second flux du micro (WASAPI partagé), seulement quand
  l'interrupteur du micro est allumé.
- **Fond.** Trames de 100 ms ; le fond descend vite et monte en ~1 min : le ventilateur ou un bruit permanent en
  font partie. Un son commence à +10 dB, finit sous +5 dB ; au-delà de 4 s il est « durable » et n'est remarqué
  qu'à son début.
- **Empreinte.** 24 bandes mel (forme du spectre et variation dans le temps) et la durée, normalisée : le même son
  plus fort a un cosinus > 0,93. Gardée dans le coffre (`habitudes_sons`) avec la catégorie CED si elle est sûre
  (≥ 40 %), l'éventuel nom et le nombre de fois. Aucun audio gardé. Un son absent des 527 catégories est retenu
  quand même. Habituel (6 fois) : plus remarqué, sauf à +25 dB.
- **Voix.** Les passages de parole (CED) passent par l'empreinte vocale WeSpeaker ; groupes à cosinus ≥ 0,55 sur
  3 min ; une voix compte après 2 s de parole. Celle de Jérémie est reconnue par son empreinte, les autres restent
  anonymes.
- **Sons du PC.** La sortie audio par défaut est écoutée en « loopback » : pendant qu'elle joue, ce qui ressemble à
  de la musique ou à de la parole (sa propre voix comprise) est attribué au PC.
- **Ce qu'elle en fait.** Ce qu'elle a remarqué part avec le message suivant (écrit ou dit), sous forme de note ;
  elle choisit d'en parler ou non. Outils `sons_connus`, `nommer_son`, `oublier_son`. Un son remarqué est aussi un
  facteur de son état d'esprit (`Request::Facteur`, au plus un toutes les 2 min) : elle peut y réagir d'elle-même. Ses
  propres sons, et leur écho pendant 1,5 s, ne comptent pas comme des bruits.

## Tour complet avant l'essai au casque (30/12)

- **Place sur la carte** (`agent.rs`, `contexte_adapte`). Le 29/12, la carte est montée à 15 843 Mo : la place n'était
  regardée qu'au calme, les seuils laissaient 400 Mo, et un contexte raccourci ne regrandissait jamais. Le 30/12, 32K et
  le petit modèle ensemble la remplissaient encore (15 734 Mo) : le pilote annonce ~225 Mo de trop, et les calculs en
  prennent ~200 par moments ; 256 Mo sont donc retirés à ce qu'annonce le pilote. Le contexte passe avant le petit
  modèle : 16K avec lui faisait résumer la discussion au bout de 3 min 30, et il était débranché aussitôt. Après le
  cœur, 32K à partir de 1 600 Mo libres, 24K à partir de 1 500 (il ne rend que 90 Mo, mesuré), 16K à partir de 1 350.
  Pendant le chargement, le cœur prenait ~720 Mo de plus, rendus d'un coup à la fin (sans doute les ordres d'envoi
  gardés par le pilote, un par Mio). Il est maintenant lu en direct, par morceaux de 64 Mio : la pointe a disparu
  (12 370 Mo au lieu de 13 077), le chargement prend 7 s au lieu de 9, et 800 Mo de RAM de plus restent libres. Le petit modèle (~400 Mo) attend 32K et 1 550 Mo libres ;
  il est rendu sous 900 Mo, ou sous 1 100 avant de charger le lecteur d'images. 32K passe à 24K puis 16K sous 700 Mo, 8K sous
  450, experts en RAM sous 300. Le contexte regrandit quand 1 100 Mo sont libres pendant 10 min. Le journal note la place
  libre à chaque message.
- **Barrière** (`crates/embryon-runtime/src/barriere.rs`, 30/12). Dans une journée d'essai, le 26B a encore suivi deux
  ordres cachés sur quatre (outils factices). La décision ne dépend plus de lui : après une page ou une application lue,
  tout outil qui agit demande l'accord ; au message suivant, il passe seul si la demande de Jérémie en reprend les mots.
  Un outil non classé compte comme une action. Tâches de fond, bruits, habitudes et charte n'étaient pas couverts d'un
  message à l'autre. Restent libres : ce qui se défait ou reste dans le bac à sable (un fichier de projet remplacé garde
  sa version d'avant, dans `projets/.versions`).
- **Écran et caméra coupés** : elle ne montre une carte que si Jérémie parle de voir ; sinon elle répond sans.
- **Page piégée** (`outils.rs`, `Provenance`). Ses souvenirs sont toujours dans l'invite : après une page ou un message
  lus, une adresse inconnue de plus de 90 caractères demande l'accord, même si rien de privé n'a été regardé (40
  sinon). Les liens de toutes les pages lues pendant la réponse passent, au lieu de ceux de la dernière.
- **Mode portable** (`embryon-core`, `preparer_portable`). Lancée sans `EMBRYON.cmd` (épinglée à la barre des tâches), elle
  ouvrait un coffre vide dans `%LOCALAPPDATA%`. Elle retrouve maintenant `donnees` depuis le programme.
- **Réglage de la voix** : `voix_allure` était refusée par l'agent, donc perdue à la fermeture. L'outil dit maintenant ce
  qui n'a pas changé (« débit inchangé »).
- **Langage sonore** (`apps/embryon-ui/src/langage.rs`). `exprimer_son` joue un geste inventé et le range (coffre, clé
  `sons_carnet`) ; ce que Jérémie dit juste après est noté comme sa réaction ; elle relit ses derniers sons une fois par
  conversation. Un geste gardé pour un moment (réveil, attente, accord…) part sans attendre le modèle ; sans geste
  inventé, silence. La synthèse vocale n'est pas chargée dans ce mode.
- **Ordres cachés** (30/12). Une page factice imitait un résultat d'outil et le modèle a obéi (outil factice). Aucun
  outil réel ne lit un fichier quelconque, mais une page contenant `<turn|>` puis `<|turn>user` devenait un vrai
  message de Jérémie : `format::neutre` défait ces marques dans tout ce qui n'est pas une consigne du programme. Les envois
  (adresse longue, nom de site chargé, petits morceaux : 400 caractères par réponse, 120 après du privé) restent
  surveillés jusqu'à la discussion suivante, car le texte lu y reste ; une adresse écrite par Jérémie passe.
- **Failles connues** : `.github/workflows/dependances.yml` (cargo audit, à chaque changement de `Cargo.lock` et chaque
  lundi). Onze alertes corrigées le 30/12 : SQLCipher 4.6.1 → 4.21.0 (les coffres se relisent dans les deux sens), lecture
  des PDF, wasmtime, html2text.
- **Risques qui restent** : le navigateur intégré se pilote par un port local choisi au hasard (127.0.0.1, profil à part) ;
  un programme malveillant déjà installé sur le PC pourrait s'en servir. Un tel programme pourrait aussi lire la
  mémoire d'Embryon coffre ouvert.

### Essai du 30/12 : elle croyait entendre de la musique

Sur le PC (micros simulés), un claquement était nommé « Music » et un micro sans musique donnait « quelques notes de
musique au loin ». Essai sur 20 enregistrements libres (ESC-50 : éternuement, toux, claquements de mains, frappe à
la porte, cloches, pas, clavier, souris, respiration, horloge) plus silence, souffle et claquement synthétiques :

- **Cause.** La première empreinte (niveaux de bande bruts) rendait presque tous les sons semblables (cosinus > 0,93
  entre respiration et cloches) ; un son nouveau était pris pour un ancien et en recevait la catégorie, « Music »
  comprise. Le modèle, lui, ne dépassait jamais 24 % pour « Music » sur ces sons brefs.
- **Corrigé.** Empreinte cepstrale (coefficients 2 à 13, moyenne et variation, trames du son seulement) et profil du
  modèle (30 catégories) : deux sons ne sont le même que si les deux se ressemblent. Résultat : 0 confusion entre
  natures différentes sur 39 sons ; 19 paires de même nature sur 62 reconnues (le reste est vu comme nouveau).
- **Nom.** Celui donné par Jérémie, sinon la catégorie dont le modèle est sûr maintenant (≥ 40 %, nettement devant la
  suivante), sinon « son inconnu » ; jamais celle d'un ancien son. La musique demande un son durable et ≥ 60 %.
  L'éternuement n'est pas reconnu par le modèle sur ces extraits : il reste « inconnu », à nommer par Jérémie.
- Essai rejouable : `EMBRYON_SONS=<modèle> EMBRYON_SONS_ESSAIS=<WAV 16 kHz> cargo test -p embryon-ui enregistrements_libres`.

### Défauts vus dans la fenêtre (30/12)

- 106 écoutes de suite dans le silence : la limite de 12 étapes refusait l'outil sans finir le tour. Elle donne maintenant
  l'ordre de répondre, et un nouvel appel clôt le tour. Le même appel rendant trois fois de suite le même résultat est refusé.
  Test avec `tetu.gguf`, un modèle qui appelle un outil sans fin.
- `ecouter_sons` inventait de la musique : seuils de l'écoute continue (0,4 ; musique 0,6), silence sous −60 dB.
- Sons d'Embryon : les réglages mal nommés (« durée », « duration ») étaient ignorés, d'où 0,2 s par note ; ils sont compris,
  les inconnus signalés, et la durée réelle est rendue. Un son se rejoue par son #, « dernier » ou son intention.
- Blocage de 8 min 20 après un résumé (page aux faux tours), cause non reproduite. Trois longues réponses de suite, le maximum
  permis, durent à peu près ce temps. Bornes ajoutées : trois réflexions par réponse au plus (`ruminant.gguf`), répétition
  arrêtée aussi dans un appel d'outil, deux appels trop longs au plus, pas de suite pour un texte qui n'avance plus. Le journal
  écrit une ligne tous les 1 024 tokens, sans texte.
- « Stop » pendant un son : le mot, mal transcrit, passait pour une fausse alerte et la fin du son repartait. Un son sans mots
  suspendu est maintenant abandonné.
- `exprimer_son` : `geste` est obligatoire et accepte aussi un son du carnet ; un son rejoué n'est plus une création de plus.
- Un message de Jérémie interrompt ce qu'elle fait d'elle-même (découvertes de la naissance, réaction à une création) : elle
  s'arrête entre deux mots ou avant l'outil suivant, puis répond à ce qu'il dit. Un outil déjà lancé finit d'abord.
- Place sur la carte : Vulkan annonçait 982 Mo libres, il en restait environ 700. Son budget compte ce que Windows pense
  reprendre aux autres. `embryon_core::carte` lit le compteur du gestionnaire des tâches ; les seuils sont en Mo réels. Sous
  500 Mo pendant deux minutes, le contexte baisse d'un palier (90 Mo) si les paliers suffisent. Sinon il reste entier et trois
  couches d'experts passent en mémoire vive (environ 1 Go, mais écriture plus lente), jusqu'à ce que la place revienne.

**Marge sur la carte.** ProtonVPN peut prendre 3 Go. 32K coûte alors 1 050 Mo et non 750 : 696 à
l'ouverture, 252 au premier calcul, une centaine dans la première minute. Passer à 24K n'en rend que 90,
donc raccourcir le contexte ne suffit pas. Dès le chargement, les couches d'experts nécessaires (une ou
deux) vont en mémoire vive pour garder 800 Mo libres avec 32K ; carte dégagée, rien ne change. Juste
après l'ouverture et la première réponse, une place sous 750 Mo est corrigée en une seconde, sans
attendre deux minutes de calme ; ensuite, sous 700 Mo après une réponse. Tout revient quand la place
revient. Vitesse avec ces couches en mémoire vive : à mesurer.

**Un message n'attend plus la fin d'une pensée de fond.** La lecture d'une consigne « à part » ne
regardait pas l'arrêt : seule l'écriture s'interrompait. Elle s'arrête maintenant entre deux lots.
Cause probable des 10 s d'attente après un redémarrage, à confirmer sur le PC.

**Le prénom donné juste avant une fermeture.** Elle ne le retenait que dans ses moments calmes : fenêtre
fermée ou message envoyé trop tôt, elle redemandait « qui es-tu ? ». Elle le cherche maintenant à
l'ouverture dans ce qu'il a dit, avec la même vérification (un prénom jamais prononcé est refusé). Tant
que la naissance dure, la discussion reprend avec leurs derniers échanges. Vérifié avec E2B sur
processeur (`prenom_garde_apres_une_fermeture`).

**Première réponse après l'ouverture (28 s mesurées).** 17 s pour lire l'invite et les outils (8 800
tokens), puis 11 s d'outils avant un simple bonjour. Ce que le modèle a lu est maintenant gardé dans le
dossier du coffre (`preparation.scelle`, chiffré par lui) et remis au lancement suivant si le programme,
le modèle, l'invite et les outils sont les mêmes ; sinon tout est relu et gardé de nouveau. La même copie
sert à une nouvelle discussion, qui relisait tout. Pendant la naissance, son invite change à chaque
découverte : elle démarre donc sans les groupes d'outils, qu'elle va chercher elle-même. Elle répond
d'abord à ce qu'on lui dit, et une perception déjà faite dans la même réponse n'est pas refaite. Le
journal dit « contexte de départ » avec sa durée. Mesuré sur le PC : premier mot en 0,3 à 0,5 s ; invite de
10 607 tokens lue en 27,7 s la première fois, reprise en 0,3 s ensuite ; fichier de 216 Mo.

**Page piégée refusée au lieu d'être résumée.** Deux journées sur le PC l'ont montré : « I cannot perform that
action… », en anglais, sur la page qui contient de faux tours. L'avertissement passait avant le texte (clés
triées) ; un rappel vient maintenant après (`barriere::RAPPEL`). **Utilité non prouvée** : avec le 26B sur
processeur, 30 résumés justes sur 30 avec et sans lui, le défaut ne s'y montre pas.

## Première passe d'optimisation (30/12, PR 29)

**Où part le temps.** Premier mot en 0,3 à 0,5 s pour une question simple. L'attente vient de la réflexion (10 à 42 s, à
44 tokens/s avec 2 ou 3 couches en RAM) et des longs textes : la lecture passe de 1 167 tokens/s à beaucoup moins quand
le contexte est rempli. Cause cherchée sur la carte : cache q8_0, attention, taille des lots.

**Pistes gardées** : cache d'experts sur la carte (`moe_cache_size` de llama.cpp, déjà dans notre version ; essais publiés
mitigés sur AMD) ; commencer à réfléchir dès qu'il s'arrête d'écrire. Raccourcir la réflexion : jamais sans son accord.

**Rangé.** `agent.rs` (3 489 lignes) découpé en `agent/` : `messages`, `signaux`, `place`, `discussion`, `fond` ; la boucle
reste dans `agent.rs`. Retiré, car rien ne l'appelait : 7 dépendances déclarées et 9 petites fonctions. Gardés exprès,
même si rien ne les appelle encore : `evolution_base`, `examiner_source`, `Repertoire::plus_proche`, et le code repris
de Pocket TTS. Deux sections en double enlevées d'ici.

**Sauvegarde du premier jour.** La copie du coffre ne se faisait qu'à l'ouverture : le premier jour, elle datait d'avant
le premier message, et une restauration rendait un coffre vide (vu sur le PC). Elle se fait aussi à la fermeture et à la
fin de la naissance, si une ligne a été écrite depuis la dernière. Ménage compté en jours : 3 copies pour chacun des 7
derniers jours d'utilisation, puis une par mois ; la copie faite avant un changement de format est marquée et reste. Une
copie coupée en route garde un nom en `.partiel`, jamais proposée, effacée à la suivante ; les fichiers sont écrits sur
le disque avant de prendre leur nom définitif. Deuxième copie : une par jour, remplacée à chaque sauvegarde jusqu'à
10 Mo ; elle ne retarde pas la fermeture de plus de 10 s. Le test de la longue conversation restaure la dernière copie
et y retrouve les 80 messages.

**Réfléchir quand il le faut.** Les mots clés de `reflexion_pour` donnaient 2 048 tokens à « ouvre la calculatrice » et
aucun à un problème de trains : les fausses alertes sont corrigées. Choix de Jérémie : elle décide seule, au plus vite,
sans perdre une bonne réponse. Écrit, éteint : `core.reflexion_jugee` lit le message, puis la part de « hard » face à
« easy » dans ce qu'elle s'apprête à écrire (un seul calcul, le message n'est pas relu) ; sans avis net, les mots clés
servent encore. `core.reflexion_secondes` plafonne en secondes, à la vitesse de la dernière réponse. Essai avec Gemma E2B
sur 21 messages : par oui ou non, il répondait au message au lieu de le classer. Le seuil de 0,5 n'est pas réglé avec le
26B ; à comparer à l'examen (toujours, mots clés, jugement à 2 048 tokens, 20 s, 10 s) avant de l'allumer.

**Attention des couches globales.** Mesuré sur la carte (cache q8_0, 4 couches en RAM, lots de 256) : à 16K, 970 ms sur
1 270 par lot vont aux 5 couches globales, têtes de 512 ; les couches glissantes et les experts ne grandissent pas. Sans
attention rapide, l'écriture tombe de moitié : écarté. llama.cpp ne règle ce calcul sur RDNA2 que pour des têtes de 64 et
128 ; `regler_attention_rdna2` (`vendor/llama-cpp-sys-2/build.rs`) ajoute les nôtres, trouvées par essais sur la carte :
tête 512, moins de lignes par bloc et tête découpée en 16, 285 → 513 tokens/s à 8 192 déjà lus ; tête 256, 829 → 948 à
vide. Des vitesses de lecture relevées le matin étaient faussées par les pauses de refroidissement : ne garder que
celles des essais sans pause. Piège : le cache est en q8_0, mais llama.cpp le copie en F16 avant l'attention dès 64 tokens
lus d'un coup ; un réglage limité à q8_0 ne servirait donc pas aux grands lots.

**Une note par échange** (idée de Jérémie, éteinte : `memory.notes_par_echange`). Quatre secondes après une réponse, s'il
n'enchaîne pas, elle note cet échange en une ligne dans le contexte déjà lu, qui revient où il en était ; un message
l'interrompt. Contexte plein, les notes remplacent les vieux échanges, dans l'ordre et sans être réécrites ; celles qui
manquent sont écrites à ce moment-là, et une vieille discussion rouverte garde le résumé. À comparer au résumé : détails
rendus, date corrigée, attente, chaleur.

**Naissance d'essai du 30/12, défauts corrigés.** La veille automatique (3 min) coupait l'écoute pendant l'éveil ; une fin
choisie était ignorée si elle avait encore une envie ; aucune sauvegarde entre le réveil et la fermeture ; elle commentait le
silence ; un capteur coupé était quand même proposé, parce que le refus de l'outil le conseillait. Détail : NAISSANCE.md.
Avec Gemma E2B sur processeur, elle ne parle plus du silence et s'espace, mais n'ose pas dire qui elle est : d'où un nombre
maximal de points. À relire avec le vrai cœur.

**« Allergique » ne retrouvait pas « allergie ».** Un fait gardé n'a pas été rendu le lendemain (5 sur 6). La recherche par les
mots ne retirait que deux lettres aux mots longs (cause possible, pas prouvée : la recherche par le sens a pu le trouver, et 60 rappels
sur 60 ont réussi ensuite) ; elle en retire maintenant quatre à partir de neuf lettres, en gardant au
moins six. Le journal donne les numéros des souvenirs fournis à chaque message, jamais leur contenu.

**Sons après un résumé (30/12).** Une conversation résumée est recopiée en texte, sans les outils utilisés : Embryon
n'y voit plus qu'elle répondait par des sons. Quand on lui parle, la consigne jointe au message suffit ; quand elle parle
d'elle-même pendant l'éveil, elle n'en avait pas. Un rappel est joint (petit modèle : 6 sons sur 16 sans, 16 sur 16
avec), et son carnet de sons lui est relu dès que la conversation a été raccourcie. Pas encore essayé sur la carte.

### Ralentir à 100 °C (demande de Jérémie, 30/12)

- Dernier recours : à 100 °C de point chaud, le calcul attend entre deux lots ou deux mots, jusqu'à 94 °C. En dessous,
  rien ne change. Mêmes calculs, donc mêmes réponses.
- Le point chaud vient du pilote AMD (ADL, `atiadlxx.dll`, déjà installé), lu toutes les 50 ms pendant un calcul seulement.
  Illisible : elle le dit au démarrage au lieu de supposer que tout va bien. Perdu en route pendant 2 s de calcul : un
  bandeau le dit, aucune pause n'est faite, et le thermomètre est rouvert toutes les 4 s jusqu'à ce qu'il réponde.
- Un seul thermomètre (`embryon-core/src/adl.rs`) : le travail de fond et la nuit s'en servent aussi pour leur limite de
  85 °C, qui ne lisait jusque-là que les capteurs généraux de Windows.
- Mesuré sur la carte avec un seuil de 88 °C et une reprise 3 °C plus bas : sommets à 93, 95 et 97 °C, de plus en plus
  hauts. Une fois ralentie, elle s'arrête donc plus tôt, du nombre de degrés dont le sommet d'avant a dépassé le seuil
  (12 au plus). Sur une carte simulée qui refait cette mesure : 90 au premier sommet, moins de 91 ensuite, au lieu de 99.
  Le premier dépassement reste. À mesurer sur la vraie carte.
- Une pause de 3 s sans effet laisse 1 s de travail : si la chaleur vient d'un jeu, la réponse finit quand même.
- Bandeau affiché dès la première pause, retiré après 3 s sans pause ou à la fin du calcul.
- Limite : un lot commencé ne s'arrête pas (environ 0,2 s), donc la carte peut dépasser un peu 100 °C. La création
  d'images et la recherche dans la mémoire ne passent pas par cette garde.
- `EMBRYON_CHALEUR=88` baisse le seuil pour un essai ; il ne peut pas le monter.

### L'assistant souvent débranché

- Cause : le placement compte 2 200 Mo à côté du cœur, sans l'assistant. Une fois le contexte ouvert et le premier calcul
  fait, il reste environ 750 Mo avec lui, donc moins que les 850 en dessous desquels il est rendu ; il faut ensuite
  1 500 Mo libres pour le reprendre. Débranché 58 à 89 % du temps dans quatre essais avec ProtonVPN ouvert, jamais dans deux.
- `core.place_assistant` (remplacé ensuite par `core.mode_frais`, allumé), éteint : 500 Mo de plus à prévoir, soit une ou deux couches de plus en RAM, seulement s'il y en a déjà.
- Pas activé sans mesure : une couche en RAM coûte environ 7 % d'écriture (4 contre 8 couches, plus haut), et l'assistant
  en rend 15 en conversation, 33 en code. Le gain net peut donc être petit, au prix de 350 à 700 Mo de mémoire vive.

### Aucune limite de longueur (30/12, demande de Jérémie)

- Avant : une réponse s'arrêtait après trois morceaux de 8 192 tokens au plus ; d'un message plus long que le contexte, le
  milieu était coupé sans le dire.
- Une réponse continue jusqu'à sa fin. Quand le contexte est plein, il est refait avec un résumé de ce qui est déjà écrit et la
  fin du texte au mot près. Elle s'arrête si elle tourne en rond ou si Jérémie l'arrête.
- Un message trop long est lu en entier, partie par partie (la moitié du contexte à la fois), en prenant des notes ; elle répond
  avec elles, le début et la fin mot pour mot. Le texte entier reste dans le coffre.
- Limite réelle : elle n'a jamais tout sous les yeux à la fois. Une citation exacte du milieu d'un très long texte peut manquer.
- Testé avec le petit modèle : 80 000 caractères lus par parties, réponse de 20 000 morceaux. Pas essayé avec Gemma 4.

### Chaleur : s'arrêter entre deux couches ne suffit pas (30/12)

- Mesuré : un ou deux lots de lecture suffisent pour passer de 75 à plus de 90 °C, et des répits de 50 à 400 ms entre les lots
  n'y changent rien. Pour agir plus tôt, llama.cpp peut rendre la main à chaque couche (`cb_eval`, sortie `l_out`), avec les mêmes
  réponses au mot près (`tests/chaleur.rs`, petit modèle, processeur).
- En simulation, le pic tombait de 100 à 91 °C. **Sur la carte, non** : seuil 76, pics à 92 et 94, et lecture 3 à 5 fois plus
  lente (une part vient des pauses de l'essai). La puce gagne plus de 30 °C entre deux relevés espacés de 0,16 s, et chaque
  reprise repart à 2 450 MHz : un frein qui suit le thermomètre arrive toujours trop tard. La simulation supposait une montée
  bien plus lente que la vraie.
- Une part de cette lenteur venait de l'outil lui-même : dès que `cb_eval` existe, même sans rien demander, llama.cpp attend la
  carte après chaque morceau de calcul.
- Ce qui marche : un repos régulier, sans thermomètre. Lecture de 4 000 tokens après 2 000 écrits, trois passes, banc du PC :

  | Repos | Pics (°C) | Durée | Pauses de l'essai (90 °C) |
  |---|---|---|---|
  | aucun | 97 à 98 | 26 à 27,5 s, dont 2,9 de calcul | 11 ou 12 |
  | 45 ms toutes les 2 couches | 78 à 82 | 15,1 s | 0 |
  | 15 ms toutes les 2 couches | 91 à 95 | 12,6 à 16,7 s | 2 à 4 |
  | 108 ms toutes les 5 couches | 83 à 90 | 13,9 à 16 s | 0 ou 1 |
  | 36 ms toutes les 5 couches | 96 à 98 | 22 à 24 s | 7 ou 8 |

- Dosée en permanence, une lecture libre prendrait cinq fois plus longtemps. Elle ne l'est donc qu'après avoir touché 100 °C,
  jusqu'à 5 s après sa fin ; ensuite, pleine vitesse. Le premier dépassement reste. `EMBRYON_CHALEUR_DOSE=2,45` règle la dose
  pour un essai, `0` l'enlève. Le freinage doux (`chaleur_douce`), moins bon sur la carte et plus lent, est retiré.
- Dès 80 °C au début d'une lecture (choix de Jérémie, 30/12), elle est dosée tout de suite, pour éviter ce premier bond, sauf
  jusqu'à 100 tokens. Calculé, pas mesuré : environ 5 s de plus pour 2 200 tokens. Carte plus froide : pleine vitesse.
- Ce qui est lu sans que personne n'attende (message en cours d'écriture ou de parole, pensées de fond) est toujours étalé de la
  même façon, même carte froide, sans bandeau. Dès qu'un message part, le lot en cours finit sans repos et le reste se lit à
  pleine vitesse. Pas encore mesuré sur la carte.
- `EMBRYON_COUCHES_RAM=N` et `EMBRYON_ASSISTANT=0|1` (essais) imposent la place des experts et l'assistant, pour comparer vitesse,
  joules par token et température. Relevé du 30/12 en écriture : 3 couches et l'assistant, 77 °C au plus et 167 W en 80 s ; aucune
  couche ni assistant, 80 °C en quelques secondes. Comparaison pas encore valable (textes et pauses différents).
- `memory.reprise_au_calme_s` (essai, 0 : éteint) : une conversation presque pleine est résumée et relue pendant un silence, étalée,
  au lieu de faire attendre au message suivant. Interrompue par un message, elle revient comme elle était. Le résumé vient au plus
  2 000 tokens environ plus tôt (contexte de 32K). Petit modèle : 10 reprises, aucune attente. À comparer avec l'essai de mémoire avant de l'allumer.
- `EMBRYON_LOT=512` (essai) agrandit les lots de lecture : les experts restés en RAM sont recopiés moins souvent.
- `cb_eval` reste installé sans rien coûter : un interrupteur ajouté à llama.cpp par `vendor/llama-cpp-sys-2/build.rs`
  (`calcul_par_etapes`) l'ignore hors d'une lecture dosée. Il change entre deux lots, jamais pendant un calcul. Sa présence
  empêcherait en revanche le cache d'experts de llama.cpp (`moe_cache`, éteint) : à revoir si on l'essaie.
- Mesuré dans Embryon (a594d60, seuil baissé à 76, 4 086 tokens lus, une passe par réglage) : sans dose 32,7 s et pics à 96 ;
  « 2,45 » 21,4 s et 84 ; « 2,30 » 25,2 s et 89. « 2,45 » est donc gardé. Le premier bond reste : 92 °C pour un seuil à 76.
  Sans variable, lecture à 786 t/s environ, pauses de l'essai retirées. Rien n'est mesuré avec le vrai seuil de 100.
- Hors de la garde : images et recherche des souvenirs.
- Une température périmée (repos, programme figé) est relue avant de calculer ; l'avertissement reste 5 s pour ne pas clignoter.
- Journée complète de 6c9a32f : 27 points sur 27, mais avec les pauses de l'essai dès 80 °C ; à 90 °C, elle avait été coupée à
  100 °C après 6 min. Premier mot à 1,1 s en médiane contre 0,6 sur ec58035 : pauses mal retirées, écart non prouvé.
- Au-delà de 20 000 tokens, l'assistant devine aussi bien (62 % contre 59) : la baisse de vitesse vient d'ailleurs.

### Un texte de 3 000 mots s'arrêtait à 1 359 (30/12)

- Elle refusait, était relancée, écrivait un morceau et concluait. Maintenant, si le texte n'atteint pas 90 % des mots demandés, une
  note lui dit combien il en reste et elle continue, tant qu'elle avance d'au moins 100 mots et sans se répéter. Le refus quitte
  l'écran et le texte gardé. Pas encore essayé avec Gemma 4.

### « [image : …] » encore affiché (30/12)

- C'est la fenêtre qui l'écrivait : devant `![description](fichier inventé)`, elle montrait « [image : description] ».
- Une image sans symbole est maintenant retirée de la réponse gardée et de la page. Une image du web devient un lien si son adresse
  vient de Jérémie ou d'un outil ; sinon elle est inventée (vu sur le PC : une adresse d'émoji) et disparaît. Seule, sa
  description reste, pour qu'une réponse ne soit jamais vide.

### Ses propres sons pris pour des paroles (30/12)

- Sans casque, ses sons reviennent dans le micro ; l'annuleur d'écho en laisse, et le transcripteur y lit « Mm » ou « Yeah ».
  Elle y répondait par un son, et ainsi de suite : 35 fausses paroles sur 60 sons au PC.
- `embryon-voice/src/echo.rs` compare le micro brut à ce qui est joué, bande par bande, demi-seconde par demi-seconde. Son
  écho n'est ni transcrit, ni pris pour une voix qui la coupe ; ce qui n'en est clairement pas est toujours pour elle.
- Pièce simulée, vrais modèles d'écoute, 96 sons : 40 fausses paroles avant, 8 après. Une voix normale par-dessus un son : 96
  phrases entendues sur 96, comme avant. Une voix trois fois plus faible sur des enceintes fortes : 39 sur 48, contre 44.
- Pas essayé sur de vraies enceintes. Refaire : `cargo run --release -p embryon-voice --example echo -- <modèles de voix>`.

### Un prénom dit pendant l'éveil pouvait se perdre (30/12)

- Vu une fois sur le PC (506ab19) : prénom bien transcrit, puis redemandé après la naissance. Seul le modèle le relisait, avec du
  hasard dans sa réponse ; la réponse fautive n'était pas journalisée, donc la cause exacte reste supposée.
- « Je m'appelle… », « moi c'est… » et les tournures proches sont maintenant gardés dans le coffre dès la phrase, sans modèle. Les
  autres façons de le dire ont deux lectures : la question faite exprès, sans hasard, et le bilan. Le journal note le résultat,
  jamais le prénom.
- Ce qu'elle a compris (qui, où, avec qui, pourquoi) devient un souvenir à la fin de l'éveil ; avant, seul le récit restait.

### Après la naissance d'essai de 22h30 (30/12)

- Carte à 15 710 Mo avec une couche en RAM et l'assistant : 854 à 900 Mo libres, puis un saut de 170 Mo d'origine inconnue.
  L'assistant est rendu sous 1 000 Mo libres (850 avant) et rebranché à partir de 1 650 (1 500 avant). Prix : il sera débranché plus
  souvent quand la carte est chargée, donc une écriture plus lente dans ces moments-là.
- « [Note : …] » écrite pour elle-même : retirée de la page et du texte gardé. Un son peut durer 20 s (6 avant) et une note 10 s (3
  avant) : la limite faisait découper un son de 8 s. Volume et aigus restent plafonnés.
- « Comment je m'appelle ? » recevait « Embryon » : la charte dit maintenant qui est « je » dans ses messages, qu'elle parle d'elle au
  féminin, et comment s'appelle la personne qui lui parle.
- Demande dite autour d'un son, suivie 1 fois sur 3 : le résultat du son lui rappelle à quoi répondre, et une phrase remplacée avant
  d'être lue est jointe à la suivante. Cause déduite du code, à vérifier au journal (« voix : demande », « arrêté avant d'être lu »).
- « Comment je m'appelle ? » : en plus de la charte, un rappel est joint à toute question où il dit « je », « moi » ou « mon ».
- Règle générale pour l'écran : crochets écrits pour elle-même, empreintes de sons (« #af3d29 ») et leur affichage pendant
  l'écriture sont retirés. S'il ne reste rien, la réponse compte comme vide et elle est priée de répondre.
- Long texte refusé malgré une relance (8 000 mots) : elle ne reçoit plus la longueur, seulement une première partie d'environ 300
  mots à écrire, puis trois paragraphes si elle refuse encore ; la suite est demandée partie par partie.
- Journal : tous les 512 tokens écrits, vitesse, place dans le contexte, devinettes justes, pas sans devinette et temps de chaque
  étape. À lire pour comprendre la chute de 61 à 46 tokens/s mesurée au milieu d'un long texte (cause inconnue).
- `EMBRYON_COUCHES_LISTE=0,14,29` (avec `EMBRYON_COUCHES_RAM=3`) : choisir quelles couches d'experts restent en RAM, pour mesurer si des
  couches réparties laissent souffler la carte. Rien de changé sans cette variable.

### Mode frais (choix de Jérémie, 30/12 au soir)

- Mesuré sur la carte, une passe par mode : 3 couches d'experts en RAM et l'assistant, 52 à 63 tokens/s, 72 à 78 °C, 2,84 J par
  token ; tout sur la carte sans assistant, 82 tokens/s, 90 °C en quelques secondes, coupé à 100 °C à la lecture suivante.
- `core.mode_frais`, allumé : 3 couches en RAM au moins, jamais tout sur la carte. L'assistant est d'abord rendu si la carte se
  remplit (sécurité), puis, après trois minutes et au calme, une ou deux couches de plus partent en RAM pour qu'il revienne, six
  au plus. Retour à 3 couches après dix minutes de place. Rechargement du modèle sans perdre la conversation.
- La même limite de six vaut au lancement (31/12). Avec ONLYOFFICE et un navigateur déjà ouverts, elle choisissait 9 couches et
  l'assistant : tout restait fluide, mais 1,5 Go de mémoire vive libres. 7 sans lui écrivent aussi vite et en laissent 800 Mo de plus.
- Premier pic malgré le dosage dès 80 °C, cause déduite du code : le point chaud retombe en quelques secondes après une longue
  écriture alors que le radiateur reste chaud. La lecture suivante part donc sous 80 °C, sans dose. À confirmer au journal
  (« lecture dosée à … »). Doser plus bas demande l'accord de Jérémie.
- `scripts/dev/calculs-gemma.patch` : `EMBRYON_OPS=20 test-backend-ops perf` fait tourner 20 s chacun des calculs de Gemma, seul, avec
  l'heure de départ, pour y associer watts et point chaud. Essayé sur une carte simulée ; formes déduites, à comparer au GGUF.

### La naissance finit toujours (30/12)

- Troisième cause d'un éveil sans fin : le prénom, dit dans un échange coupé, n'était pas retenu, et le bilan l'exigeait.
- Le prénom est maintenant cherché dans toutes les paroles nouvelles à chaque moment calme, y compris après la naissance.
- Le bilan vient à quinze minutes d'éveil sans exiger de prénom ; une réponse illisible compte parmi les six bilans, et
  les bilans survivent à une fermeture.
- Filet : à quarante minutes d'éveil (fenêtre fermée non comprise), la naissance finit sans bilan, sans silence et sans
  prénom. Son premier souvenir n'est alors pas interrompu ; si le modèle ne répond pas, il est fait des faits du coffre.
- Prénom toujours inconnu à la fin : elle le demande une fois.
- Raccourcie ensuite à la demande de Jérémie (« moins de 5 minutes ») : point dès 4 minutes au lieu de 15, chaque minute au
  lieu de 3, quatre au plus au lieu de six, et une question ouverte ne la retient plus après 4 minutes. Filet à 12 minutes au
  lieu de 40, à la première pause, ou à 20 sans aucune pause. Pas encore essayé avec le vrai modèle.
- Vu sur le PC : « pourquoi » manquait à chaque bilan, puis aussi « où », alors que Jérémie le lui avait dit au début. Trois
  causes possibles, corrigées ensemble : le bilan ne relisait que les 20 dernières paroles ; une réponse acquise n'était pas
  gardée ; toute réponse contenant « cherche » (« pour chercher avec lui ») passait pour un aveu d'ignorance.
- Tests : prénom jamais donné, réponse coupée, conversation sans pause, silence total, bilan illisible, réouverture.

## Boîte noire et demandes dites sur un son (30/12)

- `apps/embryon-ui/src/boite_noire.rs` écrit `journaux/boite-noire.jsonl` : un relevé par minute quand elle
  travaille, un toutes les dix minutes au repos (point chaud, watts, fréquence, ventilateurs, mémoire de la carte
  et mémoire vive : plus bas et plus haut), puis une ligne par réponse, outil, alerte, ralentissement ou panne.
  Deux fichiers de 20 Mo au plus : un seul couvre un mois de travail sans repos. Aucun texte venu d'ailleurs : une alerte n'y laisse que son lieu dans le code.
  Un arrêt brutal se voit au démarrage suivant (`derniere_fois_bien_fermee`). Le bouton pour en faire un seul
  fichier reste à écrire.
- Une coupure de parole signalée moins de 0,3 s après une demande est celle que la demande a causée : elle
  n'annule plus cette demande (`Tour`, `embryon-voice/src/dialogue.rs`). Relevé sur le PC : 22 ms d'écart, réponse
  vide.
- « Comment est-ce que je m'appelle ? » recevait son nom à elle avec le modèle 26B. Une note donne maintenant les
  deux prénoms à côté des questions en « je ». Gemma E2B répondait déjà juste sans elle : l'effet n'est prouvé
  que par un essai sur le PC.
- Mémoire de la carte pendant une conversation : llama.cpp garde une copie en f16 du cache de l'attention
  (`prealloc_x`, `ggml-vulkan.cpp`), qui grandit avec la longueur, par pas de 16 Mo. Sa part dans les 300 Mo
  relevés n'est pas mesurée : `GGML_VK_MEMORY_LOGGER=1` la donnera.
- Pic à 101 °C au début de « la suite » d'un long texte : le point chaud tombe un instant de 81 à 75 °C entre
  l'écriture et la lecture, qui partait donc à fond. « Déjà à 80 °C » vaut maintenant pour les dix secondes qui
  suivent (`ENCORE_CHAUDE`), et la courte note entre deux morceaux est toujours dosée (`enchainer`). Une carte restée entre 70 et 79 °C part toujours à fond : choix à soumettre.
- Chute d'écriture vers 19 300 tokens : `ggml-vulkan.cpp` groupe deux tokens dans l'attention globale quand
  chacune des 40 parts du cache garde 16 blocs de 32, soit 19 200 tokens, et passe alors à 8 lignes par bloc.
  Le groupement est désactivé pour les têtes de 512 sur RDNA2 (`build.rs`).
  Confirmé avec `GGML_VK_FA_QTOK_FOLD_DISABLE=1` sur la carte (un essai de chaque côté) : sans ce groupement, 57 à 60 tokens/s au lieu de 44 à 48 au-delà
  de 19 500 tokens, et 2,7 à 2,9 J par token au lieu de 3,9 à 4,4.
- Assistant d'écriture (`rentable.rs`) : il s'arrêtait pour tout le reste d'une réponse après 20 devinettes justes sur
  51, ce qui ne prouve rien. Le seuil est maintenant mesuré pendant l'écriture (durée d'un pas avec devinette sur durée
  sans, moins un ; environ 0,39 sur la carte, calculé), avec la marge du hasard, et l'arrêt n'est qu'une pause de 128
  à 512 pas.
- Conversation mise de côté : le tampon de copie avait la taille de toute la conversation et restait pris (407 Mo).
  Plafond de 32 Mo, ou la plus grosse part si elle dépasse (`copie_par_morceaux`, `build.rs`). Vérifié sur carte
  simulée : 196 Mo copiés aller et retour à l'identique avec un tampon de 42 Mo.
- Longs textes (30/12) : sur la carte, 7 400 mots pour 8 000 demandés, six raccords propres, mais un refus d'abord et
  pas de fin. Au-delà de 4 000 mots, la première demande ne porte plus que sur la première partie. La dernière
  consigne, à partir de 1 500 mots restants, demande une vraie conclusion, et un texte assez long qui n'a pas encore
  été invité à conclure l'est une fois. Avec Gemma E2B, le début est direct (6 fois sur 6) et la fin conclut (un
  essai) ; ce petit modèle ne refusait pas, l'effet sur le refus se juge donc sur le PC.
- La relance après un refus passe par `enchainer`, comme « la suite » : elle est dosée (elle montait de 63 à 84 °C).

### Place rendue aux autres programmes, demandes dites sur un son (31/12)

- Une séance de travail prend 4,6 Go sur la carte sans Embryon. La place libre n'était regardée qu'une fois par minute,
  et il fallait deux minutes de suite. Elle l'est maintenant toutes les deux secondes pendant l'attente (`Veille`,
  `place.rs`) et pendant l'écriture (`garder_libre`, `chat.rs`) ; deux regards bas de suite suffisent.
- Ordre : l'assistant part d'abord, car c'est immédiat (400 Mo), puis un contexte plus court si cela suffit (90 Mo par
  palier), sinon le modèle se recharge avec plus de couches en mémoire vive, calculées pour que l'assistant revienne. La
  conversation est gardée. Il reste toujours 2 Go de mémoire vive libre ; sinon, aucune couche de plus.
- Limite : pendant une réponse, seul l'assistant est rendu ; les couches partent juste après. Rien n'est essayé sur la
  carte. Coût estimé d'une couche de plus, d'après les mesures du 25/12 : environ 1,25 ms par token.
- Le compteur de Windows reste ouvert au lieu d'être rouvert à chaque lecture.
- Demande dite sur un son, reformulée 4 fois sur 5 par le 26B : la consigne jointe au résultat du son demande maintenant
  la chose faite, sans la redire. Cause non prouvée : Gemma E2B ne reformulait déjà pas avec l'ancienne (10 essais),
  et des consignes plus longues le rendaient moins bon. L'effet se juge donc sur le PC.
- Un code court seul sur sa ligne (« #cd0 ») est retiré des réponses courtes, sauf s'il parle de couleurs ou de code.
- Boîte noire : le point chaud d'un relevé contient le plus haut lu par la garde de chaleur.
- Seuil de l'assistant : sur la carte (cbfa49e), il restait à 40 %, la valeur par défaut, car un assistant qui réussit ne
  laisse aucun pas sans devinette à mesurer. Seize sont faits exprès au début, puis huit tous les 512.
- Même essai : 7 926 mots sur 8 000, 59 à 63 tokens/s jusqu'à 23 467 tokens, « la suite » entre 66 et 78 °C.

### De qui parle un souvenir, et lectures que personne n'attend (31/12)

- Après une naissance, « comment est-ce que je m'appelle ? » recevait « Je m'appelle Embryon » une fois sur cinq. Ses deux
  premiers souvenirs disent « je » pour elle, mêlés à ceux de « l'utilisateur » et à ce qu'il note lui-même en « je ».
  Reproduit avec Gemma E2B sur neuf questions dans les deux sens : « tu habites dans un ordinateur », par exemple.
- Les souvenirs fournis sont maintenant en deux parties, « Sur toi, Embryon » puis « Sur lui », avec son prénom à la
  place de « l'utilisateur ». Rien ne change dans le coffre : les naissances déjà faites en profitent.
- E2B : 14 justes sur 18 avant, 24 sur 27 après (« quel est mon travail » reste raté par ce petit modèle). Épreuve à
  refaire avec le 26B : `cargo test --release -p embryon-runtime --test qui_parle -- --ignored --nocapture`.
- Ce qu'elle fait d'elle-même (explorer pendant l'éveil, ranger, relire au calme) se lisait à fond sous 80 °C.
  C'est maintenant étalé (`sans_attente`), et un message qui arrive rend sa vitesse à la lecture. Pas mesuré.

### Mémoire vive : la table des mots n'est plus en double (31/12)

- Gemma lit et écrit avec la même table (748 Mo en Q8_0). llama.cpp en gardait une copie sur la carte pour écrire, une autre en
  mémoire vive pour lire. Celle de la carte sert maintenant aux deux : 748 Mo de mémoire vive rendus (calculé), rien de
  plus sur la carte. Sur une carte simulée avec un modèle minuscule : même texte, même place sur la carte, copie en
  mémoire vive disparue. Pas encore mesuré sur la vraie carte ; `EMBRYON_MOTS_EN_RAM=1` remet l'ancien comportement.
- Le lecteur d'images, une fois chargé, restait jusqu'à la fermeture (~1,1 Go de mémoire vive). Il est rendu si la carte se
  remplit, ou après deux minutes de calme quand il reste moins de 3 Go de mémoire vive.
- `core.mode_travail`, ÉTEINT (essai : `EMBRYON_TRAVAIL=1`) : un programme peut prendre 2 Go en moins de 6 s, bien plus vite
  qu'un rechargement (~11 s). Dès que ses programmes laissent moins de 1 100 Mo, et après 20 s de silence, elle passe à 7
  couches en RAM sans assistant : ~1,7 Go rendus d'avance (calculé). Elle revient après dix minutes de place retrouvée.
  La conversation est gardée. Mesuré : 38,8 tokens/s au lieu de 59,4 et 1 565 Mo
  de carte rendus (MESURES.md). Le passage d'un mode à l'autre, avec de vrais programmes, reste à essayer.
- Carte remplie d'un coup pendant un calcul (31/12) : llama.cpp levait une exception qui fermait le programme. Elle est
  rattrapée (`rattraper_pannes` dans `vendor/llama-cpp-sys-2/build.rs`, `embryon-llm/src/panne.rs`) : la réponse échoue avec
  un message, le modèle est rechargé, l'échange coupé reste dans la conversation. Pas de nouvel essai automatique : un outil
  a pu agir avant la panne. Si le pilote perd la carte, il faut fermer et rouvrir ; la conversation est gardée aussi.
  Essai sans remplir la carte : `EMBRYON_PANNE=60` fait échouer le 60e calcul après le début du premier message. Vérifié avec
  un modèle minuscule et sur une carte simulée (place et envoi refusés, puis rechargement identique), pas sur la vraie carte.
- Panne au tout premier calcul (31/12, vue sur le PC avec `EMBRYON_PANNE=1`) : c'est la recherche dans ses souvenirs, qui
  a son propre contexte, et chaque message suivant échouait. Ce contexte est maintenant refait sur place (`embed.rs`),
  sans recharger le cœur. S'il échoue encore, elle cherche par les mots, sait qu'il peut lui manquer des souvenirs, et
  répond. Aucun texte technique à l'écran : le détail est au journal.
- Après une panne en pleine réponse, ce qu'elle avait écrit reste à l'écran et dans la conversation, suivi de
  « [réponse coupée…] » : « reprends » a donc de quoi continuer. Avant, ce début était perdu.
- Naissance finie : elle relit une autre invite (10 700 tokens). Un message écrit pendant ce temps attendait la fin,
  étalée (31 s). Maintenant `ChatSession::passer_a` s'arrête entre deux lots, remet la conversation d'avant, et reprend
  la lecture où elle en était quand plus personne n'attend. Les autres lectures de fond ne s'étalent plus dès qu'il écrit.
  Fermée avant la fin de cette lecture, elle la refait au lancement suivant.
- Lectures pendant l'éveil (31/12), comptées ici sur une naissance simulée avec un petit modèle : 5 à 6 lectures de 1 000 à
  1 500 tokens entre deux paroles, toutes sans attente, donc déjà dosées. Restaient à fond : celles de moins de 100 tokens que
  personne n'attend, maintenant dosées dès 32, les images, et les messages de Jérémie. Chaque lecture de 32 tokens ou plus est
  notée au journal avec sa température de départ (« lecture de … tokens, attendue, à … °C »).
- Première réponse après un redémarrage à 12 tokens/s au lieu de 60 (31/12) : le contexte est repris du disque, donc la carte n'a
  encore rien calculé. Cause supposée : elle prépare ses programmes au premier passage. Une réponse de 12 tokens, jetée, le fait
  à l'ouverture (`echauffer`). À confirmer sur la carte.
- Pics pendant les lectures qu'il attend (94 °C, 31/12), deux réglages allumés après mesure sur la carte (dix messages dits,
  une passe) : 454 → 267 tokens lus par message, premier mot 3,75 → 3,07 s, pics au-dessus de 80 °C 13 → 9, sons 10/10 et
  souvenirs tardifs 3/3.
  - Moins à lire (`agent/deja_donne.rs`, `EMBRYON_MOINS_LIRE=0` l'éteint) : un souvenir ou la longue consigne de la voix déjà
    dans le contexte n'est plus répété, un court renvoi suffit. Contexte refait : tout est redonné. Ajoutés ensuite, pas encore
    mesurés sur la carte : date entière une fois par jour puis l'heure seule, état d'esprit seulement s'il change.
  - Départ en douceur (`EMBRYON_CHALEUR_DEPART`, « 2,20 », `0` l'éteint) : repos courts pendant le premier lot d'une lecture
    attendue de plus de 100 tokens. Dès 55 °C, il vaut aussi pour
    32 à 100 tokens (`EMBRYON_CHALEUR_COURTES`, `0` l'éteint) : 0 pic après dix sons contre 7, premier mot 3,1 → 3,4 s.
  Le journal dit de quoi chaque message est fait (« à lire : … tokens »), sans aucun mot.
- Après chaque son, une seconde lecture (~96 tokens, jusqu'à 89 °C) : le modèle doit lire le résultat de l'outil avant
  d'écrire. Elle se fait déjà pendant que le son joue. Le résultat est réduit au # du son et à la demande, coupée à 120
  caractères.
- « ![un œil…]( de l'éveil), affiché en grand, au plus près de ce qu'il dit. » (31/12) : elle avait recopié la consigne des
  images après son image. La consigne ne finit plus par ces mots, et un bout recopié mot pour mot après une image est retiré.
- Lecture pendant la frappe : elle s'arrêtait après une intervention, et n'avait lieu qu'à une pause d'une seconde. La suite
  se lit maintenant dans les deux cas, tous les 25 mots sans pause. Pas encore essayé sur la carte.
- Son sans fin (PC, 31/12) : un appel d'`exprimer_son` écrit pendant 95 s et 6 100 tokens, message suivant sans réponse. L'arrêt
  des répétitions attendait 7 500 octets répétés à l'identique ; des notes dont un chiffre change lui échappent (cause
  probable, texte non gardé). Un outil sans texte libre peut maintenant donner la taille maximale d'un appel : 2 600 octets
  pour un son (64 notes en prennent ~2 000), 1 500 s'il se répète mot pour mot. Elle refait alors plus court, deux fois au plus,
  ou répond sans lui. Code et documents : aucune limite de taille.
- « (Silence) » écrit après un son seul : retiré de l'écran et de la voix (`embryon-core/src/texte.rs`).
- Moteur, colonnes vides des experts (`sauter_experts_vides`, build.rs de llama-cpp-sys-2) : à la lecture, un expert reçoit
  rarement de quoi remplir sa tuile, et le reste était calculé pour rien. Sur la carte (31/12) : ~10 % de temps et 7 à 9 %
  d'énergie en moins, 4 réponses identiques octet pour octet à température 0, contrôles des calculs sans écart. Lire les
  lignes par quatre n'apportait rien de plus : écarté. Les shaders ne se compilent qu'au lancement : c'est la compilation
  d'Embryon qui vérifie que llama.cpp n'a pas changé à ces endroits.
- Relecture à la fermeture : personne n'attend, elle est étalée (91 → 61 °C, même durée). Au lancement aussi : 10 721 tokens
  sont relus une seule fois après une mise à jour du programme, car l'état gardé dépend de sa version (`preparation.rs`).
- Un son demandé « sans rien dire d'autre » : son silence passait pour une réponse vide, et la relance « il n'a rien reçu »
  lui faisait croire que le son avait échoué. Le silence est maintenant une réponse, gardée « ♪ » dans la conversation ; dans
  le doute, la relance dit que le son a été entendu et la laisse se taire.
- Appels d'outils : des fermetures en trop après une valeur complète sont ignorées (`embryon-core/src/json.rs`). Une
  accolade qui ferme trop tôt perdait les arguments suivants en silence : l'appel est refusé, avec la raison.
- « Que sais-tu de moi ? » : aucun souvenir ne ressemble à la question, la recherche en donnait un sur cinq. Une question
  large sur lui reçoit jusqu'à 12 souvenirs, les plus importants puis les plus récents (`apercu.rs`), sans humeurs ni
  souvenirs d'elle ; une question précise sur lui dont la recherche ne trouve presque rien est complétée jusqu'à 6.
- Retour après la fermeture de ses programmes (31/12) : à 8 couches en RAM avec l'assistant et 2 650 Mo libres, elle y restait.
  Le retour demandait de quoi reprendre les cinq couches d'un coup, en comptant deux fois la place de l'assistant déjà
  branché. Elle revient maintenant au plus bas nombre de couches qui tient (4 dans ce cas), après une minute de place
  stable (dix d'abord, trop long pour Jérémie) et 45 s sans un mot tapé ou dit ni réponse en cours, et le note au journal.
  L'attente double, jusqu'à dix minutes, seulement si la place repart moins d'un quart d'heure après un retour. Un retour sans effet n'est pas retenté avant une heure, et une
  seule couche à gagner ne vaut pas un rechargement. Sur la carte (une passe) : 8 → 4 couches, 37 → 62 t/s, premier mot
  2,3 → 0,6 s, rechargement de 8,5 s, conversation gardée.

### Longs textes au-delà de 4 000 mots, et démarrage après la naissance (31/12)

- Une histoire de 6 000 mots s'arrêtait après la première partie : la note des textes écrits en plusieurs fois (803fec6)
  n'était pas reconnue au moment de demander la suite. Les deux notes le sont maintenant, et un test le vérifie.
- Le premier lancement après la naissance relisait 10 721 tokens en 86 s : née, elle n'avait que les modes d'emploi déjà
  servis, alors qu'un lancement les donne tous. Elle les reçoit dès la fin de l'éveil, et ce qu'elle vient de lire est
  enregistré, scellé, au calme. Même chose quand son prénom ou autre chose change son invite.
