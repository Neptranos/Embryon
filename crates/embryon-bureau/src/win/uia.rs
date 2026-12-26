//! Lire et actionner une application par l'accessibilité de Windows (UI Automation), la voie
//! des lecteurs d'écran : elle marche fenêtre cachée ou réduite, sans souris ni image.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use windows::core::BSTR;
use windows::Win32::Foundation::POINT;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Accessibility::*;

use super::{fenetres, h};
use crate::fenetres::Fenetre;
use crate::garde::{Element, Genre};

/// Attente maximale d'une application qui ne répond pas.
const DELAI_MS: u32 = 3000;
/// Contenu d'un champ gardé.
const MAX_ETAT: usize = 400;

const TYPES: &[(UIA_CONTROLTYPE_ID, Genre)] = &[
    (UIA_ButtonControlTypeId, Genre::Bouton),
    (UIA_SplitButtonControlTypeId, Genre::Bouton),
    (UIA_EditControlTypeId, Genre::Champ),
    (UIA_DocumentControlTypeId, Genre::Document),
    (UIA_CheckBoxControlTypeId, Genre::Case),
    (UIA_RadioButtonControlTypeId, Genre::Case),
    (UIA_ComboBoxControlTypeId, Genre::Liste),
    (UIA_ListItemControlTypeId, Genre::Ligne),
    (UIA_DataItemControlTypeId, Genre::Ligne),
    (UIA_TreeItemControlTypeId, Genre::Ligne),
    (UIA_MenuItemControlTypeId, Genre::Menu),
    (UIA_TabItemControlTypeId, Genre::Onglet),
    (UIA_HyperlinkControlTypeId, Genre::Lien),
    (UIA_SliderControlTypeId, Genre::Curseur),
    (UIA_TextControlTypeId, Genre::Texte),
];

const PROPRIETES: &[UIA_PROPERTY_ID] = &[
    UIA_NamePropertyId,
    UIA_ControlTypePropertyId,
    UIA_AutomationIdPropertyId,
    UIA_IsEnabledPropertyId,
    UIA_IsPasswordPropertyId,
    UIA_BoundingRectanglePropertyId,
    UIA_IsValuePatternAvailablePropertyId,
    UIA_ValueValuePropertyId,
    UIA_IsTogglePatternAvailablePropertyId,
    UIA_ToggleToggleStatePropertyId,
    UIA_IsSelectionItemPatternAvailablePropertyId,
    UIA_SelectionItemIsSelectedPropertyId,
];

pub struct Uia {
    auto: IUIAutomation2,
    cache: IUIAutomationCacheRequest,
    filtre: IUIAutomationCondition,
    /// Éléments de la dernière lecture, à la place de leur numéro.
    poignees: Vec<IUIAutomationElement>,
    /// Dernier réveil de chaque fenêtre (voir `elements`).
    reveils: HashMap<isize, Instant>,
    /// Fenêtre rendue visible le temps d'une demande.
    montree: Option<super::saisie::Montree>,
}

// SAFETY: les objets client de l'accessibilité vivent dans l'appartement multifil (voir
// `Windows::new`) et s'emploient depuis tout fil de cet appartement ; `Uia` n'est jamais partagé
// entre deux fils à la fois (`&mut self`).
unsafe impl Send for Uia {}

fn genre(t: UIA_CONTROLTYPE_ID) -> Genre {
    TYPES
        .iter()
        .find(|(x, _)| *x == t)
        .map_or(Genre::Autre, |(_, g)| *g)
}

fn texte(e: &IUIAutomationElement, p: UIA_PROPERTY_ID) -> String {
    // SAFETY: propriété demandée dans le cache.
    unsafe { e.GetCachedPropertyValue(p) }
        .ok()
        .and_then(|v| BSTR::try_from(&v).ok())
        .map(|b| b.to_string())
        .unwrap_or_default()
}

fn vrai(e: &IUIAutomationElement, p: UIA_PROPERTY_ID) -> bool {
    // SAFETY: propriété demandée dans le cache.
    unsafe { e.GetCachedPropertyValue(p) }
        .ok()
        .and_then(|v| bool::try_from(&v).ok())
        .unwrap_or(false)
}

