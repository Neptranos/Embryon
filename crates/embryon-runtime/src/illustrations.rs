//! Images qu'Embryon met elle-même dans ses réponses, en les écrivant : une icône
//! (`![texte](émoji)`) ou un dessin (bloc ```svg). La page les montre
//! (`apps/embryon-ui/ui/dessins.js`), la voix les saute (`embryon_voice::text`).
//! Aucun modèle d'images : la carte garde le cœur chargé.

/// À ajouter aux consignes générales de la fenêtre. Un principe, pas une liste de sujets :
/// c'est elle qui juge quand une image aide, et laquelle.
pub const CONSIGNES: &str = "Images : tu peux illustrer tes réponses toi-même, en les écrivant, \
sans outil. Quel que soit le sujet, demande-toi ce qu'il gagnerait à voir, et montre-le sans \
qu'il ait à le demander ; si une image n'apporte rien, n'en mets pas.\n\
- Un symbole suffit : écris ![ce qu'il montre](un émoji), il s'affiche en grand.\n\
- Une forme, un mécanisme, un lieu, des quantités, une idée à voir : dessine-la dans un bloc \
```svg, affiché pendant que tu l'écris. Commence par <svg viewBox=…> et un <title> ; fond sombre, \
donc traits et textes clairs ; textes courts qui ne se chevauchent pas ; une quarantaine de \
lignes au plus ; ni <use>, ni script, ni image extérieure.\n\
- Une photo ou une image réaliste, seulement s'il la demande : creer_image, bien plus long.\n\
Une image dit la même chose que ta réponse, avec tes vrais chiffres. Ne parle pas de SVG ni de \
la façon dont tu la fais.\n";
