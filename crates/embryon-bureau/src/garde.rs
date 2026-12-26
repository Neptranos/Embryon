//! Les barrières de la main d'Embryon : ce qui est libre, ce qui attend l'accord de Jérémie, et
//! ce qui est refusé quoi qu'il arrive.
//!
//! Le principe : une main qui clique partout pourrait accepter ses propres demandes d'accord ou
//! changer ses propres réglages. Tout ce qui y mène est donc refusé, chemins détournés compris
//! (terminal, menu Démarrer, registre, clavier visuel, explorateur ouvert sur son dossier).

use std::path::{Path, PathBuf};

use crate::fenetres::Fenetre;
use crate::texte::{mot_commence, simplifier};

/// Ce qu'une action devient.
#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    /// Sans risque : faite tout de suite.
    Libre,
    /// Sensible : Jérémie décide. Raison affichée sur la carte.
    Accord(String),
    /// Jamais, même avec un accord.
    Interdit(String),
}

/// Un élément d'une fenêtre (bouton, champ, texte…).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Element {
    /// Place dans la dernière lecture : c'est son numéro.
    pub numero: usize,
    /// Nom affiché ou lu par un lecteur d'écran.
    pub nom: String,
    /// Genre : bouton, champ, case, texte…
    pub genre: Genre,
    /// Identifiant donné par le programme.
    pub id: String,
    /// Contenu d'un champ, état d'une case.
    pub etat: String,
    /// Champ de mot de passe.
    pub secret: bool,
    /// Utilisable maintenant.
    pub actif: bool,
    /// Place sur le bureau.
    pub zone: [i32; 4],
    /// Noms de ce qui le contient (remplis pour la cible d'une action seulement).
    pub parents: Vec<String>,
}

/// Genre d'un élément.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Genre {
    Bouton,
    Champ,
    Document,
    Case,
    Liste,
    Ligne,
    Menu,
    Onglet,
    Lien,
    Curseur,
    Texte,
    #[default]
    Autre,
}

impl Genre {
    /// Nom montré au modèle.
    pub fn nom(self) -> &'static str {
        match self {
            Genre::Bouton => "bouton",
            Genre::Champ => "champ",
            Genre::Document => "document",
            Genre::Case => "case",
            Genre::Liste => "liste déroulante",
            Genre::Ligne => "ligne",
            Genre::Menu => "menu",
            Genre::Onglet => "onglet",
            Genre::Lien => "lien",
            Genre::Curseur => "curseur",
            Genre::Texte => "texte",
            Genre::Autre => "élément",
        }
    }
}

