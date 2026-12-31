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
- Symbole, placé au plus près de ce qu'il dit et affiché en grand : ![ce qu'il montre](un émoji)\n\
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
/// `oral` : dans une réponse courte dite avec un son, tout « [ … ] » est un mot pour elle-même.
pub fn sans_image_decrite(texte: &str, connue: &dyn Fn(&str) -> bool, oral: bool) -> String {
    let mut out = String::with_capacity(texte.len());
    let mut dites = Vec::new();
    let mut change = false;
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
                decrite(apres, oral)
            };
            match vue {
                Some((dit, n)) => {
                    if avant.ends_with('!') && apres[..n].ends_with(')') {
                        out.pop();
                    }
                    change = true;
                    if !dit.is_empty() {
                        dites.push(dit);
                    }
                    reste = &apres[n..];
                    let recopie = consigne_recopiee(reste);
                    reste = &reste[recopie..];
                }
                None => {
                    // Une vraie image, puis la consigne recopiée avec elle.
                    let fin = (avant.ends_with('!').then(|| apres.find(')')).flatten())
                        .map(|f| (f + 1, consigne_recopiee(&apres[f + 1..])))
                        .filter(|(f, n)| *n > 0 && apres[..*f].contains("]("));
                    if let Some((f, n)) = fin {
                        change = true;
                        out.push_str(&apres[..f]);
                        reste = &apres[f + n..];
                        continue;
                    }
                    out.push('[');
                    reste = &apres[1..];
                }
            }
        }
        out.push_str(reste);
    }
    if !change {
        texte.to_owned()
    } else if out.trim().is_empty() {
        dites.join("\n")
    } else {
        out.trim().to_owned()
    }
}

/// Combien d'octets au début de `t` recopient la consigne des images, mot pour mot (au moins quatre
/// mots) : « ![un œil](…), affiché en grand, au plus près de ce qu'il dit. » (31/12).
fn consigne_recopiee(t: &str) -> usize {
    // L'ancienne tournure, qu'une conversation gardée peut encore lui souffler.
    const AVANT: &str = ", affiché en grand, au plus près de ce qu'il dit.";
    let ligne = t.lines().next().unwrap_or_default().trim_end();
    let mut fins: Vec<usize> = ligne
        .char_indices()
        .filter(|(_, c)| c.is_whitespace())
        .map(|(i, _)| i)
        .collect();
    fins.push(ligne.len());
    (fins.into_iter().rev())
        .find(|&f| {
            let debut = ligne[..f].trim_start();
            debut
                .split_whitespace()
                .filter(|m| m.contains(char::is_alphanumeric))
                .count()
                >= 4
                && (AVANT.contains(debut) || CONSIGNES.contains(debut))
        })
        .unwrap_or(0)
}

/// `t` commence par « [image : … ] » ou un mot pour elle-même, sans lien derrière : la
/// description de l'image (vide pour le reste, qui ne se montre jamais) et la longueur.
fn decrite(t: &str, oral: bool) -> Option<(&str, usize)> {
    const IMAGES: [&str; 5] = ["image", "images", "photo", "illustration", "dessin"];
    // « [Note : j'ai dû couper mon son en deux.] »
    const POUR_ELLE: [&str; 14] = [
        "note",
        "notes",
        "pensée",
        "pensées",
        "réflexion",
        "son",
        "sons",
        "geste",
        "intention",
        "action",
        "outil",
        "silence",
        "émotion",
        "système",
    ];
    let fin = t.find(']')?;
    let dedans = &t[1..fin];
    if dedans.contains('\n') || t[fin + 1..].starts_with('(') {
        return None;
    }
    let (etiquette, dit) = dedans.split_once(':').unwrap_or(("", dedans));
    let etiquette = etiquette.trim().to_lowercase();
    let premier = etiquette.split_whitespace().next().unwrap_or_default();
    if IMAGES.contains(&etiquette.as_str()) {
        Some((dit.trim(), fin + 1))
    } else if POUR_ELLE.contains(&premier)
        || (oral && dedans.chars().filter(|c| c.is_alphabetic()).count() > 1)
    {
        Some(("", fin + 1))
    } else {
        None
    }
}