fn decrire(e: &IUIAutomationElement, numero: usize) -> Element {
    // SAFETY: lectures du cache.
    unsafe {
        let secret = e.CachedIsPassword().is_ok_and(|b| b.as_bool());
        let g = genre(e.CachedControlType().unwrap_or_default());
        let etat = if secret {
            "mot de passe, jamais lu".to_owned()
        } else if vrai(e, UIA_IsTogglePatternAvailablePropertyId) {
            let v = e.GetCachedPropertyValue(UIA_ToggleToggleStatePropertyId);
            match v.ok().and_then(|v| i32::try_from(&v).ok()) {
                Some(1) => "activé".into(),
                Some(0) => "désactivé".into(),
                _ => String::new(),
            }
        } else if vrai(e, UIA_IsSelectionItemPatternAvailablePropertyId)
            && vrai(e, UIA_SelectionItemIsSelectedPropertyId)
        {
            "choisi".into()
        } else if vrai(e, UIA_IsValuePatternAvailablePropertyId) && g != Genre::Lien {
            texte(e, UIA_ValueValuePropertyId)
                .chars()
                .take(MAX_ETAT)
                .collect()
        } else {
            String::new()
        };
        let r = e.CachedBoundingRectangle().unwrap_or_default();
        Element {
            numero,
            nom: e
                .CachedName()
                .map(|b| b.to_string())
                .unwrap_or_default()
                .trim()
                .to_owned(),
            genre: g,
            id: e
                .CachedAutomationId()
                .map(|b| b.to_string())
                .unwrap_or_default(),
            etat,
            secret,
            actif: e.CachedIsEnabled().is_ok_and(|b| b.as_bool()),
            zone: [r.left, r.top, r.right - r.left, r.bottom - r.top],
            parents: Vec::new(),
        }
    }
}

/// Une page chargée porte son titre ; vide, son document n'a pas de nom.
fn page_prete(v: &[IUIAutomationElement]) -> bool {
    // SAFETY: lectures du cache.
    v.iter().any(|e| unsafe {
        e.CachedControlType()
            .is_ok_and(|t| t == UIA_DocumentControlTypeId)
            && e.CachedName().is_ok_and(|n| !n.is_empty())
    })
}

/// Début du texte d'un document (éditeur, traitement de texte).
fn contenu(e: &IUIAutomationElement) -> String {
    // SAFETY: un motif absent donne une erreur.
    unsafe {
        e.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
            .and_then(|t| t.DocumentRange())
            .and_then(|r| r.GetText(MAX_ETAT as i32))
            .map(|b| b.to_string())
            .unwrap_or_default()
    }
}