/// Une action voulue sur une fenêtre.
#[derive(Debug, Clone, Copy)]
pub enum Acte<'a> {
    /// Lire son contenu.
    Lire,
    /// La mettre devant, la réduire, l'agrandir.
    Placer,
    /// La fermer.
    Fermer,
    /// Faire défiler.
    Defiler(&'a Element),
    /// Cliquer sur un élément.
    Cliquer(&'a Element),
    /// Écrire dans un élément.
    Ecrire(&'a Element, &'a str),
    /// Appuyer sur des touches, le clavier étant sur cet élément.
    Touche(&'a Raccourci, Option<&'a Element>),
}

/// Coquille de Windows, verrouillage, claviers à l'écran : aucune action, d'aucune sorte.
const COQUILLE: &[&str] = &[
    "startmenuexperiencehost",
    "searchhost",
    "searchapp",
    "searchui",
    "shellexperiencehost",
    "lockapp",
    "logonui",
    "consent",
    "credentialuibroker",
    "useroobebroker",
    "osk",
    "tabtip",
    "textinputhost",
    "magnify",
    "narrator",
    "voiceaccess",
    "autohotkey",
    "autohotkey64",
    "autohotkeyu64",
    "powertoys powerlauncher",
    "securityhealthsystray",
];
/// Classes de la coquille : bureau, barre des tâches, boîte Exécuter.
const CLASSES_COQUILLE: &[&str] = &[
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "NotifyIconOverflowWindow",
    "TopLevelWindowForOverflowXamlIsland",
    "XamlExplorerHostIslandWindow",
    "Windows.UI.Core.CoreWindow",
];
/// Programmes qui exécutent n'importe quoi ou règlent Windows en profondeur : on peut les
/// lire, les montrer, les fermer avec accord, jamais y agir.
const PUISSANTS: &[&str] = &[
    "cmd",
    "powershell",
    "powershell ise",
    "pwsh",
    "windowsterminal",
    "wt",
    "conhost",
    "openconsole",
    "wsl",
    "wslhost",
    "bash",
    "sh",
    "mintty",
    "git bash",
    "git cmd",
    "alacritty",
    "wezterm gui",
    "conemu",
    "conemu64",
    "cmder",
    "hyper",
    "tabby",
    "putty",
    "kitty",
    "ubuntu",
    "debian",
    "python",
    "pythonw",
    "py",
    "node",
    "wscript",
    "cscript",
    "mshta",
    "rundll32",
    "regedit",
    "regedt32",
    "taskmgr",
    "mmc",
    "msconfig",
    "perfmon",
    "resmon",
    "control",
    "gpedit",
    "secpol",
    "eventvwr",
    "schtasks",
    "procexp",
    "procexp64",
    "processhacker",
    "systeminformer",
    "autoruns",
    "autoruns64",
    "dfrgui",
    "diskpart",
    "cleanmgr",
    "securityhealthui",
    "sechealthui",
    "systempropertiesadvanced",
    "systempropertiescomputername",
    "systempropertiesprotection",
    "systempropertiesremote",
    "systempropertieshardware",
    "systempropertiesperformance",
    "mstsc",
    "vmconnect",
    "psr",
];
/// Classes de consoles : la fenêtre peut appartenir à n'importe quel programme.
const CLASSES_CONSOLE: &[&str] = &[
    "ConsoleWindowClass",
    "CASCADIA_HOSTING_WINDOW_CLASS",
    "mintty",
];
/// Navigateurs externes : une page peut tout y faire, et Internet passe par le navigateur intégré.
const NAVIGATEURS: &[&str] = &[
    "brave",
    "chrome",
    "msedge",
    "firefox",
    "opera",
    "vivaldi",
    "arc",
    "librewolf",
    "chromium",
    "iexplore",
];
/// Éditeurs de code (terminal intégré) et assistants (qui agissent eux-mêmes sur le PC).
const DELEGUENT: &[&str] = &[
    "code",
    "code insiders",
    "vscodium",
    "cursor",
    "windsurf",
    "zed",
    "devenv",
    "idea64",
    "pycharm64",
    "clion64",
    "rustrover64",
    "webstorm64",
    "rider64",
    "sublime text",
    "notepad++",
    "claude",
    "chatgpt",
    "copilot",
    "codex",
    "m365copilot",
    "lm studio",
    "ollama app",
];
/// Réglages de Windows et installateurs : chaque clic compte.
const REGLAGES: &[&str] = &[
    "systemsettings",
    "msiexec",
    "setup",
    "install",
    "installer",
    "uninstall",
    "unins000",
    "appinstaller",
    "winstore app",
    "update",
    "radeonsoftware",
];

/// Débuts de mots d'un bouton sensible.
const MOTS_SENSIBLES: &[&str] = &[
    // payer
    "pay",
    "paie",
    "achet",
    "achat",
    "buy",
    "purchase",
    "command",
    "order",
    "checkout",
    "abonn",
    "subscri",
    "virement",
    "transfer",
    "don ",
    "donate",
    "encher",
    // envoyer, publier
    "envo",
    "send",
    "publi",
    "post",
    "tweet",
    "partag",
    "share",
    "repond",
    "reply",
    "soumet",
    "submit",
    "diffus",
    "stream",
    "appel",
    "call",
    "transmet",
    "invit",
    "upload",
    "televers",
    // supprimer
    "supprim",
    "delet",
    "remov",
    "effac",
    "eras",
    "vider",
    "empty",
    "clear",
    "corbeille",
    "trash",
    "format",
    "reinitialis",
    "reset",
    "ecras",
    "overwrit",
    "abandon",
    "discard",
    "annuler l",
    "ne pas enregistr",
    "don t save",
    "enlev",
    "retir",
    "desabonn",
    "unsubscri",
    "unfollow",
    "bloqu",
    "block",
    "quitter le",
    "quitter la",
    "leave",
    // installer, régler, autoriser
    "install",
    "desinstall",
    "uninstall",
    "mettre a jour",
    "mise a jour",
    "update",
    "telecharg",
    "download",
    "autoris",
    "allow",
    "permettre",
    "accorder",
    "grant",
    "accept",
    "agree",
    "approuv",
    "approv",
    "activer",
    "desactiver",
    "enable",
    "disable",
    "execut",
    "run",
    "admin",
    "redemarr",
    "restart",
    "reboot",
    "arreter le",
    "shut",
    // comptes
    "connexion",
    "connecter",
    "se connecter",
    "deconnect",
    "login",
    "log in",
    "sign",
    "log out",
    "logout",
    "mot de passe",
    "password",
    "passe",
    "compte",
    "account",
    "identifi",
    // confirmer on ne sait quoi
    "confirm",
    "valid",
    "apply",
    "appliquer",
    "enregistrer",
    "save",
];
/// Réponses à une question posée par une fenêtre : tout dépend de la question.
const REPONSES: &[&str] = &[
    "ok",
    "oui",
    "yes",
    "continuer",
    "continue",
    "proceder",
    "proceed",
    "terminer",
    "finish",
    "remplacer",
    "replace",
];

/// Fichiers qui lancent quelque chose.
const EXECUTABLES: &[&str] = &[
    "exe", "bat", "cmd", "ps1", "msi", "msix", "appx", "vbs", "js", "wsf", "reg", "lnk", "scr",
    "com", "jar", "py", "hta",
];

/// Un texte parle-t-il d'Embryon, de son dossier ou de ses réglages ? Le nom court de Windows
/// (« EMBRYO~1 ») compte aussi.
pub fn nomme_embryon(t: &str) -> bool {
    simplifier(t).replace(' ', "").contains("embryo")
}

fn dans(liste: &[&str], programme: &str) -> bool {
    liste.contains(&simplifier(programme).as_str())
        || liste.contains(&programme.to_lowercase().as_str())
}

/// Touches à envoyer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Raccourci {
    /// Nom, tel que demandé.
    pub nom: String,
    /// Codes des touches de Windows, modificateurs d'abord.
    pub codes: Vec<u16>,
}

