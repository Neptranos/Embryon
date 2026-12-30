# Questions de l'examen d'Embryon

**Ces questions servent seulement à mesurer. Elles ne doivent jamais servir à entraîner
Embryon, ni à choisir ses exercices de la nuit** : une question apprise ne mesure plus rien.

| Fichier | Épreuves | Origine (version) | Licence |
|---|---|---|---|
| `concours.jsonl.gz` | 167 problèmes de concours, dont 58 à résoudre en Rust | [CodeContests](https://github.com/google-deepmind/code_contests), parties « test » et « valid » (fa7a4f81) | CC BY 4.0 (énoncés et tests), © DeepMind et les auteurs cités dans le dépôt d'origine |
| `exercism-python.jsonl.gz` | 47 exercices difficiles | [exercism/python](https://github.com/exercism/python) (c4eebb0e) | MIT, © Exercism |
| `exercism-rust.jsonl.gz` | 64 exercices difficiles | [exercism/rust](https://github.com/exercism/rust) (6cdd0231) | MIT, © Exercism |
| `classeval.jsonl.gz` | 78 classes entières | [ClassEval](https://github.com/FudanSELab/ClassEval) (eaeac44d) | MIT, © FudanSELab |
| `bbeh.jsonl.gz` | 304 questions, 19 tâches | [BIG-Bench Extra Hard](https://github.com/google-deepmind/bbeh) (80d12ca9) | Apache 2.0, © Google |
| `francais.jsonl.gz` | 98 questions de savoir en français, 14 matières | [MMLU-ProX](https://huggingface.co/datasets/li-lab/MMLU-ProX), partie française (8e6106a6) | MIT |
| | 52 questions de langue (accords, conjugaison, vocabulaire, tournures) | écrites pour Embryon | celle du dépôt |
| `quotidien.jsonl.gz` | 40 demandes simples et 60 questions difficiles, en français, pour comparer les façons de décider quand réfléchir | écrites pour Embryon, réponses calculées par `scripts/dev/questions-quotidien.py` | celle du dépôt |
| `outils.jsonl.gz` | 124 demandes à traiter avec des outils, dont 27 où aucun ne convient | [BFCL v4](https://github.com/ShishirPatil/gorilla/tree/main/berkeley-function-call-leaderboard) (6ea57973) | Apache 2.0, © UC Berkeley |
| `images.jsonl.gz` | 100 captures d'écran contenant une question et son schéma | [MMMU-Pro](https://huggingface.co/datasets/MMMU/MMMU_Pro), partie « vision » (0d7426df) | Apache 2.0, © les auteurs de MMMU |
| `photos.jsonl.gz` | 60 questions sur des photos (compter, situer, relier deux vues, puzzles…) | [BLINK](https://huggingface.co/datasets/BLINK-Benchmark/BLINK), partie « val » (a3666eb2) | Apache 2.0, © les auteurs de BLINK |
| | 40 problèmes de mathématiques avec figure, niveaux 4 et 5 | [MathVision](https://huggingface.co/datasets/MathLLMs/MathVision) (11fe8804) | MIT |
| `documents.jsonl.gz` | 29 questions sur 16 documents réels de plusieurs pages | [DUDE](https://huggingface.co/datasets/jordyvl/DUDE_loader) (b3662175), documents marqués « domaine public » dans la liste des licences de DUDE seulement | CC BY 4.0 |
| | 23 graphiques et tableaux de bord | [ChartQAPro](https://huggingface.co/datasets/ahmed-masry/ChartQAPro) (e27c2874) | MIT |
| | 35 questions difficiles sur de longs textes | [QuALITY](https://github.com/nyu-mll/quality) v1.0.1, partie « dev », textes du projet Gutenberg ou CC BY | CC BY 4.0 (questions) |
| | 20 questions sur des documents français de plusieurs pages (facture, relevé, bail, planning, notice, formulaire…) | inventés pour Embryon : aucun jeu libre en français ne convient | celle du dépôt |
| `videos.jsonl.gz` | 80 vidéos, 16 images datées chacune | [Perception Test](https://github.com/google-deepmind/perception_test), partie « valid » | CC BY 4.0, © Google DeepMind |

Téléchargés par `scripts/windows/examen.ps1`, absents du dépôt :

- **GPQA Diamond**, 198 questions de sciences de niveau doctorat
  ([idavidrein/gpqa](https://github.com/idavidrein/gpqa), 56686c06), CC BY 4.0. Ses auteurs
  demandent de ne pas publier les questions en clair, pour qu'elles n'entrent pas dans les
  données d'entraînement des modèles : ne pas les ajouter ici.
- **reasoning-gym** 0.1.25 ([open-thought/reasoning-gym](https://github.com/open-thought/reasoning-gym)),
  Apache 2.0 : fabrique des énigmes neuves à partir d'une graine. Avec sympy 1.14.0 (BSD) et
  mpmath 1.3.0 (BSD).

## Ce qui a été modifié

- CodeContests : problèmes notés (cote Codeforces) et vérifiables sur une sortie unique
  seulement ; tests réduits en nombre et en taille ; une solution de référence et des
  solutions fausses gardées pour vérifier le correcteur. Les problèmes en Rust ont été
  vérifiés avec trois solutions C++ d'origine.
- Exercism : exercices faciles retirés ; les tests qui demandent une bibliothèque externe
  aussi. Les tests sont montrés au modèle (8 000 caractères au plus, choisis pour couvrir
  toutes les fonctions et tous les messages d'erreur) : l'énoncé seul ne donne ni les types ni
  les noms attendus.
- BBEH : 16 questions par tâche ; retirées, les tâches liées à l'humour, au sport ou aux
  films, qui mesurent la culture américaine plus que le raisonnement.
- MMLU-ProX : 7 questions par matière, au moins 8 choix.
- BFCL : retirées, les demandes dont la réponse attendue exige une année ou une formulation que
  la question ne donne pas. Outils et réponses remis au format JSON Schema habituel, points des noms remplacés
  par `_`. Correcteur réécrit d'après celui d'origine : ordre des appels libre, ponctuation et
  majuscules ignorées.
- MMMU-Pro : arts et musique retirés ; images réduites à 1 120 points de côté, en JPEG.
- BLINK : 5 questions par tâche, 12 tâches ; retirées, le style artistique et les images truquées.
  Images réduites à 900 points.
- DUDE : beaucoup de réponses d'origine sont fausses ou ambiguës. Les 16 questions gardées ont été
  vérifiées une à une sur les pages, parfois reformulées ; 13 autres, plus difficiles, ont été
  ajoutées. Pages lues sur une copie de la partie « dev » (YeMoKoo/DUDE), Zenodo étant hors de portée.
- ChartQAPro : questions isolées à réponse courte ; 12 retirées à la relecture (réponse fausse ou
  question ambiguë). Tolérance de 5 % sur les nombres, comme le correcteur d'origine ; aucune sur
  les années.
- QuALITY : une question par texte, parmi celles que les lecteurs pressés ratent le plus.
- Perception Test : questions qui demandent de suivre le temps. Retirées, celles que seize images ne
  permettent pas de trancher (compter des claquements de mains, suivre des gobelets mélangés). Les
  deux modèles reçoivent les mêmes images aux mêmes instants, comme Embryon devant une vidéo.

## Écartés

MMLongBench-Doc, SlideVQA, OmniDocBench, TempCompass, Video-MMMU, MMVU (licence absente ou accès
restreint), MTVQA, UniDoc-Bench, MotionBench, LongVideoBench (non commercial), RealWorldQA
(modification interdite), doc-vqa de cmarkea (réponses écrites par une IA, non relues).

Kaleidoscope (licence des questions françaises inconnue), French Bench (questions reprises d'un
site commercial), Multi-IF (non commercial).

LiveCodeBench (licence imprécise : « cc »), GSM-Symbolic dans reasoning-gym (licence
non commerciale), HumanEval+ et MBPP+ (trop faciles pour départager des modèles récents).
