# La naissance d'Embryon

Son tout premier réveil. Elle a sa personnalité (la charte), les connaissances de son modèle, et un
environnement qu'elle ne connaît pas. Elle se découvre, découvre ce qui l'entoure et la personne qui
l'a réveillée.

## Ce que Jérémie a demandé (25 et 26/12)

- Une initialisation, un réveil, une naissance où elle est curieuse et cherche.
- Au départ, seulement : sa personnalité, les connaissances de base, son environnement à découvrir.
- Pouvoir demander une nouvelle naissance plus tard.
- Apprendre son empreinte vocale pendant la naissance.
- « Comme un humain », sans règles figées (principe général d'Embryon).
- La naissance ne se déclenche qu'avec lui.
- La première se fait avec une mémoire neuve ; les souvenirs des essais peuvent être effacés (26/12). Pour
  les suivantes, l'ancienne vie est mise de côté par défaut.

## Déroulement

1. **Faire la place.** Écran du mot de passe, « Nouvelle naissance ». L'ancienne vie part, entière et
   chiffrée, dans `vies/<date>/` : coffre, sauvegardes, experts, projets. Une sauvegarde relue en entier est
   faite avant ; si elle échoue, rien ne bouge. On peut revenir à cette vie (`embryon naissance --reprendre`).
   Case « Effacer pour toujours ses souvenirs actuels », jamais cochée d'avance : le coffre et les sauvegardes
   mis de côté sont effacés, mais seulement après avoir rouvert et relu le coffre neuf. Experts, projets,
   modèles et réglages restent. Les copies déjà faites sur l'autre disque aussi : elles s'effacent avec le temps,
   au rythme habituel, ou à la main. Sans ancien coffre, le premier lancement suffit.
2. **Coffre neuf**, marqué « à naître ». Elle dort encore.
3. **Le premier « Réveille-toi Embryon »** (ou le premier message écrit) la fait naître.
4. **Elle découvre.** À chaque message elle reçoit des faits, pas un rôle : depuis quand elle est éveillée, ce
   qui l'entoure, ce qui est éteint ou demande un accord. Quand personne ne parle, elle choisit elle-même :
   explorer, chercher, parler, questionner ou se taire. Elle ne connaît pas le prénom de Jérémie tant qu'il ne
   le lui a pas dit.
5. **Elle apprend sa voix** pendant qu'il lui parle, sans phrases à lire : environ 20 secondes de parole en
   6 extraits. Si deux voix se mêlent, elle demande au lieu de deviner.
6. **Elle décide quand c'est fini**, au plus tard avant sa première nuit, et écrit elle-même son premier souvenir.

Découvrir n'autorise rien : interrupteurs, cartes d'accord et filtres restent ceux des outils.

**Restent en place** (ils font partie du monde qu'elle découvre) : modèles, langages installés, profil du
navigateur, configuration.

## Dans le code

Crate `embryon-naissance`, sans dépendance au modèle, à la voix ni à la fenêtre :

| Module | Rôle |
|---|---|
| `lib.rs` | état gardé dans le coffre (`naissance`), réveil, section de l'invite, découvertes, premier souvenir |
| `pas.rs` | ce qu'elle choisit de faire (JSON) ; un prénom que personne n'a dit est ignoré |
| `inventaire.rs` | ce qui l'entoure, rempli avec ce qui existe vraiment |
| `vies.rs` | mettre une vie de côté, lister, y revenir, l'effacer |

Une fenêtre fermée au milieu ne perd rien : l'état est dans le coffre.

## Le branchement

| Où | Quoi |
|---|---|
| `embryon-runtime/src/naissance.rs` | `Eveil` : invite, prénom, moments de silence (20 s, puis la pause qu'elle choisit), premier souvenir ; `renaitre` : place, coffre neuf, effacement |
| `embryon-runtime/src/agent.rs` | `Create { naissance }`, `NouvelleNaissance`, `Event::Naissance` ; son envie devient une `Suite`, donc avec ses vrais outils et les mêmes cartes d'accord |
| `embryon-voice/src/apprise.rs` | regroupe les extraits d'une même voix pour `VoicePrint::enroll` |
| `embryon-voice/src/session.rs` | `premier_reveil` : c'est elle qui répond au premier « Réveille-toi » ; `retenir_voix` : seule une demande acceptée par la fenêtre déverrouillée sert à apprendre sa voix |
| `apps/embryon-ui` | écran du mot de passe, ce qui l'entoure (`environnement`), ce qu'elle dit d'elle-même lu à voix haute si l'écoute est éveillée |
| `embryon-esprit` | son âge est un facteur de son état d'esprit, qui commence quand elle connaît le prénom de l'utilisateur ; ce prénom ne part jamais dans une recherche web. Ses initiatives ordinaires attendent la fin de la naissance |
| `embryon naissance` | état, vies mises de côté, `--reprendre NOM` |

Un coffre créé autrement (ligne de commande, essais) n'a pas de naissance : rien n'y change.

## Reste à faire

1. Apprentissage de la voix : réglé sur 13 lecteurs français enregistrés (MLS), à vérifier avec la vraie voix de
   Jérémie, son micro et sa pièce.
2. **Essai de bout en bout** avec le vrai modèle, dans un `EMBRYON_HOME` à part : jamais dans son coffre.
   Essayé jusqu'ici : un modèle minuscule qui n'écrit rien de sensé (CI), et Gemma 4 E4B sur processeur, sans
   outils, avec un interlocuteur joué par le test (`naissance_lue`, à lancer à la main). Elle s'éveille, parle
   d'elle-même, retient le prénom et écrit son premier souvenir. Le petit modèle réclame encore volontiers des
   consignes : à relire avec le vrai cœur et ses vrais outils.
