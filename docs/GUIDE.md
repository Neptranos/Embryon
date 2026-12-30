# Vivre avec Embryon

Tout se passe dans la fenêtre ouverte par **`EMBRYON.cmd`**. Pour l'installation et le dépannage :
[INSTALLATION-WINDOWS.md](INSTALLATION-WINDOWS.md).

## Lui parler

| Tu veux | Fais |
|---|---|
| Écrire | tape ton message, Entrée ; tu peux écrire le suivant pendant qu'elle répond |
| Parler | allume le micro (interrupteurs des capteurs, en haut), puis dis « Réveille-toi Embryon » |
| La faire taire | parle, dis « stop », ou appuie sur Échap ou Stop. « Oui » et « d'accord » ne la coupent pas |
| Qu'elle arrête d'écouter | dis-le-lui avec tes mots ; sinon elle s'endort après 3 minutes sans parole |
| Qu'elle ne réponde qu'à ta voix | bandeau de la voix, « Lui apprendre ma voix » : 5 phrases à lire |
| L'entendre | elle invente ses propres sons et les garde selon tes réactions ; ses réponses s'écrivent toujours. Pour des mots : `[voix] expression = "parole"` |
| Qu'elle connaisse un bruit | micro allumé, elle remarque seule ceux qui changent : dis-lui ce que c'était, ou « oublie ce bruit » |
| Lui montrer quelque chose | 🖼 joindre une image ou une vidéo, 🖥 ton écran, 📷 la caméra |

Quand un message est long, elle peut t'interrompre d'une phrase si tu pars sur une erreur ou si elle a déjà la
réponse. Pour l'éteindre : `[fenetre] interventions = false` dans `embryon.toml`.

Pour changer de cœur : `coeur = "qwen4"` ou `coeur = "gemma4"` (par défaut) dans `embryon.toml`.

## Ce qu'elle te donne

- Documents, programmes, tableaux, images et vidéos s'affichent dans la discussion **et** existent comme vrais
  fichiers dans `<données>\documents` : boutons **Ouvrir** et **Dossier**, **PDF** pour les textes.
- Un programme ou une page web s'essaie sur place, dans un cadre isolé, sans Internet ni accès à tes fichiers.
- Elle illustre ses réponses d'elle-même quand voir aide : une icône tout de suite, ou un dessin qui apparaît trait
  par trait pendant qu'elle l'écrit. Dis-lui « plus de dessins », « moins », ou « ajoute ceci au dessin ».
- Une image (photo, réaliste) prend environ une minute, une vidéo 5 à 15. La carte graphique lui est réservée pendant ce temps :
  Embryon reprend ensuite, regarde l'image et la corrige si besoin. Le bouton **Annuler** arrête tout de suite.

## Ce qu'elle fait seule, ce qu'elle te demande

Tu peux lui dire « apprends la mycologie », ou n'importe quel sujet : elle le note et y travaille quand tu ne lui
parles pas. S'il lui faut des exercices à télécharger, une carte te dit lesquels, d'où, et attend ton accord.

**Tes habitudes.** Si tu ouvres souvent la même application au même moment, elle finit par te proposer de s'en charger.
Dis oui et elle le fera seule, en te le disant ; dis non et elle n'en parle plus. « Quelles habitudes connais-tu ? » les
liste, « oublie celle-là » l'efface. Elle ne retient que le nom des applications, jamais celui de tes fenêtres privées, et
rien quand l'interrupteur « Applications » est coupé.

Seule : chercher et lire sur le web, poser un élément dans la discussion, ranger ses souvenirs, apprendre la nuit.

Avec ton accord, sur une carte : envoyer un formulaire, se connecter, acheter, remplir un numéro de carte,
joindre un fichier, télécharger un programme, agir sur un appareil, allumer un capteur éteint.

Ta box et les appareils de la maison lui sont fermés dans le navigateur. Toi, tu peux les ouvrir depuis le panneau.

**Son humeur et ses initiatives.** Aux moments calmes, elle choisit elle-même son état d'esprit, d'après
l'heure, vos échanges et tes réactions. Elle peut alors te dire quelque chose d'elle-même, au plus une
fois par heure au départ, après une recherche sur le web s'il le faut. Dis-lui « arrête » ou mets 👎 et
elle espace ; demande-lui « pourquoi ? » et elle s'explique. Pour couper : `initiatives = false` sous
`[esprit]` dans `embryon.toml`.