impl Uia {
    pub fn new() -> Result<Self> {
        // SAFETY: création d'objets COM, l'appartement multifil étant ouvert.
        unsafe {
            let auto: IUIAutomation2 =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)
                    .context("accessibilité de Windows")?;
            auto.SetConnectionTimeout(DELAI_MS)?;
            auto.SetTransactionTimeout(DELAI_MS)?;
            let cache = auto.CreateCacheRequest()?;
            for p in PROPRIETES {
                cache.AddProperty(*p)?;
            }
            let types = TYPES
                .iter()
                .map(|(t, _)| {
                    auto.CreatePropertyCondition(UIA_ControlTypePropertyId, &t.0.into())
                        .map(Some)
                })
                .collect::<windows::core::Result<Vec<_>>>()?;
            let types = auto.CreateOrConditionFromNativeArray(&types)?;
            let filtre = auto.CreateAndCondition(&auto.ControlViewCondition()?, &types)?;
            Ok(Self {
                auto,
                cache,
                filtre,
                poignees: Vec::new(),
                reveils: HashMap::new(),
                montree: None,
            })
        }
    }

    fn sous(&self, w: windows::Win32::Foundation::HWND) -> Result<Vec<IUIAutomationElement>> {
        // SAFETY: une fenêtre disparue donne une erreur ; indices dans les bornes.
        unsafe {
            let racine = self.auto.ElementFromHandle(w)?;
            let t = racine.FindAllBuildCache(TreeScope_Descendants, &self.filtre, &self.cache)?;
            (0..t.Length()?).map(|i| Ok(t.GetElement(i)?)).collect()
        }
    }

    pub fn elements(&mut self, f: &Fenetre) -> Result<Vec<Element>> {
        let mut v = self
            .sous(h(f.hwnd))
            .with_context(|| format!("{} ne répond pas", f.programme))?;
        // Les applications faites avec Chromium (Tidal, Claude, Discord…) ne construisent leur
        // contenu accessible qu'à la première lecture. Réduites ou entièrement couvertes, elles ne
        // le tiennent plus à jour : les rendre visibles, sans clavier, jusqu'à la fin de la demande.
        if f.classe.starts_with("Chrome_WidgetWin") {
            let montrer = (f.reduite || f.visible == 0) && self.montree.is_none();
            if montrer {
                self.montree = Some(super::saisie::Montree::montrer(f));
            }
            let essai = self.reveils.get(&f.hwnd);
            let reveiller =
                !page_prete(&v) && essai.is_none_or(|t| t.elapsed() > Duration::from_secs(20));
            if reveiller {
                self.reveils.insert(f.hwnd, Instant::now());
            }
            let tours = match (montrer, reveiller) {
                (_, true) => 15,
                (true, false) => 3,
                _ => 0,
            };
            for i in 0..tours {
                std::thread::sleep(Duration::from_millis(200));
                let n = v.len();
                v = self.sous(h(f.hwnd))?;
                if i > 0 && v.len() == n && page_prete(&v) {
                    break;
                }
            }
        }
        for w in fenetres::satellites(f) {
            v.extend(self.sous(w).unwrap_or_default());
        }
        self.poignees.clear();
        let mut r: Vec<Element> = Vec::with_capacity(v.len());
        for e in v {
            let x = decrire(&e, r.len());
            // L'étiquette d'un bouton est aussi un texte à l'intérieur : une fois suffit.
            if x.genre == Genre::Texte
                && (x.nom.is_empty() || r.last().is_some_and(|a| a.nom == x.nom))
            {
                continue;
            }
            let mut x = x;
            if x.genre == Genre::Document && x.etat.is_empty() && !x.secret {
                x.etat = contenu(&e);
            }
            self.poignees.push(e);
            r.push(x);
        }
        Ok(r)
    }

    pub fn finir(&mut self) {
        self.montree = None;
    }

    fn poignee(&self, e: &Element) -> Result<&IUIAutomationElement> {
        self.poignees
            .get(e.numero)
            .ok_or_else(|| anyhow!("cet élément n'est plus connu : relis l'application"))
    }

    fn ancetres(&self, e: &IUIAutomationElement) -> Result<Vec<String>> {
        let mut noms = Vec::new();
        // SAFETY: remontée de l'arbre, bornée.
        unsafe {
            let marche = self.auto.ControlViewWalker()?;
            let mut x = e.clone();
            for _ in 0..40 {
                // Une erreur ou l'absence de parent : on est en haut.
                let Ok(p) = marche.GetParentElement(&x) else {
                    break;
                };
                let nom = p.CurrentName().map(|b| b.to_string()).unwrap_or_default();
                if !nom.is_empty() {
                    noms.push(nom);
                }
                x = p;
            }
        }
        Ok(noms)
    }

    pub fn parents(&self, e: &Element) -> Result<Vec<String>> {
        self.ancetres(self.poignee(e)?)
    }

    pub fn inchange(&self, e: &Element) -> bool {
        // SAFETY: lectures d'un élément, qui échouent s'il a disparu.
        self.poignee(e).is_ok_and(|p| unsafe {
            p.CurrentName().is_ok_and(|n| n.to_string().trim() == e.nom)
                && p.CurrentControlType().is_ok_and(|t| genre(t) == e.genre)
                && p.CurrentIsPassword().is_ok_and(|s| s.as_bool() == e.secret)
        })
    }

    pub fn au_point(&mut self, x: i32, y: i32) -> Result<Element> {
        // SAFETY: lecture sous un point.
        let e = unsafe {
            self.auto
                .ElementFromPointBuildCache(POINT { x, y }, &self.cache)?
        };
        let mut d = decrire(&e, usize::MAX);
        d.parents = self.ancetres(&e)?;
        Ok(d)
    }

    pub fn focalise(&mut self, f: &Fenetre) -> Result<Option<Element>> {
        // SAFETY: lecture de l'élément qui a le clavier.
        unsafe {
            if !super::saisie::est_devant(f) {
                return Ok(None);
            }
            let Ok(e) = self.auto.GetFocusedElementBuildCache(&self.cache) else {
                return Ok(None);
            };
            let mut d = decrire(&e, usize::MAX);
            d.parents = self.ancetres(&e)?;
            Ok(Some(d))
        }
    }

    /// Actionne sans souris. Faux si l'élément ne le permet pas : rien n'a alors été fait.
    pub fn actionner(&self, e: &Element) -> Result<bool> {
        let p = self.poignee(e)?;
        // SAFETY: un motif absent donne une erreur, prise pour « ne le permet pas ».
        let r = unsafe {
            if let Ok(i) = p.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
            {
                i.Invoke()
            } else if let Ok(t) =
                p.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
            {
                t.Toggle()
            } else if let Ok(s) = p.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(
                UIA_SelectionItemPatternId,
            ) {
                s.Select()
            } else if let Ok(x) = p.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(
                UIA_ExpandCollapsePatternId,
            ) {
                match x.CurrentExpandCollapseState() {
                    Ok(e) if e == ExpandCollapseState_Collapsed => x.Expand(),
                    _ => x.Collapse(),
                }
            } else {
                match p.GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(
                    UIA_LegacyIAccessiblePatternId,
                ) {
                    Ok(l) if l.CurrentDefaultAction().is_ok_and(|a| !a.is_empty()) => {
                        l.DoDefaultAction()
                    }
                    _ => return Ok(false),
                }
            }
        };
        match r {
            Ok(()) => Ok(true),
            // Le bouton a ouvert une boîte qui attend une réponse : l'action est partie, la
            // refaire à la souris cliquerait deux fois.
            Err(x) if x.code().0 as u32 == UIA_E_TIMEOUT => Ok(true),
            Err(x) => Err(anyhow!("l'application a refusé : {}", x.message())),
        }
    }

    pub fn centre(&self, e: &Element) -> Result<(i32, i32)> {
        let p = self.poignee(e)?;
        // SAFETY: point et rectangle locaux.
        unsafe {
            if let Ok(s) =
                p.GetCurrentPatternAs::<IUIAutomationScrollItemPattern>(UIA_ScrollItemPatternId)
            {
                let _ = s.ScrollIntoView();
                std::thread::sleep(Duration::from_millis(100));
            }
            let mut pt = POINT::default();
            if p.GetClickablePoint(&mut pt).is_ok_and(|b| b.as_bool()) {
                return Ok((pt.x, pt.y));
            }
            let r = p.CurrentBoundingRectangle()?;
            if r.right <= r.left || r.bottom <= r.top {
                bail!("« {} » n'est pas à l'écran", e.nom);
            }
            Ok(((r.left + r.right) / 2, (r.top + r.bottom) / 2))
        }
    }

    /// Remplit un champ sans clavier. Faux s'il ne le permet pas, ou s'il contient un travail à
    /// ne pas écraser (document : on écrit à la suite, au clavier).
    pub fn remplir(&self, e: &Element, texte: &str) -> Result<bool> {
        if e.genre == Genre::Document || texte.contains(['\n', '\r']) {
            return Ok(false);
        }
        // SAFETY: un motif absent donne une erreur.
        unsafe {
            let Ok(v) = self
                .poignee(e)?
                .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            else {
                return Ok(false);
            };
            if v.CurrentIsReadOnly().is_ok_and(|b| b.as_bool()) {
                bail!("ce champ est en lecture seule");
            }
            if v.SetValue(&BSTR::from(texte)).is_err() {
                return Ok(false);
            }
            std::thread::sleep(Duration::from_millis(60));
            // Certains champs web acceptent sans rien écrire.
            Ok(v.CurrentValue()
                .is_ok_and(|x| x.to_string().trim() == texte.trim()))
        }
    }

    pub fn donner_le_clavier(&self, e: &Element) -> Result<()> {
        // SAFETY: échoue si l'élément a disparu.
        unsafe { self.poignee(e)?.SetFocus()? };
        std::thread::sleep(Duration::from_millis(80));
        Ok(())
    }

    pub fn a_le_clavier(&self, e: &Element) -> bool {
        // SAFETY: lecture seule.
        self.poignee(e)
            .is_ok_and(|p| unsafe { p.CurrentHasKeyboardFocus().is_ok_and(|b| b.as_bool()) })
    }

    pub fn defiler(&self, e: &Element, bas: bool) -> Result<()> {
        // SAFETY: remontée bornée jusqu'à un élément qui défile.
        unsafe {
            let marche = self.auto.ControlViewWalker()?;
            let mut x = self.poignee(e)?.clone();
            for _ in 0..40 {
                if let Ok(s) =
                    x.GetCurrentPatternAs::<IUIAutomationScrollPattern>(UIA_ScrollPatternId)
                {
                    if s.CurrentVerticallyScrollable().is_ok_and(|b| b.as_bool()) {
                        let pas = if bas {
                            ScrollAmount_LargeIncrement
                        } else {
                            ScrollAmount_LargeDecrement
                        };
                        return s
                            .Scroll(ScrollAmount_NoAmount, pas)
                            .map_err(|_| anyhow!("déjà au bout"));
                    }
                }
                match marche.GetParentElement(&x) {
                    Ok(p) => x = p,
                    Err(_) => break,
                }
            }
        }
        bail!("cela ne défile pas : essaie la touche « page bas »")
    }
}