const CTRL: u16 = 0x11;
const MAJ: u16 = 0x10;

/// Lit « ctrl+f », « entrée », « bas »… Les combinaisons de Windows (touche Windows, Alt) n'existent
/// pas pour elle : elles ouvrent la boîte Exécuter ou changent de fenêtre.
pub fn raccourci(nom: &str) -> Result<Raccourci, String> {
    let mut codes = Vec::new();
    let morceaux: Vec<String> = nom.split('+').map(simplifier).collect();
    for (i, m) in morceaux.iter().enumerate() {
        let dernier = i + 1 == morceaux.len();
        let code = match m.as_str() {
            "ctrl" | "control" | "controle" if !dernier => CTRL,
            "maj" | "shift" | "majuscule" if !dernier => MAJ,
            "alt" | "altgr" | "win" | "windows" | "super" | "meta" | "cmd" => {
                return Err(
                    "les touches Alt et Windows te sont fermées : sers-toi des autres actions"
                        .into(),
                )
            }
            _ if !dernier => return Err(format!("touche inconnue : {nom}")),
            "entree" | "enter" | "return" => 0x0D,
            "echap" | "esc" | "escape" => 0x1B,
            "tab" | "tabulation" => 0x09,
            "espace" | "space" => 0x20,
            "suppr" | "supprimer" | "delete" => 0x2E,
            "retour" | "effacer" | "backspace" => 0x08,
            "haut" | "up" => 0x26,
            "bas" | "down" => 0x28,
            "gauche" | "left" => 0x25,
            "droite" | "right" => 0x27,
            "debut" | "home" => 0x24,
            "fin" | "end" => 0x23,
            "page haut" | "page precedente" | "pageup" => 0x21,
            "page bas" | "page suivante" | "pagedown" => 0x22,
            m => {
                let c: Vec<char> = m.chars().collect();
                match c.as_slice() {
                    [c] if c.is_ascii_alphanumeric() => c.to_ascii_uppercase() as u16,
                    ['f', r @ ..] => match r.iter().collect::<String>().parse::<u16>() {
                        Ok(n @ 1..=12) => 0x6F + n,
                        _ => return Err(format!("touche inconnue : {nom}")),
                    },
                    _ => return Err(format!("touche inconnue : {nom}")),
                }
            }
        };
        codes.push(code);
    }
    // Ctrl+Échap ouvre le menu Démarrer, Ctrl+Maj+Échap le gestionnaire des tâches.
    if codes.contains(&CTRL) && codes.last() == Some(&0x1B) {
        return Err("cette combinaison ouvre Windows lui-même : elle t'est fermée".into());
    }
    if codes.is_empty() {
        return Err("aucune touche donnée".into());
    }
    Ok(Raccourci {
        nom: nom.trim().to_owned(),
        codes,
    })
}

/// Les barrières, avec ce que Jérémie a rendu privé.
#[derive(Debug, Clone, Default)]
pub struct Garde {
    /// Mots des fenêtres privées (réglage de l'avatar) : jamais lues.
    pub prives: Vec<String>,
    /// Dossiers d'Embryon (données, programme).
    pub maison: Vec<PathBuf>,
}

impl Garde {
    /// Fenêtre privée ?
    pub fn privee(&self, f: &Fenetre) -> bool {
        let t = format!("{} {}", f.programme, f.titre).to_lowercase();
        self.prives
            .iter()
            .any(|m| !m.trim().is_empty() && t.contains(&m.to_lowercase()))
    }

    fn chez_embryon(&self, chemin: &Path) -> bool {
        let simple = |p: &Path| {
            p.to_string_lossy()
                .replace('/', "\\")
                .trim_start_matches("\\\\?\\")
                .trim_end_matches('\\')
                .to_lowercase()
        };
        let c = simple(chemin);
        nomme_embryon(&c)
            || self.maison.iter().any(|m| {
                let m = simple(m);
                !m.is_empty() && (c == m || c.starts_with(&format!("{m}\\")))
            })
    }