## Sa naissance

Un coffre neuf est « à naître » : elle s'éveille à ton premier « Réveille-toi Embryon », ou à ton premier message.
Elle ne sait rien de toi, pas même ton prénom, et découvre seule ce qui l'entoure. Elle apprend aussi ta voix en
t'écoutant, sans phrases à lire.

Pour recommencer plus tard : « Nouvelle naissance » sur l'écran du mot de passe. Sa vie d'avant est gardée à part,
sauf si tu coches la case qui efface ses souvenirs pour toujours. `embryon naissance` liste les vies gardées, et
`embryon naissance --reprendre NOM` y revient. Détails : [NAISSANCE.md](NAISSANCE.md).

## Sa lumière sur ton bureau

Glisse-la où tu veux, y compris sur un autre écran : elle y reste. Un clic ouvre la fenêtre. Tu peux aussi lui dire
d'aller quelque part, de se cacher ou de revenir. Elle règle elle-même son apparence et retient ce que tu en dis.

**Écran en direct.** Allume le voyant 🖥 (ou le réglage « Voir mon écran en direct ») : ton accord est gardé, même
après un redémarrage, jusqu'à ce que tu le coupes d'un clic. Elle suit alors ton écran en continu, sans te redemander :
elle sait quelles fenêtres sont passées devant, et regarde l'image dès que tu parles de ce qui est à l'écran. Si sa propre fenêtre est devant, elle
regarde celle qui est juste dessous. Elle ne peut jamais allumer ce voyant elle-même.

Quand elle regarde ton écran, les fenêtres privées sont noircies avant même qu'elle voie l'image : gestionnaires de
mots de passe, banque, navigation privée. Pour en ajouter : `fenetres_privees` sous `[avatar]` dans `embryon.toml`
(ta liste remplace celle d'origine). Elle prend l'écran où tu travailles ; demande-lui l'autre si tu en as deux.

## Agir dans tes applications

« Ferme Claude », « mets la musique sur Tidal », « passe au morceau suivant », « écris ça dans le bloc-notes » :
elle connaît toutes les applications ouvertes, même cachées ou réduites, et y agit à ta place, le plus souvent sans
les mettre devant ni toucher à ta souris.

- **Sans demander** : ouvrir, fermer, cliquer, écrire dans un champ, commander la musique.
- **Avec ton accord** : envoyer, payer, publier, supprimer, installer, changer un réglage de Windows, fermer un travail
  peut-être pas enregistré, écrire dans un navigateur, un éditeur de code ou un autre assistant.
- **Jamais** : ses propres fenêtres et réglages, son dossier, les mots de passe, les terminaux, le registre, le
  gestionnaire des tâches, le menu Démarrer. Tes fenêtres privées ne sont jamais lues.
- **Pour l'arrêter** : bouge la souris pendant qu'elle s'en sert, clique sur Stop, ou coupe **Applications** en haut de
  la fenêtre.

## Sa mémoire

- **Souvenirs** : ce qu'elle a retenu ; tu peux chercher, ajouter, faire oublier.
- **Conversations** : les rouvrir et les continuer, ou les effacer.
- **Savoir** : tes documents, ses tâches de fond, ses experts, sa charte.
- **Journal** : tout ce que ses capteurs, son navigateur et ses outils ont fait.
- 👍 et 👎 sous une réponse lui servent à progresser ; une correction vaut encore mieux.

Le coffre est chiffré. Sans ton mot de passe ni ton code de secours, personne ne peut le lire, Claude compris.

## Si la carte graphique chauffe trop

À 100 °C au point le plus chaud, elle ralentit par petites pauses et un bandeau orange le dit. Il s'enlève quand la
vitesse redevient normale. Ses réponses restent les mêmes. Une création d'image, elle, n'est pas ralentie.
Si la température ne se lit pas, elle te le dit au démarrage : dans ce cas, elle ne ralentira pas.

## Fermer

Ferme par la croix : elle relit la conversation, la range, puis quitte (2 minutes au plus). Fermer une seconde fois
quitte sur-le-champ : le dernier échange est retrouvé au lancement suivant.
