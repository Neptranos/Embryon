//! Pages qui ne sont pas ce qu'Embryon attendait : vérification « êtes-vous un robot »,
//! accès refusé, page vide, connexion demandée, limite de requêtes. Reconnues pour
//! être dites en clair (à Embryon et à Jérémie, qui peut faire la vérification lui-même
//! dans le panneau) au lieu d'être lues comme des résultats. Un contrôle anti-robot
//! n'est JAMAIS contourné.

/// Genre d'obstacle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Obstacle {
    /// Vérification humaine (captcha, défi Cloudflare…).
    Verification,
    /// Accès refusé ou trop de requêtes.
    Refus,
    /// Connexion au compte demandée.
    Connexion,
    /// Page vide ou presque.
    Vide,
}

impl Obstacle {
    /// Phrase pour Embryon et Jérémie.
    pub fn raison(self, hote: &str) -> String {
        match self {
            Obstacle::Verification => format!(
                "{hote} demande une vérification « je ne suis pas un robot ». Embryon ne la \
                 contourne jamais : Jérémie peut la faire dans le panneau du navigateur"
            ),
            Obstacle::Refus => format!("{hote} refuse l'accès ou limite les requêtes"),
            Obstacle::Connexion => format!("{hote} demande de se connecter à un compte"),
            Obstacle::Vide => format!("la page de {hote} est vide (pas encore chargée ou bloquée)"),
        }
    }
}

const VERIFICATION: &[&str] = &[
    "captcha",
    "recaptcha",
    "hcaptcha",
    "not a robot",
    "pas un robot",
    "verify you are human",
    "vérifiez que vous êtes humain",
    "vérification que vous êtes humain",
    "confirmez que vous êtes humain",
    "are you a robot",
    "checking your browser",
    "vérification de votre navigateur",
    "just a moment...",
    "un instant…",
    "unusual traffic",
    "trafic inhabituel",
    "attention required",
    "cf-challenge",
    "bot detection",
    "prove you're human",
];

const REFUS: &[&str] = &[
    "access denied",
    "accès refusé",
    "403 forbidden",
    "too many requests",
    "trop de requêtes",
    "rate limit",
    "you have been blocked",
    "vous avez été bloqué",
    "request blocked",
];

const CONNEXION: &[&str] = &[
    "sign in to continue",
    "connectez-vous pour continuer",
    "log in to continue",
    "please log in",
    "veuillez vous connecter",
];

/// Reconnaît un obstacle d'après le titre et le texte lus. Seules les pages courtes
/// comptent pour les mots clés : un article *sur* les captchas n'est pas un obstacle.
pub fn reconnaitre(titre: &str, texte: &str) -> Option<Obstacle> {
    let t = titre.to_lowercase();
    let corps = texte.trim();
    let court = corps.chars().count() < 1500;
    let debut: String = corps.chars().take(1500).collect::<String>().to_lowercase();
    let cherche = |l: &[&str]| {
        l.iter()
            .any(|m| t.contains(m) || (court && debut.contains(m)))
    };
    if cherche(VERIFICATION) {
        return Some(Obstacle::Verification);
    }
    if cherche(REFUS) {
        return Some(Obstacle::Refus);
    }
    if court && cherche(CONNEXION) {
        return Some(Obstacle::Connexion);
    }
    if corps.chars().filter(|c| c.is_alphanumeric()).count() < 40 {
        return Some(Obstacle::Vide);
    }
    None
}

/// Moteurs de recherche essayés dans l'ordre après celui des réglages, quand l'un
/// d'eux oppose un obstacle. Tous s'ouvrent sans compte ; aucun n'est contourné.
pub const MOTEURS_DE_SECOURS: &[&str] = &[
    "https://www.qwant.com/?l=fr&q={q}",
    "https://www.bing.com/search?setlang=fr&q={q}",
    "https://html.duckduckgo.com/html/?q={q}",
    "https://fr.wikipedia.org/w/index.php?search={q}&fulltext=1",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_obstacles() {
        let r = reconnaitre(
            "Captcha",
            "Vérification que vous n'êtes pas un robot. Faites glisser le curseur.",
        );
        assert_eq!(r, Some(Obstacle::Verification));
        assert_eq!(
            reconnaitre("Just a moment...", "Checking your browser before accessing"),
            Some(Obstacle::Verification)
        );
        assert_eq!(
            reconnaitre("Erreur", "429 Too Many Requests"),
            Some(Obstacle::Refus)
        );
        assert_eq!(reconnaitre("", "  "), Some(Obstacle::Vide));
        assert_eq!(
            reconnaitre(
                "Compte",
                "Veuillez vous connecter pour accéder à cette page."
            ),
            Some(Obstacle::Connexion)
        );
    }

    #[test]
    fn vraies_pages() {
        let article = format!(
            "Le CAPTCHA est un test… {}",
            "Texte de l'article sur les tests de Turing. ".repeat(60)
        );
        assert!(
            reconnaitre("CAPTCHA — Wikipédia", &article).is_some(),
            "le titre compte"
        );
        assert_eq!(
            reconnaitre("Histoire des tests", &article),
            None,
            "un long article n'est pas un obstacle"
        );
        let resultats = "Rust (langage) — Wikipédia\nRust est un langage de programmation compilé multi-paradigme conçu par Graydon Hore.";
        assert_eq!(reconnaitre("langage Rust - Recherche", resultats), None);
        assert!(MOTEURS_DE_SECOURS.iter().all(|m| m.contains("{q}")));
    }
}
