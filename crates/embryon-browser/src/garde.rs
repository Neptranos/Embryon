//! Règles de prudence du navigateur : ce qu'Embryon peut faire seul, et ce qui
//! attend la validation de Jérémie (connexion, achat, envoi de formulaire,
//! téléchargement d'un exécutable).

use serde::{Deserialize, Serialize};

use crate::adresses;

/// Décision pour une action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Autorisée.
    Libre,
    /// Interdite (raison).
    Bloque(String),
    /// À faire valider : (catégorie, raison).
    AValider(&'static str, String),
}

/// Ce que la page dit d'un élément (renvoyé par le script d'annotation).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Element {
    /// Numéro donné par Embryon.
    pub id: u32,
    /// Balise (`a`, `button`, `input`…).
    pub tag: String,
    /// Attribut `type` (`submit`, `password`…).
    #[serde(rename = "type")]
    pub kind: String,
    /// Rôle ARIA.
    pub role: String,
    /// Texte visible ou étiquette.
    pub label: String,
    /// Lien.
    pub href: String,
    /// `target` du lien.
    pub target: String,
    /// Dans un formulaire ?
    pub in_form: bool,
    /// Méthode du formulaire (`get`/`post`).
    pub form_method: String,
    /// Le formulaire contient un mot de passe ?
    pub form_password: bool,
    /// Le formulaire ressemble à une recherche ?
    pub form_search: bool,
    /// Visible à l'écran ?
    pub visible: bool,
}

impl Element {
    /// Description courte pour le modèle : `[12] bouton « Rechercher »`.
    pub fn describe(&self) -> String {
        let what = match (self.tag.as_str(), self.kind.as_str()) {
            ("a", _) => "lien",
            ("button", _) | ("input", "submit" | "button" | "image" | "reset") => "bouton",
            ("input", "checkbox") => "case à cocher",
            ("input", "radio") => "choix",
            ("input", "password") => "champ mot de passe",
            ("input", _) | ("textarea", _) => "champ",
            ("select", _) => "liste",
            _ if self.role == "link" => "lien",
            _ => "bouton",
        };
        format!("[{}] {what} « {} »", self.id, self.label)
    }

    /// Clic qui envoie le formulaire ?
    pub fn submits(&self) -> bool {
        if !self.in_form {
            return false;
        }
        match self.tag.as_str() {
            "button" => self.kind.is_empty() || self.kind == "submit",
            "input" => matches!(self.kind.as_str(), "submit" | "image"),
            _ => false,
        }
    }
}

const ACHAT: &[&str] = &[
    "acheter",
    "payer",
    "paiement",
    "commander",
    "passer la commande",
    "valider la commande",
    "valider le panier",
    "régler",
    "s'abonner",
    "abonnement",
    "faire un don",
    "buy",
    "pay ",
    "pay now",
    "checkout",
    "place order",
    "purchase",
    "subscribe",
    "donate",
];

const CONNEXION: &[&str] = &[
    "connexion",
    "se connecter",
    "me connecter",
    "s'identifier",
    "identifiez-vous",
    "créer un compte",
    "s'inscrire",
    "inscription",
    "sign in",
    "log in",
    "login",
    "sign up",
    "register",
];

const EXECUTABLES: &[&str] = &[
    ".exe", ".msi", ".msix", ".bat", ".cmd", ".ps1", ".scr", ".dll", ".jar", ".apk", ".vbs",
    ".appx",
];

fn has_any(text: &str, words: &[&str]) -> bool {
    let t = format!("{} ", text.to_lowercase());
    words.iter().any(|w| t.contains(w))
}

/// Les règles, avec la liste des sites interdits.
#[derive(Debug, Clone, Default)]
pub struct Garde {
    bloques: Vec<String>,
    /// Adresses locales permises (`hôte` ou `hôte:port`).
    locales: Vec<String>,
}

