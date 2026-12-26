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
    /// Valeur actuelle (choix d'une liste, case cochée, texte d'un champ).
    pub etat: String,
    /// Choix d'une liste.
    pub options: Vec<String>,
    /// Champ de carte bancaire, d'IBAN ou de code reçu par message.
    pub carte: bool,
    /// Site du cadre où il se trouve, si ce n'est pas la page elle-même.
    pub cadre: String,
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
            ("input", "file") => "fichier à joindre",
            ("input", _) | ("textarea", _) => "champ",
            ("select", _) => "liste",
            _ if self.role == "link" => "lien",
            _ => "bouton",
        };
        let mut d = format!("[{}] {what} « {} »", self.id, self.label);
        if !self.etat.is_empty() && self.etat != self.label {
            d.push_str(&format!(" = {}", self.etat));
        }
        if !self.options.is_empty() {
            d.push_str(&format!(" (choix : {})", self.options.join(", ")));
        }
        if !self.cadre.is_empty() {
            d.push_str(&format!(" [cadre {}]", self.cadre));
        }
        d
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

/// Actions qui publient, effacent ou engagent, même sans formulaire.
const EFFETS: &[&str] = &[
    "supprimer",
    "effacer",
    "publier",
    "envoyer",
    "poster",
    "confirmer",
    "transférer",
    "virement",
    "résilier",
    "désactiver",
    "réserver",
    "signer",
    "voter",
    "répondre",
    "autoriser",
    "installer",
    "delete",
    "remove",
    "publish",
    "send",
    "submit",
    "post ",
    "confirm",
    "transfer",
    "unsubscribe",
    "deactivate",
    "book now",
    "authorize",
    "allow access",
    "install",
];

/// Fichiers qu'Embryon peut télécharger sans demander : ils ne lancent rien.
const SANS_DANGER: &[&str] = &[
    "txt",
    "md",
    "csv",
    "json",
    "xml",
    "pdf",
    "epub",
    "png",
    "jpg",
    "jpeg",
    "gif",
    "webp",
    "avif",
    "bmp",
    "mp3",
    "ogg",
    "opus",
    "flac",
    "wav",
    "m4a",
    "mp4",
    "webm",
    "mkv",
    "srt",
    "vtt",
    "toml",
    "yaml",
    "yml",
    "jsonl",
    "parquet",
    "gguf",
    "safetensors",
];

/// Un fichier à télécharger demande-t-il l'accord de Jérémie ? Tout ce qui n'est pas connu
/// comme inoffensif : programmes, archives, images disque, raccourcis, macros, inconnus.
pub fn telechargement_a_valider(nom: &str) -> bool {
    let nom = nom.trim_end_matches(['.', ' ']).to_lowercase();
    match nom.rsplit_once('.') {
        Some((_, ext)) => !SANS_DANGER.contains(&ext),
        None => true,
    }
}

/// Le contenu d'un fichier annoncé comme inoffensif est-il en fait un programme, un
/// raccourci, une archive ou une image disque ? Rend ce que c'est.
pub fn deguise(nom: &str, debut: &[u8]) -> Option<&'static str> {
    let ext = nom
        .rsplit_once('.')
        .map(|(_, e)| e.to_lowercase())
        .unwrap_or_default();
    let vrai = if debut.starts_with(b"MZ") {
        "un programme Windows"
    } else if debut.starts_with(b"\x7fELF") {
        "un programme Linux"
    } else if debut.starts_with(&[0x4c, 0, 0, 0, 1, 0x14, 2, 0]) {
        "un raccourci Windows"
    } else if (debut.starts_with(b"PK\x03\x04") && ext != "epub")
        || debut.starts_with(b"Rar!")
        || debut.starts_with(b"7z\xbc\xaf\x27\x1c")
    {
        "une archive"
    } else if debut.starts_with(&[0xd0, 0xcf, 0x11, 0xe0]) {
        "un installateur ou un ancien document Office"
    } else if debut.starts_with(b"#!") {
        "un script"
    } else {
        return None;
    };
    (!telechargement_a_valider(nom)).then_some(vrai)
}

const EXECUTABLES: &[&str] = &[
    ".exe", ".msi", ".msix", ".bat", ".cmd", ".ps1", ".scr", ".dll", ".jar", ".apk", ".vbs",
    ".appx", ".lnk", ".url", ".hta", ".jse", ".wsf", ".reg", ".cab", ".docm", ".xlsm",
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
        // Un lien mène à une page : il ne publie ni n'efface rien par lui-même.
        let lien = e.tag == "a" && e.href.starts_with("http");
        if !lien && has_any(&e.label, EFFETS) && !e.form_search {
            return Verdict::AValider("formulaire", format!("cliquer sur « {} »", e.label));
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
        if e.carte {
            return Verdict::AValider(
                "achat",
                format!(
                    "remplir un champ de carte, d'IBAN ou de code (« {} »)",
                    e.label
                ),
            );
        }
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
        let mut carte = el("input", "text", "Numéro");
        carte.carte = true;
        assert!(matches!(
            g.saisie(&carte, "4970", false),
            Verdict::AValider("achat", _)
        ));
        assert_eq!(g.requete("GET", "https://a.fr/"), Verdict::Libre);
        assert!(matches!(
            g.requete("POST", "https://a.fr/login"),
            Verdict::AValider("formulaire", _)
        ));
    }

    #[test]
    fn boutons_a_effet_et_telechargements() {
        let g = Garde::default();
        let bouton = |label: &str| Element {
            tag: "div".into(),
            role: "button".into(),
            label: label.into(),
            ..Default::default()
        };
        for l in [
            "Supprimer mon compte",
            "Publier",
            "Send message",
            "Confirmer",
        ] {
            assert!(matches!(g.clic(&bouton(l)), Verdict::AValider(..)), "{l}");
        }
        for l in ["Afficher plus", "Tout accepter", "Menu", "Next"] {
            assert_eq!(g.clic(&bouton(l)), Verdict::Libre, "{l}");
        }
        let lien = Element {
            tag: "a".into(),
            href: "https://exemple.fr/aide".into(),
            label: "Supprimer un fichier sous Linux".into(),
            ..Default::default()
        };
        assert_eq!(g.clic(&lien), Verdict::Libre);

        for f in [
            "a.zip",
            "a.iso",
            "a.pdf.lnk",
            "setup.EXE",
            "sansnom",
            "a.exe. ",
            "a.docm",
        ] {
            assert!(telechargement_a_valider(f), "{f}");
        }
        for f in ["notice.pdf", "Photo.JPG", "donnees.csv"] {
            assert!(!telechargement_a_valider(f), "{f}");
        }
        assert_eq!(deguise("a.pdf", b"MZ\x90"), Some("un programme Windows"));
        assert_eq!(deguise("a.pdf", b"%PDF-1.7"), None);
        assert_eq!(deguise("a.epub", b"PK\x03\x04"), None);
        assert_eq!(deguise("a.png", b"PK\x03\x04"), Some("une archive"));
    }
}
