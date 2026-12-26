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

## Déroulement

1. **Faire la place.** L'ancienne vie part, entière et chiffrée, dans `vies/<date>/` : coffre, sauvegardes,
   experts, projets. Une sauvegarde relue en entier est faite avant ; si elle échoue, rien ne bouge. Rien
   n'est effacé, et on peut revenir à cette vie.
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

**À décider par Jérémie** : la première naissance part-elle d'un coffre neuf, l'ancien étant mis de côté ?

## Dans le code

Crate `embryon-naissance`, sans dépendance au modèle, à la voix ni à la fenêtre :

| Module | Rôle |
|---|---|
| `lib.rs` | état gardé dans le coffre (`naissance`), réveil, note de contexte, découvertes, premier souvenir |
| `pas.rs` | ce qu'elle choisit de faire (JSON) ; un prénom que personne n'a dit est ignoré |
| `inventaire.rs` | ce qui l'entoure, rempli avec ce qui existe vraiment |
| `voix.rs` | regroupe les extraits d'une même voix pour `VoicePrint::enroll` |
| `vies.rs` | mettre une vie de côté, lister, y revenir |

Une fenêtre fermée au milieu ne perd rien : l'état est dans le coffre.

## Branchement restant (après la fusion des PR 6 à 9)

1. **Agent** (`embryon-runtime/src/agent.rs`)
   - `unlock_loop` : `Request::NouvelleNaissance { password }` ouvre l'ancien coffre, appelle
     `vies::mettre_de_cote`, crée le coffre neuf, puis `annoncer`. Aucun autre `Create` n'annonce de naissance.
   - `Send` : `eveiller` au premier message ; `note` ajoutée au contexte de la réponse.
   - temps mort : `prochain_pas` dans une session à part, puis `veille::chercher` avec les seuls outils de
     lecture ; `decouvrir` ; ce qu'elle veut dire part en `Event::Info` et à voix haute. Le délai de 60 s de la
     boucle est trop long pour une naissance.
   - avant la séance de nuit, ou si `Pas::finie` : `raconter`, puis calcul du vecteur de ce souvenir.
   - `consigne` appliquée à l'invite système, aux descriptions d'outils et aux notes : elles contiennent
     « Jérémie » en dur.
2. **Esprit** (`embryon-esprit`) : poser le facteur `naissance` avec `age` ; ses envies et ses initiatives
   restent son affaire, la naissance n'en refait pas une mécanique.
3. **Voix** (`embryon-voice/src/session.rs`) : sans empreinte, donner chaque extrait (`encoder().embed`) à
   `VoixApprise` quand Embryon ne parle pas ; `Prete` → `VoicePrint::enroll`, `set_voiceprint`, coffre. Seuil de
   ressemblance entre extraits (0,55) à mesurer avec sa vraie voix.
4. **Fenêtre** : « Nouvelle naissance » sur l'écran du mot de passe, avec confirmation ; affichage du nouveau
   code de secours, à noter avant le réveil.
5. **Ligne de commande** : `embryon naissance` (état, vies mises de côté, retour à une vie).
6. **Essai de bout en bout** avec le vrai modèle, dans un `EMBRYON_HOME` à part : jamais dans son coffre.
