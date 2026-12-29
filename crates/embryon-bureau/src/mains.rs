//! Ce que la main sait faire de Windows. Une vraie main sous Windows, une fausse dans les tests.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;

use crate::fenetres::Fenetre;
use crate::garde::{Element, Raccourci};

/// Faux dès que Jérémie arrête Embryon ou coupe l'interrupteur.
pub type Continuer = Arc<dyn Fn() -> bool + Send + Sync>;

/// Jérémie s'est servi de la souris ou du clavier pendant une action réelle.
#[derive(Debug)]
pub struct Reprise;

impl std::fmt::Display for Reprise {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Jérémie se sert de la souris ou du clavier : tu lui laisses la main. N'essaie plus, dis-le-lui")
    }
}
impl std::error::Error for Reprise {}

/// Un lecteur de musique ou de vidéo connu de Windows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Lecteur {
    /// Identifiant de l'application.
    pub id: String,
    /// Morceau et artiste.
    pub titre: String,
    /// En train de jouer ?
    pub joue: bool,
}

/// Commande donnée à un lecteur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Commande {
    Lecture,
    Pause,
    Suivant,
    Precedent,
}

/// Une application du menu Démarrer.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Installee {
    /// Nom affiché.
    pub nom: String,
    /// Identifiant, qui sert à la lancer.
    pub id: String,
    /// Programme ou commande derrière le raccourci, si Windows le dit.
    pub cible: String,
}

/// Où mettre une fenêtre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Placement {
    Devant,
    Reduite,
    Agrandie,
}

/// Les gestes possibles. Aucun ne vérifie les barrières : c'est le rôle de [`crate::Bureau`].
pub trait Mains: Send {
    /// Fenêtres ouvertes, de la plus en avant à la plus en arrière.
    fn fenetres(&mut self) -> Result<Vec<Fenetre>>;
    /// Contenu d'une fenêtre et de ses menus ; le numéro d'un élément est sa place.
    fn elements(&mut self, f: &Fenetre) -> Result<Vec<Element>>;
    /// Noms de ce qui contient cet élément de la dernière lecture.
    fn parents(&mut self, e: &Element) -> Result<Vec<String>>;
    /// L'élément est-il toujours celui qu'on a lu (même nom, même genre) ?
    fn inchange(&mut self, e: &Element) -> bool;
    /// Élément sous un point du bureau, si ce point est bien dans cette fenêtre.
    fn au_point(&mut self, f: &Fenetre, x: i32, y: i32) -> Result<Element>;
    /// Élément qui a le clavier dans cette fenêtre.
    fn focalise(&mut self, f: &Fenetre) -> Result<Option<Element>>;
    /// Dossier ouvert dans une fenêtre de l'explorateur.
    fn dossier(&mut self, f: &Fenetre) -> Option<PathBuf>;
    /// Actionne un élément ; `double` : double-clic à la souris. Renvoie la manière.
    fn cliquer(
        &mut self,
        f: &Fenetre,
        e: &Element,
        double: bool,
        c: &Continuer,
    ) -> Result<&'static str>;
    /// Clic à la souris en un point du bureau.
    fn cliquer_point(
        &mut self,
        f: &Fenetre,
        x: i32,
        y: i32,
        double: bool,
        c: &Continuer,
    ) -> Result<()>;
    /// Écrit dans un champ. Renvoie la manière.
    fn ecrire(
        &mut self,
        f: &Fenetre,
        e: &Element,
        texte: &str,
        c: &Continuer,
    ) -> Result<&'static str>;
    /// Appuie sur des touches.
    fn touches(&mut self, f: &Fenetre, r: &Raccourci, c: &Continuer) -> Result<()>;
    /// Fait défiler l'élément, ou ce qui le contient.
    fn defiler(&mut self, f: &Fenetre, e: &Element, bas: bool) -> Result<()>;
    /// Met devant, réduit, agrandit.
    fn placer(&mut self, f: &Fenetre, p: Placement) -> Result<()>;
    /// Demande poliment la fermeture (comme la croix).
    fn fermer(&mut self, f: &Fenetre) -> Result<()>;
    /// Lecteurs connus de Windows.
    fn lecteurs(&mut self) -> Result<Vec<Lecteur>>;
    /// Commande un lecteur.
    fn commander(&mut self, id: &str, c: Commande) -> Result<bool>;
    /// Applications du menu Démarrer.
    fn installees(&mut self) -> Result<Vec<Installee>>;
    /// Lance l'une d'elles.
    fn lancer(&mut self, a: &Installee) -> Result<()>;
    /// Une demande est finie : remettre en place ce qui a été dérangé pour la faire.
    fn finir(&mut self) {}
    /// Attend un peu.
    fn attendre(&mut self, ms: u64) {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
}
