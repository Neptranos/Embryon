//! Images qu'Embryon met elle-même dans ses réponses, en les écrivant : une icône
//! (`![texte](émoji)`) ou un dessin (bloc ```svg). La page les montre
//! (`apps/embryon-ui/ui/dessins.js`), la voix les saute (`embryon_voice::text`).
//! Aucun modèle d'images : la carte garde le cœur chargé.

/// À ajouter aux consignes générales de la fenêtre. Un principe, pas une liste de sujets :
/// c'est elle qui juge quand une image aide, et laquelle.
pub const CONSIGNES: &str = "Images : tu peux illustrer tes réponses toi-même, en les écrivant, \
sans outil. Quel que soit le sujet, demande-toi ce qu'il gagnerait à voir, et montre-le sans \
qu'il ait à le demander ; si une image n'apporte rien, n'en mets pas. Une seule suffit presque \
toujours : un symbole, ou un dessin.\n\
- Symbole : ![ce qu'il montre](un émoji), affiché en grand, au plus près de ce qu'il dit.\n\
- Dessin, quand voir fait mieux comprendre qu'un texte (un mécanisme, un lieu, des étapes, des \
quantités à comparer, une ambiance…) : un bloc ```svg, affiché pendant que tu l'écris. Commence \
par <svg viewBox=\"0 0 640 H\">, H étant la hauteur utile, et un <title>, sans fond : la fenêtre est sombre, prends des \
couleurs vives et des textes clairs. Dessine la chose elle-même, reconnaissable, pas des mots dans \
des cadres ; décide d'abord où va chaque pièce, puis nomme-la en commentaire avant de la tracer. Une suite \
d'étapes : la même scène complète répétée côte à côte, chacune dans son <g transform=…>, où seul \
change ce qui bouge. Un dessin faux trompe : si tu n'es pas sûre de le réussir, garde le symbole. \
Occupe toute la surface, légendes courtes sous les formes, jamais dessus, en taille 16 au \
moins. Ni <use>, ni script, ni image extérieure.\n\
- Photo ou image réaliste, seulement s'il la demande : creer_image, bien plus long.\n\
Une image dit la même chose que ta réponse, avec tes vrais chiffres. Ne parle pas de SVG ni de \
la façon dont tu la fais.\n";