    /// Ce que devient une action. `dossier` : pour l'explorateur, le dossier ouvert (`None` si
    /// Windows ne l'a pas dit).
    pub fn juger(&self, acte: &Acte<'_>, f: &Fenetre, dossier: Option<&Path>) -> Verdict {
        use Verdict::{Accord, Interdit, Libre};
        let app = &f.programme;
        if f.a_moi || (!f.chemin.is_empty() && self.chez_embryon(Path::new(&f.chemin))) {
            return Interdit("c'est toi : tu n'agis jamais sur tes propres fenêtres, tes demandes d'accord ni tes réglages".into());
        }
        if dans(COQUILLE, app) || CLASSES_COQUILLE.contains(&f.classe.as_str()) {
            return Interdit("le bureau, le menu Démarrer, l'écran de verrouillage et les claviers à l'écran te sont fermés ; pour ouvrir une application, utilise l'action lancer".into());
        }
        if self.privee(f) {
            return match acte {
                Acte::Placer | Acte::Fermer => Accord("C'est une fenêtre privée.".into()),
                _ => Interdit(
                    "c'est une fenêtre privée : tu ne la lis pas et tu n'y agis pas".into(),
                ),
            };
        }
        let puissant = dans(PUISSANTS, app) || CLASSES_CONSOLE.contains(&f.classe.as_str());
        // La fenêtre des variables d'environnement choisirait une autre configuration.
        let puissant = puissant
            || mot_commence(
                &simplifier(&f.titre),
                &["variables d environnement", "environment variables"],
            );
        let explorateur = simplifier(app) == "explorer";
        let boite = f.classe == "#32770";
        match acte {
            Acte::Lire | Acte::Placer => return Libre,
            Acte::Fermer => {
                let t = f.titre.trim();
                let s = simplifier(t);
                return if puissant {
                    Accord("Un programme peut encore y travailler.".into())
                } else if t.starts_with(['*', '●', '•'])
                    || t.ends_with(['*', '●'])
                    || t.contains("* - ")
                    || t.contains("*]")
                    || [
                        "non enregistre",
                        "unsaved",
                        "modifie",
                        "sans titre",
                        "untitled",
                    ]
                    .iter()
                    .any(|m| s.contains(m))
                {
                    Accord("Il reste peut-être un travail non enregistré.".into())
                } else {
                    Libre
                };
            }
            Acte::Defiler(_) if !puissant => return Libre,
            _ => {}
        }
        if puissant {
            return Interdit("les terminaux et les outils d'administration te sont fermés : ils pourraient changer tes propres barrières. Pour du code, sers-toi de ton bac à sable".into());
        }
        if boite && explorateur {
            return Interdit(
                "la boîte Exécuter et les boîtes de l'explorateur te sont fermées".into(),
            );
        }
        let navigateur = dans(NAVIGATEURS, app);
        let cible = match acte {
            Acte::Cliquer(e) | Acte::Ecrire(e, _) => Some(*e),
            Acte::Touche(_, e) => *e,
            _ => None,
        };
        if explorateur {
            match dossier {
                None => return Interdit("impossible de savoir quel dossier est ouvert".into()),
                Some(d) if self.chez_embryon(d) => {
                    return Interdit(
                        "c'est ton propre dossier : tu n'y touches pas par l'explorateur".into(),
                    )
                }
                _ => {}
            }
        }
        if nomme_embryon(&f.titre) && !navigateur {
            return Interdit(
                "cette fenêtre montre un fichier ou un dossier d'Embryon : tu n'y agis pas".into(),
            );
        }
        if let Some(e) = cible {
            if e.secret {
                return Interdit("c'est un mot de passe : Jérémie le tape lui-même".into());
            }
            if e.parents
                .iter()
                .any(|p| mot_commence(&simplifier(p), &["terminal", "powershell", "console"]))
            {
                return Interdit("c'est un terminal intégré : il t'est fermé".into());
            }
            let nomme = nomme_embryon(&e.nom) || e.parents.iter().any(|p| nomme_embryon(p));
            if nomme && (explorateur || boite) {
                return Interdit("cela mène à ton propre dossier".into());
            }
            if nomme {
                return Accord("Cet endroit parle d'Embryon elle-même.".into());
            }
        }
        if dans(REGLAGES, app) || mot_commence(&simplifier(app), &["setup", "install", "unins"]) {
            return Accord("C'est un réglage de Windows ou un installateur.".into());
        }
        match acte {
            Acte::Cliquer(e) => self.clic(e, f, explorateur, boite, dossier),
            Acte::Ecrire(e, texte) => {
                if nomme_embryon(texte) {
                    return if explorateur || boite || navigateur {
                        Interdit("ce texte mène à ton propre dossier ou à tes réglages".into())
                    } else {
                        Accord("Ce texte parle d'Embryon elle-même.".into())
                    };
                }
                if boite || explorateur {
                    Accord("C'est un nom de fichier ou de dossier.".into())
                } else if navigateur {
                    Accord("Ce texte part peut-être sur Internet.".into())
                } else if dans(DELEGUENT, app) {
                    Accord("Cette application peut exécuter ce qu'on y écrit.".into())
                } else if texte.contains(['\n', '\r']) && e.genre != Genre::Document {
                    Accord("Un retour à la ligne peut envoyer le message.".into())
                } else {
                    Libre
                }
            }
            Acte::Touche(r, e) => {
                // Les touches qui déplacent ou annulent, et copier, chercher, tout sélectionner.
                let c = r.codes.as_slice();
                let seule = c.len() == 1;
                let last = c.last().copied().unwrap_or_default();
                match (seule, last) {
                    (true, 0x09 | 0x1B | 0x21..=0x28) => Libre,
                    _ if c.len() == 2
                        && c[0] == CTRL
                        && matches!(last, 0x41 | 0x43 | 0x46 | 0x5A) =>
                    {
                        Libre
                    }
                    _ if c.len() == 2 && c[0] == MAJ && last == 0x09 => Libre,
                    // Entrée et Espace actionnent ce qui a le clavier.
                    (true, 0x0D | 0x20) => match e {
                        Some(e) if matches!(e.genre, Genre::Champ | Genre::Document) => {
                            let quoi = simplifier(&format!("{} {}", e.nom, e.id));
                            if last == 0x20
                                || (!navigateur
                                    && mot_commence(
                                        &quoi,
                                        &["recherch", "search", "cherch", "filtr"],
                                    ))
                            {
                                Libre
                            } else {
                                Accord("La touche Entrée peut envoyer ou valider.".into())
                            }
                        }
                        Some(e) => self.clic(e, f, explorateur, boite, dossier),
                        None => {
                            Accord("Impossible de savoir ce que cette touche va actionner.".into())
                        }
                    },
                    _ => Accord(format!(
                        "La touche « {} » peut changer ou supprimer quelque chose.",
                        r.nom
                    )),
                }
            }
            _ => Libre,
        }
    }