/// Empreintes de sons (« #a1b2c3 ») écrites dans un texte.
pub fn empreintes(texte: &str) -> impl Iterator<Item = &str> {
    texte.match_indices('#').filter_map(|(i, _)| {
        let e = texte.get(i..i + 7)?;
        let suite = texte[i + 7..].chars().next();
        (e[1..].chars().all(|c| c.is_ascii_hexdigit()) && !suite.is_some_and(char::is_alphanumeric))
            .then_some(e)
    })
}

/// Retire les empreintes de ses sons, que seul le programme lit.
pub fn sans_empreintes(texte: &str, connues: &std::collections::HashSet<String>) -> String {
    let mut s = texte.to_owned();
    for e in connues.iter().filter(|e| texte.contains(e.as_str())) {
        for autour in [
            format!(" ({e})"),
            format!("({e})"),
            format!("`{e}`"),
            e.clone(),
        ] {
            s = s.replace(&autour, "");
        }
    }
    s
}

/// Une ligne faite d'un seul code (« #cd0 ») après un son : l'empreinte d'un son, écrite à moitié.
/// `dit` : ce qu'il a demandé ; s'il parle de couleurs ou de code, elle est gardée.
pub fn sans_code_seul(texte: &str, dit: &str) -> String {
    let seul = |l: &str| {
        let l = l.trim().trim_matches(['`', '(', ')', '.']);
        l.strip_prefix('#')
            .is_some_and(|c| (3..=8).contains(&c.len()) && c.chars().all(|c| c.is_ascii_hexdigit()))
    };
    let dit = dit.to_lowercase();
    let voulu = ["couleur", "code", "hexa", "teinte", "css", "html", "#"];
    if !texte.lines().any(seul) || voulu.iter().any(|m| dit.contains(m)) {
        return texte.to_owned();
    }
    let v: Vec<&str> = texte.lines().filter(|l| !seul(l)).collect();
    v.join("\n").trim().to_owned()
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
    use super::{adresses, empreintes, sans_code_seul, sans_empreintes, sans_image_decrite};

    fn f(t: &str) -> String {
        sans_image_decrite(t, &|a| a == "https://exemple.fr/a.png", false)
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
    fn la_consigne_recopiee_ne_s_affiche_pas() {
        let suite = ", affiché en grand, au plus près de ce qu'il dit.";
        assert_eq!(
            f(&format!(
                "Bonjour.\n\n![un œil entrouvert…]( de l'éveil){suite}"
            )),
            "Bonjour."
        );
        assert_eq!(
            f(&format!("Oui ![un œil](👁){suite} Et toi ?")),
            "Oui ![un œil](👁) Et toi ?"
        );
        assert_eq!(
            f("![a](🌙) - Rien d'autre ne s'affiche ici"),
            "![a](🌙) ici"
        );
        // Une vraie phrase après une image reste entière.
        for t in [
            "![un œil](👁), et je te regarde.",
            "Il est affiché en grand, au plus près de ce qu'il dit.",
        ] {
            assert_eq!(f(t), t);
        }
    }

    #[test]
    fn rien_d_interne_ne_s_affiche() {
        // Une note seule ne devient pas la réponse.
        assert_eq!(f("[Note : son coupé en deux]"), "");
        assert_eq!(f("Cher [Nom : à remplir],"), "Cher [Nom : à remplir],");
        let oral = |t: &str| sans_image_decrite(t, &|_| false, true);
        assert_eq!(oral("[un souffle doux] Je suis là."), "Je suis là.");
        assert_eq!(oral("Le tableau t[0] = 3"), "Le tableau t[0] = 3");
        let sons = empreintes("joué : 1.2 s, gardé (#af3d29) ; #12, #af3d29ff")
            .map(str::to_owned)
            .collect();
        assert_eq!(sans_empreintes("#af3d29", &sons), "");
        assert_eq!(sans_empreintes("Voilà (#af3d29).", &sons), "Voilà.");
        assert_eq!(sans_empreintes("color: #ff0000", &sons), "color: #ff0000");
        assert_eq!(sans_code_seul("#cd0", "Attends."), "");
        assert_eq!(
            sans_code_seul("Oui.\n#cd0\nJe t'écoute.", "Ça va ?"),
            "Oui.\nJe t'écoute."
        );
        assert_eq!(sans_code_seul("#cd0", "Quel code pour ce jaune ?"), "#cd0");
        assert_eq!(
            sans_code_seul("Du #cd0, un jaune.", "Ça va ?"),
            "Du #cd0, un jaune."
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
