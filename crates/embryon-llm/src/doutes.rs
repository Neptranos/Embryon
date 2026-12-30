//! Reconnaître une réponse qui tourne en rond : le modèle se reprend sans cesse (« Wait, let
//! me re-check », « Attends, je recommence ») au lieu de conclure.
//!
//! Le texte change à chaque reprise : chercher un passage répété ne la voit pas. On compte
//! donc les phrases qui commencent par une hésitation.

/// Débuts de phrase qui reviennent sur ce qui précède.
const REPRISES: &[&str] = &[
    "wait",
    "hold on",
    "hmm",
    "actually",
    "i need to re",
    "attends",
    "attendez",
    "attendons",
    "en fait,",
    "reprenons",
    "je reprends",
    "recommençons",
    "je recommence",
    "revérifi",
    "je revérifie",
    "relisons",
    "je relis",
    "recomptons",
    "je recompte",
    "réexaminons",
    "je réexamine",
    "vérifions à nouveau",
    "vérifions encore",
    "vérifions de nouveau",
    "regardons à nouveau",
    "regardons de nouveau",
    "je me suis trompé",
    "je me trompe",
];
/// « Let me » et ses équivalents, comptés seulement devant une reprise.
const INVITES: &[&str] = &["let me ", "let's ", "laisse-moi ", "laissez-moi "];
const VERBES: &[&str] = &[
    "re-",
    "recheck",
    "recount",
    "reread",
    "redo",
    "retry",
    "restart",
    "reconsider",
    "reexamine",
    "reevaluate",
    "recalculate",
    "recompute",
    "double-check",
    "double check",
    "look again",
    "try again",
    "check again",
    "revérifier",
    "relire",
    "recompter",
    "recommencer",
    "reprendre",
    "réexaminer",
    "refaire",
];
/// Mots qui peuvent précéder une hésitation : « No, wait », « Mais attends ».
const AMORCES: &[&str] = &["no", "but", "oh", "or", "non", "mais", "ou", "ah"];

/// Nombre de phrases où le modèle se reprend.
pub fn doutes(texte: &str) -> usize {
    texte
        .split(['.', '!', '?', '\n', ':', '(', '"'])
        .filter(|p| hesite(p))
        .count()
}

fn hesite(phrase: &str) -> bool {
    // Puces, commentaires de code, gras.
    let p = phrase.trim_start_matches(|c: char| !c.is_alphanumeric());
    // Seul le début compte.
    let p: String = p.chars().take(60).collect::<String>().to_lowercase();
    let mut p = p.replace('’', "'");
    for a in AMORCES {
        if let Some(r) = p.strip_prefix(a) {
            if r.starts_with([' ', ',']) {
                p = r.trim_start_matches([' ', ',']).to_owned();
                break;
            }
        }
    }
    // « revérifi » et « i need to re » sont des débuts de mot, les autres des mots entiers.
    let entier = |m: &str| {
        p.strip_prefix(m).is_some_and(|r| {
            matches!(m, "revérifi" | "i need to re") || !r.starts_with(char::is_alphanumeric)
        })
    };
    REPRISES.iter().any(|m| entier(m))
        || INVITES
            .iter()
            .filter_map(|i| p.strip_prefix(i))
            .any(|r| VERBES.iter().any(|v| r.starts_with(v)))
}

/// Ce que le modèle écrit en s'arrêtant, dans la langue de sa réponse : il dit où il en est
/// au lieu de faire semblant d'être sûr.
pub(crate) fn aveu(texte: &str) -> &'static str {
    let bas = texte.to_lowercase();
    let compter = |mots: &[&str]| -> usize { mots.iter().map(|m| bas.matches(m).count()).sum() };
    let anglais = compter(&[" the ", " is ", " of ", " and "]);
    let francais = compter(&[" le ", " la ", " est ", " et ", " les ", " de "]);
    if anglais > francais {
        "I am going around in circles, so I stop here. Here is what I have established, what \
         blocks me, and my best answer if I have one, without certainty.\n\n"
    } else {
        "Je tourne en rond, alors je m'arrête ici. Voici ce que j'ai établi, ce qui me bloque, \
         et ma meilleure réponse si j'en ai une, sans certitude.\n\n"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hesitations_comptees() {
        assert_eq!(
            doutes("Wait, let me re-check.\n- Actually, no.\n    // Let's re-read: \"x\"\nHmm."),
            4
        );
        assert_eq!(
            doutes("Attends, je recommence. Mais attends ! Je relis l’énoncé."),
            3
        );
        assert_eq!(
            doutes("**Laisse-moi revérifier** le total. En fait, c'est 12."),
            2
        );
    }

    #[test]
    fn texte_ordinaire() {
        for t in [
            "They wait for the bus. The waiter came. Let me explain. Let's represent it as a list.",
            "Il attend le bus. Attendu : 3. C'est en fait simple. Reprendre du pain. Relire aide.",
            "while waiting: await reply\nlet mut reste = 3;\nreturn actual;",
            "Waiting is fine. Actual value: 3.",
        ] {
            assert_eq!(doutes(t), 0, "{t}");
        }
    }

    #[test]
    fn aveu_dans_la_langue() {
        assert!(aveu("the sum of the list is 3 and it is odd").starts_with("I am"));
        assert!(aveu("la somme de la liste est 3 et elle est impaire").starts_with("Je"));
    }
}