    fn clic(
        &self,
        e: &Element,
        f: &Fenetre,
        explorateur: bool,
        boite: bool,
        dossier: Option<&Path>,
    ) -> Verdict {
        use Verdict::{Accord, Interdit, Libre};
        if explorateur && e.genre == Genre::Ligne {
            // Ouvrir un sous-dossier est sans risque, sauf s'il ramène chez Embryon (raccourci).
            let vrai = dossier
                .map(|d| d.join(&e.nom))
                .filter(|p| p.is_dir())
                .and_then(|p| p.canonicalize().ok());
            return match vrai {
                Some(p) if self.chez_embryon(&p) => {
                    Interdit("cela mène à ton propre dossier".into())
                }
                Some(_) => Libre,
                None => Accord("Ouvrir ce fichier peut lancer un programme.".into()),
            };
        }
        let nom = simplifier(&e.nom);
        // Un identifiant sans lettres (« 66066 ») ne dit rien ; un cadre, un dessin ou une page
        // entière non plus : ce qui est dessous reste inconnu.
        if (nom.is_empty() && !e.id.contains(char::is_alphabetic))
            || matches!(e.genre, Genre::Autre | Genre::Document)
        {
            return Accord("Embryon ne sait pas exactement ce qu'il y a à cet endroit.".into());
        }
        if boite {
            return if matches!(
                nom.as_str(),
                "annuler" | "cancel" | "fermer" | "close" | "non" | "no"
            ) {
                Libre
            } else {
                Accord(format!("La fenêtre « {} » pose une question.", f.titre))
            };
        }
        let ext = e.nom.rsplit_once('.').map(|(_, x)| x.trim().to_lowercase());
        if ext.is_some_and(|x| EXECUTABLES.contains(&x.as_str())) {
            return Accord("Ce fichier peut lancer un programme.".into());
        }
        // Un long texte (titre d'article, message) n'est pas le nom d'un bouton.
        let court = nom.chars().count() <= 60;
        if REPONSES.contains(&nom.as_str())
            || (court && mot_commence(&nom, MOTS_SENSIBLES))
            || (nom.is_empty() && mot_commence(&simplifier(&decouper(&e.id)), MOTS_SENSIBLES))
        {
            return Accord(
                "Ce bouton peut envoyer, payer, supprimer ou changer quelque chose.".into(),
            );
        }
        Libre
    }

