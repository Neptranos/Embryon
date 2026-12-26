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
| Lui montrer quelque chose | 🖼 joindre une image ou une vidéo, 🖥 ton écran, 📷 la caméra |

Quand un message est long, elle peut t'interrompre d'une phrase si tu pars sur une erreur ou si elle a déjà la
réponse. Pour l'éteindre : `[fenetre] interventions = false` dans `embryon.toml`.

Pour changer de cœur : `coeur = "qwen4"` ou `coeur = "gemma4"` (par défaut) dans `embryon.toml`.

## Ce qu'elle te donne

- Documents, programmes, tableaux, images et vidéos s'affichent dans la discussion **et** existent comme vrais
  fichiers dans `<données>\documents` : boutons **Ouvrir** et **Dossier**, **PDF** pour les textes.
- Un programme ou une page web s'essaie sur place, dans un cadre isolé, sans Internet ni accès à tes fichiers.
- Une image prend environ une minute, une vidéo 5 à 15. La carte graphique lui est réservée pendant ce temps :
  Embryon reprend ensuite, regarde l'image et la corrige si besoin. Le bouton **Annuler** arrête tout de suite.

## Ce qu'elle fait seule, ce qu'elle te demande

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

Quand elle regarde ton écran, les fenêtres privées sont noircies avant même qu'elle voie l'image : gestionnaires de
mots de passe, banque, navigation privée. Pour en ajouter : `fenetres_privees` sous `[avatar]` dans `embryon.toml`
(ta liste remplace celle d'origine). Elle prend l'écran où tu travailles ; demande-lui l'autre si tu en as deux.

## Sa mémoire

- **Souvenirs** : ce qu'elle a retenu ; tu peux chercher, ajouter, faire oublier.
- **Conversations** : les rouvrir et les continuer, ou les effacer.
- **Savoir** : tes documents, ses tâches de fond, ses experts, sa charte.
- **Journal** : tout ce que ses capteurs, son navigateur et ses outils ont fait.
- 👍 et 👎 sous une réponse lui servent à progresser ; une correction vaut encore mieux.

Le coffre est chiffré. Sans ton mot de passe ni ton code de secours, personne ne peut le lire, Claude compris.

## Fermer

Ferme par la croix : elle relit la conversation, la range, puis quitte (2 minutes au plus). Fermer une seconde fois
quitte sur-le-champ : le dernier échange est retrouvé au lancement suivant.
