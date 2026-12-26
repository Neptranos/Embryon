# Sans censure : plan pour la fin du projet

Reporté par Jérémie le 25/12 « une fois tout prêt et fini » : ne rien télécharger ni comparer d'ici là.
Cette section vient telle quelle de l'ancien journal.

## Sans censure : plan retenu (pour la reprise, à la fin du projet)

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