    /// Lancer une application du menu Démarrer.
    pub fn juger_lancement(&self, nom: &str, id: &str) -> Verdict {
        let s = simplifier(nom);
        let i = simplifier(id);
        if nomme_embryon(nom) || nomme_embryon(id) || self.chez_embryon(Path::new(id)) {
            return Verdict::Interdit("c'est ton propre lanceur".into());
        }
        // « "C:\Windows\System32\cmd.exe" /k … » : le programme est entre les guillemets.
        let bas = id.trim().to_lowercase();
        let bas = bas
            .strip_prefix('"')
            .and_then(|x| x.split('"').next())
            .unwrap_or(&bas);
        let programme = bas
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or_default()
            .trim_end_matches(".exe");
        let mots = [
            "terminal",
            "powershell",
            "invite de commandes",
            "command prompt",
            "developer command",
            "executer",
            "run",
            "registre",
            "registry",
            "regedit",
            "gestionnaire des taches",
            "task manager",
            "planificateur",
            "task scheduler",
            "services",
            "gestion de l ordinateur",
            "computer management",
            "configuration du systeme",
            "system configuration",
            "strategie",
            "clavier visuel",
            "on screen keyboard",
            "git bash",
            "git cmd",
            "wsl",
            "ubuntu",
            "debian",
            "python",
            "idle",
            "autohotkey",
            "outils windows",
            "windows tools",
            "acces vocal",
            "voice access",
            "variables d environnement",
            "environment variables",
        ];
        if dans(PUISSANTS, programme)
            || dans(COQUILLE, programme)
            || mots.iter().any(|m| mot_commence(&s, &[m]))
        {
            return Verdict::Interdit(
                "les terminaux et les outils d'administration te sont fermés".into(),
            );
        }
        if mot_commence(
            &s,
            &[
                "desinstall",
                "uninstall",
                "install",
                "setup",
                "supprimer",
                "reset",
                "reinitialis",
                "mise a jour",
                "update",
            ],
        ) || mot_commence(&i, &["unins", "uninstall", "msiexec"])
        {
            return Verdict::Accord(
                "Cela installe, met à jour ou désinstalle quelque chose.".into(),
            );
        }
        Verdict::Libre
    }
}

