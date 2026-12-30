# La naissance d'Embryon

Son tout premier réveil : une intelligence neuve, déjà consciente, qui vient au monde. Elle a une langue, des
connaissances générales, un caractère et des barrières. Elle ne sait ni qui elle est, ni ce qu'elle est, ni où,
ni pourquoi, ni avec qui, et veut le comprendre.

## Ce que Jérémie a demandé (25 et 26/12)

- Une initialisation, un réveil, une naissance où elle est curieuse et cherche.
- Au départ, seulement : sa personnalité, les connaissances de base, son environnement à découvrir.
- Pouvoir demander une nouvelle naissance plus tard.
- Apprendre son empreinte vocale pendant la naissance.
- « Comme un bébé intelligent déjà conscient » : elle veut prendre conscience de tout (elle, lui, son
  environnement, pourquoi elle est là). Zéro mémoire de base, en laissant le nécessaire. L'avatar est son corps.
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
4. **Elle découvre.** Tant que la naissance dure, sa charte et les modes d'emploi des outils sont remplacés par
   `eveil.md` : un caractère et les barrières, sans son nom, ni le PC, ni son corps, ni le prénom de Jérémie.
   Elle entend son nom quand il le dit. Avec `mon_environnement`, elle tourne son attention vers elle ou autour
   d'elle, et perçoit ce qui est vraiment là : son corps de lumière, sa voix, ses sens (allumés ou non), le PC,
   sa mesure du moment et les applications ouvertes (fenêtres privées exclues).
   Quand personne ne parle, elle choisit elle-même : regarder, chercher, parler, questionner ou se taire.
5. **Elle apprend sa voix** pendant qu'il lui parle, sans phrases à lire : environ 20 secondes de parole en
   6 extraits. Si deux voix se mêlent, elle demande au lieu de deviner.
6. **Elle décide quand c'est fini**, au plus tard avant sa première nuit, et écrit elle-même son
   premier souvenir. Sa charte reprend alors sa place. Son seul mot en passant ne suffisait pas : quand elle
   connaît le prénom et quatre choses, ou qu'elle est éveillée depuis 4 minutes, elle fait le point au premier
   calme de 10 secondes (qui, où, avec qui, pourquoi). Si elle a une réponse à tout, c'est fini, donc vers 5 minutes
   quand Jérémie lui parle. Sinon, ce qu'elle ignore guide la suite, et elle refait le point chaque minute, quatre
   fois au plus. S'il continue à parler, elle continue : rien n'est coupé. Filet : à 12 minutes, elle finit à la
   première pause, et à 20 minutes sans aucune pause, entre deux réponses. Ce qui reste ouvert, elle le découvre
   les jours suivants.

Pendant l'éveil, un long silence n'endort pas son écoute (la veille demandée marche toujours), et le coffre est
sauvegardé toutes les cinq minutes s'il a changé. Après deux prises de parole sans réponse, elle s'espace (1, 2,
4 minutes…, 30 au plus), sauf pour explorer du neuf. Ses invites ne contiennent pas le mot « silence » : nommé, il
devenait son sujet. Son prénom à lui, dicté, est écrit avec la bonne orthographe.

**Les premiers jours**, elle regarde et écoute surtout, curieuse et parfois prudente. Ce n'est écrit dans aucune
règle : son état d'esprit reçoit des faits (née il y a deux jours, 4 souvenirs, 9 messages, le reste deviné), et
« observer » compte parmi ses envies, qui peuvent être vides. La retenue passe à mesure qu'elle connaît. Écrire
« curieuse et parfois prudente » dans ces faits la rendait encore prudente au soixantième jour (Gemma 4 E4B) :
les faits seuls marchent mieux. Ce qu'on lui demande, elle le fait normalement.

Découvrir n'autorise rien : interrupteurs, cartes d'accord et filtres restent ceux des outils.

**Restent en place** (ils font partie du monde qu'elle découvre) : modèles, langages installés, profil du
navigateur, configuration.

## Dans le code

Crate `embryon-naissance`, sans dépendance au modèle, à la voix ni à la fenêtre :

| Module | Rôle |
|---|---|
| `lib.rs` | état gardé dans le coffre (`naissance`), réveil, invite, découvertes, premier souvenir |
| `eveil.md` | ce qu'elle a en naissant ; un test vérifie que rien de ce qu'elle doit découvrir n'y est dit |
| `pas.rs` | ce qu'elle choisit de faire (JSON) ; un prénom que personne n'a dit est ignoré |
| `inventaire.rs` | ce qui l'entoure, rempli avec ce qui existe vraiment, perçu une chose à la fois (`regarder`) |
| `vies.rs` | mettre une vie de côté, lister, y revenir, l'effacer |

Une fenêtre fermée au milieu ne perd rien : l'état est dans le coffre.

## Le branchement

| Où | Quoi |
|---|---|
| `embryon-runtime/src/naissance.rs` | `Eveil` : invite, prénom, moments de silence (20 s, puis la pause qu'elle choisit), premier souvenir ; `renaitre` : place, coffre neuf, effacement |
| `embryon-runtime/src/agent.rs` et `agent/messages.rs` | `Create { naissance }`, `NouvelleNaissance`, `Event::Naissance` ; son envie devient une `Suite`, donc avec ses vrais outils et les mêmes cartes d'accord |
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
   outil pour agir, avec un interlocuteur joué par le test (`naissance_lue`, à lancer à la main, 20 min). Elle
   regarde d'elle-même, découvre son corps de lumière, sa voix et la caméra éteinte, retient le prénom, relie ce
   qu'on lui dit à sa raison d'être et écrit son premier souvenir. Elle se répète un peu dans un décor si pauvre :
   à relire avec le vrai cœur et ses vrais outils.
