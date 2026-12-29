//! La vraie main : Windows, par ses API officielles.

pub mod fenetres;
mod lancer;
mod medias;
mod saisie;
mod uia;

use std::path::PathBuf;

use anyhow::{bail, Result};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::CoIncrementMTAUsage;
use windows::Win32::UI::WindowsAndMessaging::{
    PostMessageW, ShowWindowAsync, SW_MAXIMIZE, SW_MINIMIZE, WM_CLOSE,
};

use crate::fenetres::Fenetre;
use crate::garde::{Element, Raccourci};
use crate::mains::{Commande, Continuer, Installee, Lecteur, Mains, Placement};

pub(crate) fn h(hwnd: isize) -> HWND {
    HWND(hwnd as *mut _)
}

/// Les mains d'Embryon sous Windows.
pub struct Windows {
    uia: uia::Uia,
    installees: Option<(std::time::Instant, Vec<Installee>)>,
}

impl Windows {
    /// Prépare l'accessibilité. Aucune fenêtre n'est touchée.
    pub fn new() -> Result<Self> {
        // Les objets COM servent depuis n'importe quel fil, sans que chacun ait à s'initialiser.
        // SAFETY: appel sans condition ; le compteur reste pris tant qu'Embryon vit.
        unsafe { CoIncrementMTAUsage()? };
        Ok(Self {
            uia: uia::Uia::new()?,
            installees: None,
        })
    }
}

impl Mains for Windows {
    fn fenetres(&mut self) -> Result<Vec<Fenetre>> {
        fenetres::lister()
    }
    fn elements(&mut self, f: &Fenetre) -> Result<Vec<Element>> {
        self.uia.elements(f)
    }
    fn parents(&mut self, e: &Element) -> Result<Vec<String>> {
        self.uia.parents(e)
    }
    fn inchange(&mut self, e: &Element) -> bool {
        self.uia.inchange(e)
    }
    fn au_point(&mut self, f: &Fenetre, x: i32, y: i32) -> Result<Element> {
        saisie::devant(f)?;
        saisie::meme_fenetre(f, x, y)?;
        self.uia.au_point(x, y)
    }
    fn focalise(&mut self, f: &Fenetre) -> Result<Option<Element>> {
        self.uia.focalise(f)
    }
    fn dossier(&mut self, f: &Fenetre) -> Option<PathBuf> {
        lancer::dossier(f)
    }
    fn cliquer(
        &mut self,
        f: &Fenetre,
        e: &Element,
        double: bool,
        c: &Continuer,
    ) -> Result<&'static str> {
        if !double && saisie::sans_deranger(f, || self.uia.actionner(e))? {
            return Ok("accessibilité, sans toucher à la souris");
        }
        saisie::devant(f)?;
        let (x, y) = self.uia.centre(e)?;
        saisie::cliquer(f, x, y, double, c)?;
        Ok("souris")
    }
    fn cliquer_point(
        &mut self,
        f: &Fenetre,
        x: i32,
        y: i32,
        double: bool,
        c: &Continuer,
    ) -> Result<()> {
        saisie::devant(f)?;
        saisie::cliquer(f, x, y, double, c)
    }
    fn ecrire(
        &mut self,
        f: &Fenetre,
        e: &Element,
        texte: &str,
        c: &Continuer,
    ) -> Result<&'static str> {
        if saisie::sans_deranger(f, || self.uia.remplir(e, texte))? {
            return Ok("accessibilité, sans toucher au clavier");
        }
        saisie::devant(f)?;
        self.uia.donner_le_clavier(e)?;
        if !self.uia.a_le_clavier(e) {
            bail!("ce champ ne prend pas le clavier : clique dessus d'abord");
        }
        saisie::taper(f, texte, c)?;
        Ok("clavier")
    }
    fn touches(&mut self, f: &Fenetre, r: &Raccourci, c: &Continuer) -> Result<()> {
        saisie::devant(f)?;
        saisie::touches(f, &r.codes, c)
    }
    fn defiler(&mut self, _: &Fenetre, e: &Element, bas: bool) -> Result<()> {
        self.uia.defiler(e, bas)
    }
    fn placer(&mut self, f: &Fenetre, p: Placement) -> Result<()> {
        // SAFETY: fenêtre venant de la liste ; si elle a disparu, Windows l'ignore.
        unsafe {
            match p {
                Placement::Devant => return saisie::devant(f),
                Placement::Reduite => _ = ShowWindowAsync(h(f.hwnd), SW_MINIMIZE),
                Placement::Agrandie => _ = ShowWindowAsync(h(f.hwnd), SW_MAXIMIZE),
            }
        }
        Ok(())
    }
    fn fermer(&mut self, f: &Fenetre) -> Result<()> {
        // SAFETY: message posté, comme un clic sur la croix ; le programme décide.
        unsafe { PostMessageW(Some(h(f.hwnd)), WM_CLOSE, WPARAM(0), LPARAM(0))? };
        Ok(())
    }
    fn lecteurs(&mut self) -> Result<Vec<Lecteur>> {
        medias::lister()
    }
    fn commander(&mut self, id: &str, c: Commande) -> Result<bool> {
        medias::commander(id, c)
    }
    fn finir(&mut self) {
        self.uia.finir();
    }
    fn installees(&mut self) -> Result<Vec<Installee>> {
        if let Some((quand, v)) = &self.installees {
            if quand.elapsed().as_secs() < 600 {
                return Ok(v.clone());
            }
        }
        let v = lancer::installees()?;
        self.installees = Some((std::time::Instant::now(), v.clone()));
        Ok(v)
    }
    fn lancer(&mut self, a: &Installee) -> Result<()> {
        lancer::lancer(a)
    }
}