impl Garde {
    /// Nouvelles règles.
    pub fn new(sites_bloques: &[String]) -> Self {
        Self {
            bloques: sites_bloques
                .iter()
                .map(|s| s.trim().trim_start_matches("*.").to_lowercase())
                .filter(|s| !s.is_empty())
                .collect(),
            locales: Vec::new(),
        }
    }

    /// Permet ces adresses du réseau local (`hôte` ou `hôte:port`).
    pub fn avec_locales(mut self, permises: &[String]) -> Self {
        self.locales = permises.iter().map(|s| s.trim().to_lowercase()).collect();
        self
    }

    fn locale_permise(&self, url: &str) -> bool {
        let l = url.trim().to_lowercase();
        let autorite = l
            .split_once("://")
            .and_then(|(_, r)| r.split(['/', '\\', '?', '#']).next())
            .and_then(|a| a.rsplit('@').next())
            .unwrap_or_default();
        let hote = adresses::hote(url).unwrap_or_default();
        self.locales.iter().any(|p| *p == hote || p == autorite)
    }

    /// Embryon veut-elle joindre le PC ou le réseau de la maison ? D'après le nom seul,
    /// ou aussi d'après le DNS (plus lent) si `dns`.
    pub fn reseau_local(&self, url: &str, dns: bool) -> bool {
        let local = if dns {
            adresses::mene_au_reseau_local(url)
        } else {
            adresses::nom_local(url)
        };
        local && !self.locale_permise(url)
    }

    /// Aller à une adresse.
    pub fn url(&self, url: &str) -> Verdict {
        let lower = url.trim().to_lowercase();
        if lower == "about:blank" {
            return Verdict::Libre;
        }
        let Some(rest) = lower
            .strip_prefix("https://")
            .or_else(|| lower.strip_prefix("http://"))
        else {
            return Verdict::Bloque(format!("adresse non web refusée : {url}"));
        };
        let host_port = rest.split(['/', '?', '#']).next().unwrap_or_default();
        let host = host_port
            .rsplit('@')
            .next()
            .unwrap_or_default()
            .split(':')
            .next()
            .unwrap_or_default();
        if self
            .bloques
            .iter()
            .any(|b| host == b || host.ends_with(&format!(".{b}")))
        {
            return Verdict::Bloque(format!("{host} est dans la liste des sites interdits"));
        }
        let path = rest[host_port.len()..]
            .split(['?', '#'])
            .next()
            .unwrap_or_default();
        if EXECUTABLES.iter().any(|e| path.ends_with(e)) {
            return Verdict::AValider(
                "telechargement",
                format!("télécharger un programme : {url}"),
            );
        }
        Verdict::Libre
    }

    /// Cliquer sur un élément.
    pub fn clic(&self, e: &Element) -> Verdict {
        if e.tag == "a" && !e.href.is_empty() {
            if let v @ (Verdict::Bloque(_) | Verdict::AValider(..)) = self.url(&e.href) {
                return v;
            }
        }
        if has_any(&e.label, ACHAT) {
            return Verdict::AValider("achat", format!("cliquer sur « {} »", e.label));
        }
        if e.form_password || has_any(&e.label, CONNEXION) {
            return Verdict::AValider("connexion", format!("cliquer sur « {} »", e.label));
        }
        if e.submits() {
            return Verdict::AValider(
                "formulaire",
                format!("envoyer le formulaire (bouton « {} »)", e.label),
            );
        }
        Verdict::Libre
    }

    /// Écrire dans un champ (et l'envoyer si `envoyer`).
    pub fn saisie(&self, e: &Element, texte: &str, envoyer: bool) -> Verdict {
        if e.kind == "password" || e.form_password {
            return Verdict::AValider(
                "connexion",
                format!("remplir un formulaire de connexion (champ « {} »)", e.label),
            );
        }
        if envoyer {
            return Verdict::AValider(
                "formulaire",
                format!(
                    "envoyer le formulaire avec « {texte} » (champ « {} »)",
                    e.label
                ),
            );
        }
        Verdict::Libre
    }

