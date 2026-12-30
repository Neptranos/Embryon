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
- Rien d'autre ne s'affiche : une image décrite entre crochets n'en est pas une.\n\
- Photo ou image réaliste, seulement s'il la demande : creer_image, bien plus long.\n\
Une image dit la même chose que ta réponse, avec tes vrais chiffres. Ne parle pas de SVG ni de \
la façon dont tu la fais.\n";

/// Retire les images seulement décrites (« [image : une lumière douce] », ou
/// « ![une lumière douce](lumiere.png) », un fichier qui n'existe pas) : rien ne s'affiche à
/// leur place. Le code n'est pas touché. Si la réponse n'était que cela, la description reste,
/// sans ses crochets : une réponse n'est jamais vide.
/// `connue` : cette adresse web vient de Jérémie ou d'une page lue ; sinon, elle l'a inventée.
pub fn sans_image_decrite(texte: &str, connue: &dyn Fn(&str) -> bool) -> String {
    let mut out = String::with_capacity(texte.len());
    let mut dites = Vec::new();
    let mut code = false;
    for ligne in texte.split_inclusive('\n') {
        if ligne.trim_start().starts_with("```") {
            code = !code;
        }
        if code {
            out.push_str(ligne);
            continue;
        }
        let mut reste = ligne;
        while let Some(i) = reste.find('[') {
            let (avant, apres) = reste.split_at(i);
            out.push_str(avant);
            let vue = if avant.ends_with('!') {
                sans_fichier(apres, connue)
            } else {
                decrite(apres)
            };
            match vue {
                Some((dit, n)) => {
                    if avant.ends_with('!') && apres[..n].ends_with(')') {
                        out.pop();
                    }
                    dites.push(dit);
                    reste = &apres[n..];
                }
                None => {
                    out.push('[');
                    reste = &apres[1..];
                }
            }
        }
        out.push_str(reste);
    }
    if dites.is_empty() {
        texte.to_owned()
    } else if out.trim().is_empty() {
        dites.join("\n")
    } else {
        out.trim().to_owned()
    }
}

/// `t` commence par « [image : … ] » ou « [note : … ] », sans lien derrière : sa description et sa longueur.
fn decrite(t: &str) -> Option<(&str, usize)> {
    let fin = t.find(']')?;
    let (mot, dit) = t[1..fin].split_once(':')?;
    let mot = mot.trim().to_lowercase();
    // « [Note : j'ai dû couper mon son en deux.] » : un mot pour elle-même.
    let cachee = ["image", "images", "photo", "illustration", "dessin", "note"]
        .contains(&mot.as_str())
        || mot.starts_with("note ");
    (cachee && !dit.contains('\n') && !t[fin + 1..].starts_with('('))
        .then_some((dit.trim(), fin + 1))
}

/// Adresses web écrites dans un texte, ou dans une réponse d'outil.
pub fn adresses(texte: &str) -> impl Iterator<Item = &str> {
    texte
        .split(|c: char| c.is_whitespace() || "\"'<>()[]{}|\\`".contains(c))
        .filter(|m| m.starts_with("https://") || m.starts_with("http://"))
        .map(|m| m.trim_end_matches(['.', ',', ';', ':', '!', '?']))
}

/// `t` suit un « ! » et commence par « [description](adresse) », sans symbole ni adresse connue :
/// sa description et sa longueur.
fn sans_fichier<'a>(t: &'a str, connue: &dyn Fn(&str) -> bool) -> Option<(&'a str, usize)> {
    let milieu = t.find("](")?;
    let fin = milieu + t[milieu..].find(')')?;
    let (dit, vers) = (&t[1..milieu], t[milieu + 2..fin].trim());
    let symbole = !vers.is_ascii() && !vers.contains(|c: char| c.is_alphabetic());
    let web = adresses(vers)
        .next()
        .is_some_and(|a| a == vers && connue(a));
    (!symbole && !web && !dit.contains(['\n', '['])).then_some((dit.trim(), fin + 1))
}

#[cfg(test)]
mod tests {
    use super::{adresses, sans_image_decrite};

    fn f(t: &str) -> String {
        sans_image_decrite(t, &|a| a == "https://exemple.fr/a.png")
    }

    #[test]
    fn une_note_pour_elle_meme_ne_s_affiche_pas() {
        assert_eq!(
            f("Voilà.\n\n[Note : J'ai dû diviser mon son en deux parties.]"),
            "Voilà."
        );
        assert_eq!(f("[Note interne : à revoir] Oui."), "Oui.");
        assert_eq!(
            f("Notes : [a, b] et [notes](https://b.fr)"),
            "Notes : [a, b] et [notes](https://b.fr)"
        );
    }

    #[test]
    fn une_adresse_inventee_n_est_pas_proposee() {
        assert_eq!(
            f("Bonjour. ![un cercle bleu](https://inventee.example/cercle.png)"),
            "Bonjour."
        );
        let t = r#"{"url":"https://exemple.fr/a.png","t":"voir (http://b.fr/x), ftp://c"}"#;
        assert_eq!(
            adresses(t).collect::<Vec<_>>(),
            ["https://exemple.fr/a.png", "http://b.fr/x"]
        );
    }

    #[test]
    fn une_image_seulement_decrite_ne_s_affiche_pas() {
        assert_eq!(f("[image : une lumière douce]\n\nBonjour."), "Bonjour.");
        assert_eq!(f("Voilà.\n[Image\u{a0}: un phare]"), "Voilà.");
        assert_eq!(f("[image : une lumière]"), "une lumière");
        assert_eq!(
            f("Bonjour. ![une lumière bleue](lumiere.png) Je suis là. ![un soleil](☀️)"),
            "Bonjour.  Je suis là. ![un soleil](☀️)"
        );
        assert_eq!(f("Voilà.\n![une lumière](une lumière bleue)"), "Voilà.");
        assert_eq!(f("![une lumière](x)"), "une lumière");
        for intact in [
            "![un phare](https://exemple.fr/a.png) ![un](1️⃣) ![deux](🇫🇷)",
            "Quoi ![pas une image] ?",
            "  Voir [le site](x), [1] et ![un soleil](☀️).\n",
            "[image : a](b.png)",
            "```\n[image : a]\n```",
            "[image]",
        ] {
            assert_eq!(f(intact), intact);
        }
    }
}