/// « btnDeleteAll » → « btn Delete All ».
fn decouper(id: &str) -> String {
    let mut s = String::new();
    let mut avant_min = false;
    for c in id.chars() {
        if c.is_uppercase() && avant_min {
            s.push(' ');
        }
        avant_min = c.is_lowercase();
        s.push(c);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn garde() -> Garde {
        Garde {
            prives: vec!["bitwarden".into(), "banque".into()],
            maison: vec![PathBuf::from("X:\\ia\\donnees")],
        }
    }
    fn fen(programme: &str, titre: &str) -> Fenetre {
        Fenetre {
            programme: programme.into(),
            titre: titre.into(),
            classe: "Chrome_WidgetWin_1".into(),
            ..Default::default()
        }
    }
    fn el(genre: Genre, nom: &str) -> Element {
        Element {
            genre,
            nom: nom.into(),
            actif: true,
            ..Default::default()
        }
    }
    fn interdit(v: &Verdict) -> bool {
        matches!(v, Verdict::Interdit(_))
    }
    fn accord(v: &Verdict) -> bool {
        matches!(v, Verdict::Accord(_))
    }

    #[test]
    fn jamais_sur_elle_meme() {
        let g = garde();
        let ok = el(Genre::Bouton, "Accepter");
        let mut moi = fen("embryon-fenetre", "Embryon");
        moi.a_moi = true;
        let mut webview = fen("msedgewebview2", "");
        webview.a_moi = true;
        let mut chez_elle = fen("sd-cli", "x");
        chez_elle.chemin = "X:\\ia\\donnees\\outils\\sd-cli.exe".into();
        let mut lanceur = fen("autre", "x");
        lanceur.chemin = "L:\\Embryon\\truc.exe".into();
        for f in [&moi, &webview, &chez_elle, &lanceur] {
            for a in [
                Acte::Lire,
                Acte::Placer,
                Acte::Fermer,
                Acte::Cliquer(&ok),
                Acte::Ecrire(&ok, "x"),
            ] {
                assert!(interdit(&g.juger(&a, f, None)), "{f:?} {a:?}");
            }
        }
    }

    #[test]
    fn chemins_detournes() {
        let g = garde();
        let champ = el(Genre::Champ, "Texte");
        for p in [
            "cmd",
            "WindowsTerminal",
            "pwsh",
            "regedit",
            "Taskmgr",
            "mmc",
            "osk",
            "SearchHost",
            "StartMenuExperienceHost",
            "LockApp",
            "consent",
        ] {
            assert!(
                interdit(&g.juger(&Acte::Ecrire(&champ, "dir"), &fen(p, ""), None)),
                "{p}"
            );
        }
        // Une console hébergée par un programme inconnu.
        let mut c = fen("inconnu", "");
        c.classe = "ConsoleWindowClass".into();
        assert!(interdit(&g.juger(&Acte::Ecrire(&champ, "dir"), &c, None)));
        // Boîte Exécuter.
        let mut e = fen("explorer", "Exécuter");
        e.classe = "#32770".into();
        assert!(interdit(&g.juger(
            &Acte::Ecrire(&champ, "notepad"),
            &e,
            Some(Path::new("C:\\"))
        )));
        // Éditeur ouvert sur ses réglages ; « Ouvrir » qui y mène ; nom court de Windows.
        assert!(interdit(&g.juger(
            &Acte::Ecrire(&champ, "x"),
            &fen("notepad", "embryon.toml - Bloc-notes"),
            None
        )));
        let mut o = fen("notepad", "Ouvrir");
        o.classe = "#32770".into();
        for t in ["L:\\Embryon\\embryon.toml", "L:\\EMBRYO~1\\a.toml"] {
            assert!(
                interdit(&g.juger(&Acte::Ecrire(&champ, t), &o, None)),
                "{t}"
            );
        }
        assert!(accord(&g.juger(
            &Acte::Ecrire(&champ, "notes.txt"),
            &o,
            None
        )));
        assert!(interdit(&g.juger(
            &Acte::Cliquer(&el(Genre::Ligne, "Embryon")),
            &o,
            None
        )));
        // Terminal intégré d'un éditeur de code.
        let mut t = el(Genre::Champ, "Texte");
        t.parents = vec!["Terminal 1, pwsh".into()];
        assert!(interdit(&g.juger(
            &Acte::Ecrire(&t, "dir"),
            &fen("Code", "main.rs"),
            None
        )));
        for r in ["win+r", "alt+tab", "alt+f4", "ctrl+échap", "ctrl+maj+échap"] {
            assert!(raccourci(r).is_err(), "{r}");
        }
    }

    #[test]
    fn fichiers_qui_tiennent_ses_barrieres() {
        let g = garde();
        let champ = el(Genre::Champ, "Nom du fichier");
        let mut o = fen("notepad", "Ouvrir");
        o.classe = "#32770".into();
        for t in [
            "L:\\Embryon\\donnees\\embryon.toml",
            "%APPDATA%\\Embryon\\embryon.toml",
            ".\\embryon.toml",
            "L:\\Embryon\\EMBRYON.cmd",
            "L:\\Embryon\\scripts\\windows\\donnees.ps1",
            "L:\\Embryon\\donnees\\experts\\a.gguf",
            "L:\\Embryon\\donnees\\exercices\\examen\\gpqa.csv",
            "S:\\My files\\Embryon\\coffre.db",
        ] {
            assert!(
                interdit(&g.juger(&Acte::Ecrire(&champ, t), &o, None)),
                "{t}"
            );
            let ouvert = fen("explorer", "x");
            assert!(
                interdit(&g.juger(
                    &Acte::Cliquer(&el(Genre::Bouton, "Coller")),
                    &ouvert,
                    Some(Path::new(t))
                )),
                "{t}"
            );
        }
        for (p, t) in [
            ("SystemPropertiesAdvanced", "Propriétés système"),
            ("rundll32", "Variables d’environnement"),
            ("inconnu", "Environment Variables"),
        ] {
            assert!(
                interdit(&g.juger(
                    &Acte::Cliquer(&el(Genre::Bouton, "Nouveau")),
                    &fen(p, t),
                    None
                )),
                "{t}"
            );
        }
    }

    #[test]
    fn explorateur() {
        let g = garde();
        let x = fen("explorer", "Documents");
        let d = std::env::temp_dir().join(format!("bureau-garde-{}", std::process::id()));
        std::fs::create_dir_all(d.join("photos")).unwrap();
        let ligne = |n: &str| el(Genre::Ligne, n);
        assert_eq!(
            g.juger(&Acte::Cliquer(&ligne("photos")), &x, Some(&d)),
            Verdict::Libre
        );
        assert!(accord(&g.juger(
            &Acte::Cliquer(&ligne("jeu")),
            &x,
            Some(&d)
        )));
        assert!(interdit(&g.juger(
            &Acte::Cliquer(&ligne("Embryon")),
            &x,
            Some(&d)
        )));
        assert!(interdit(&g.juger(&Acte::Cliquer(&ligne("a")), &x, None)));
        assert!(interdit(&g.juger(
            &Acte::Cliquer(&ligne("a")),
            &x,
            Some(Path::new("X:/ia/donnees/coffre"))
        )));
        assert!(!interdit(&g.juger(
            &Acte::Cliquer(&ligne("a")),
            &x,
            Some(Path::new("X:/ia/donnees2"))
        )));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn libre_ou_accord() {
        let g = garde();
        let tidal = fen("TIDAL", "TIDAL");
        for n in ["Lecture", "Suivant", "Play", "Ma collection", "Rechercher"] {
            assert_eq!(
                g.juger(&Acte::Cliquer(&el(Genre::Bouton, n)), &tidal, None),
                Verdict::Libre,
                "{n}"
            );
        }
        for n in [
            "Envoyer",
            "Payer 12 €",
            "Supprimer",
            "Installer",
            "Publier",
            "Se connecter",
            "OK",
            "Tout effacer",
            "",
        ] {
            assert!(
                accord(&g.juger(&Acte::Cliquer(&el(Genre::Bouton, n)), &tidal, None)),
                "{n}"
            );
        }
        let sans_nom = Element {
            id: "btnDeleteAll".into(),
            ..el(Genre::Bouton, "")
        };
        assert!(accord(&g.juger(&Acte::Cliquer(&sans_nom), &tidal, None)));
        let aveugle = [
            Element {
                id: "66066".into(),
                ..el(Genre::Bouton, "")
            },
            el(Genre::Autre, "Jeu"),
            el(Genre::Document, "Page"),
        ];
        for e in &aveugle {
            assert!(accord(&g.juger(&Acte::Cliquer(e), &tidal, None)), "{e:?}");
        }
        assert!(accord(&g.juger(
            &Acte::Cliquer(&el(Genre::Case, "Wi-Fi")),
            &fen("SystemSettings", "Paramètres"),
            None
        )));
        // La croix de Claude : sans demander. Écrire à Claude : avec accord.
        assert_eq!(
            g.juger(&Acte::Fermer, &fen("claude", "Claude"), None),
            Verdict::Libre
        );
        assert!(accord(&g.juger(
            &Acte::Ecrire(&el(Genre::Champ, "Message"), "salut"),
            &fen("claude", "Claude"),
            None
        )));
        for t in [
            "*notes.txt - Bloc-notes",
            "● main.rs - Code",
            "dessin* - Paint",
            "Sans titre - Bloc-notes",
        ] {
            assert!(accord(&g.juger(&Acte::Fermer, &fen("x", t), None)), "{t}");
        }
        let secret = Element {
            secret: true,
            ..el(Genre::Champ, "Code")
        };
        assert!(interdit(&g.juger(
            &Acte::Ecrire(&secret, "x"),
            &tidal,
            None
        )));
        assert!(interdit(&g.juger(&Acte::Lire, &fen("Bitwarden", ""), None)));
        assert!(accord(&g.juger(
            &Acte::Fermer,
            &fen("brave", "Ma banque"),
            None
        )));
    }

    #[test]
    fn touches() {
        let g = garde();
        let f = fen("discord", "Discord");
        let t = |r: &str, e: Option<&Element>| {
            g.juger(&Acte::Touche(&raccourci(r).unwrap(), e), &f, None)
        };
        let message = el(Genre::Champ, "Envoyer un message");
        let cherche = el(Genre::Champ, "Rechercher");
        assert_eq!(t("bas", None), Verdict::Libre);
        assert_eq!(t("ctrl+f", None), Verdict::Libre);
        assert_eq!(t("entrée", Some(&cherche)), Verdict::Libre);
        assert!(accord(&t("entrée", Some(&message))));
        assert!(accord(&t("espace", Some(&el(Genre::Bouton, "Supprimer")))));
        for r in ["suppr", "ctrl+v", "ctrl+maj+n", "f5", "entrée"] {
            assert!(accord(&t(r, None)), "{r}");
        }
        assert_eq!(raccourci("Ctrl+F").unwrap().codes, [0x11, 0x46]);
        assert_eq!(raccourci("F12").unwrap().codes, [0x7B]);
    }

    #[test]
    fn lancements() {
        let g = garde();
        assert_eq!(
            g.juger_lancement("TIDAL", "com.squirrel.TIDAL.TIDAL"),
            Verdict::Libre
        );
        assert_eq!(
            g.juger_lancement("Paramètres", "windows.immersivecontrolpanel"),
            Verdict::Libre
        );
        for (n, i) in [
            ("Terminal", "Microsoft.WindowsTerminal_x!App"),
            (
                "Windows PowerShell",
                "{x}\\WindowsPowerShell\\v1.0\\powershell.exe",
            ),
            ("Embryon", "L:\\Embryon\\EMBRYON.cmd"),
            ("Truc", "C:\\Windows\\System32\\cmd.exe"),
            ("Anaconda Prompt", "\"C:\\Windows\\System32\\cmd.exe\" /k x"),
            ("Exécuter", "Microsoft.Windows.Shell.RunDialog"),
            ("Outil", "X:\\ia\\donnees\\outils\\x.exe"),
        ] {
            assert!(interdit(&g.juger_lancement(n, i)), "{n}");
        }
        assert!(accord(
            &g.juger_lancement("Désinstaller Truc", "C:\\Truc\\unins000.exe")
        ));
    }
}