    /// Requête réseau de la page (formulaire envoyé par la page elle-même) :
    /// tout envoi de données (POST, PUT…) de document attend la validation.
    pub fn requete(&self, method: &str, url: &str) -> Verdict {
        match self.url(url) {
            Verdict::Libre => {}
            other => return other,
        }
        if !method.eq_ignore_ascii_case("GET") && !method.eq_ignore_ascii_case("HEAD") {
            return Verdict::AValider(
                "formulaire",
                format!("envoyer des données ({method}) à {url}"),
            );
        }
        Verdict::Libre
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn el(tag: &str, kind: &str, label: &str) -> Element {
        Element {
            tag: tag.into(),
            kind: kind.into(),
            label: label.into(),
            ..Element::default()
        }
    }

    #[test]
    fn urls() {
        let g = Garde::new(&["exemple.com".into()]);
        assert_eq!(g.url("https://fr.wikipedia.org/wiki/Rust"), Verdict::Libre);
        assert!(matches!(g.url("file:///C:/secret.txt"), Verdict::Bloque(_)));
        assert!(matches!(g.url("javascript:alert(1)"), Verdict::Bloque(_)));
        assert!(matches!(
            g.url("https://www.exemple.com/a"),
            Verdict::Bloque(_)
        ));
        assert!(matches!(
            g.url("https://exemple.com:8080"),
            Verdict::Bloque(_)
        ));
        assert_eq!(g.url("https://pasexemple.com/"), Verdict::Libre);
        assert_eq!(g.url("https://setup.exe.fr"), Verdict::Libre);
        assert!(matches!(
            g.url("https://x.org/setup.EXE?v=2"),
            Verdict::AValider("telechargement", _)
        ));
    }

    #[test]
    fn reseau_local_ferme_sauf_exception() {
        let g = Garde::default().avec_locales(&["127.0.0.1:8080".into(), "nas.local".into()]);
        assert!(g.reseau_local("http://192.168.1.1/", false));
        assert!(g.reseau_local("http://127.0.0.1:9222/json", false));
        assert!(!g.reseau_local("http://127.0.0.1:8080/a", false));
        assert!(!g.reseau_local("http://nas.local:5000/", false));
        assert!(g.reseau_local("http://127.0.0.1:8080@192.168.1.1/", false));
        assert!(!g.reseau_local("https://fr.wikipedia.org/", false));
    }

    #[test]
    fn clics() {
        let g = Garde::default();
        assert_eq!(g.clic(&el("a", "", "Suivant")), Verdict::Libre);
        assert!(matches!(
            g.clic(&el("button", "", "Acheter maintenant")),
            Verdict::AValider("achat", _)
        ));
        assert!(matches!(
            g.clic(&el("a", "", "Se connecter")),
            Verdict::AValider("connexion", _)
        ));
        let mut envoi = el("button", "", "OK");
        envoi.in_form = true;
        assert!(matches!(g.clic(&envoi), Verdict::AValider("formulaire", _)));
        envoi.kind = "button".into();
        assert_eq!(g.clic(&envoi), Verdict::Libre);
        let mut lien_exe = el("a", "", "Télécharger");
        lien_exe.href = "https://x.org/a.msi".into();
        assert!(matches!(
            g.clic(&lien_exe),
            Verdict::AValider("telechargement", _)
        ));
    }

    #[test]
    fn saisies_et_requetes() {
        let g = Garde::default();
        assert_eq!(
            g.saisie(&el("input", "text", "Nom"), "x", false),
            Verdict::Libre
        );
        assert!(matches!(
            g.saisie(&el("input", "password", "Mot de passe"), "x", false),
            Verdict::AValider("connexion", _)
        ));
        assert!(matches!(
            g.saisie(&el("input", "search", "Recherche"), "chats", true),
            Verdict::AValider("formulaire", _)
        ));
        assert_eq!(g.requete("GET", "https://a.fr/"), Verdict::Libre);
        assert!(matches!(
            g.requete("POST", "https://a.fr/login"),
            Verdict::AValider("formulaire", _)
        ));
    }
}
