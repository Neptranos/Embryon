//! La vraie souris et le vrai clavier, en dernier recours. Avant chaque geste, on vérifie que
//! c'est bien la bonne fenêtre qui le recevra, et que Jérémie n'est pas en train de s'en servir.

use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Accessibility::NotifyWinEvent;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, GetAncestor, GetCursorPos, GetForegroundWindow, GetWindow, GetWindowLongPtrW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, SetCursorPos, SetForegroundWindow,
    SetWindowPos, ShowWindowAsync, WindowFromPoint, EVENT_OBJECT_STATECHANGE, GA_ROOT,
    GA_ROOTOWNER, GWL_EXSTYLE, GW_HWNDPREV, HWND_BOTTOM, HWND_NOTOPMOST, HWND_TOPMOST,
    OBJID_WINDOW, SET_WINDOW_POS_FLAGS, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SW_RESTORE, SW_SHOWMINNOACTIVE, SW_SHOWNOACTIVATE, WS_EX_TOPMOST,
};

use super::fenetres::{classe, est_a_moi, pid, voilee};
use super::h;
use crate::fenetres::Fenetre;
use crate::mains::{Continuer, Reprise};

fn pause(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

/// La fenêtre, ou une de ses boîtes, a-t-elle le clavier ?
pub fn est_devant(f: &Fenetre) -> bool {
    // SAFETY: lecture seule.
    unsafe {
        let w = GetForegroundWindow();
        w == h(f.hwnd) || GetAncestor(w, GA_ROOTOWNER) == h(f.hwnd)
    }
}

/// Met une fenêtre devant et lui donne le clavier, si Windows le veut bien.
fn passer_devant(w: HWND) {
    // SAFETY: une fenêtre disparue est ignorée ; les fils d'entrée sont détachés aussitôt.
    unsafe {
        let _ = SetForegroundWindow(w);
        pause(60);
        if GetForegroundWindow() != w {
            // Windows réserve le premier plan au programme qui l'a : s'y joindre un instant.
            let moi = GetCurrentThreadId();
            let autre = GetWindowThreadProcessId(GetForegroundWindow(), None);
            let joint = autre != 0 && AttachThreadInput(moi, autre, true).as_bool();
            let _ = BringWindowToTop(w);
            let _ = SetForegroundWindow(w);
            if joint {
                let _ = AttachThreadInput(moi, autre, false);
            }
        }
    }
}

/// Met la fenêtre devant et lui donne le clavier.
pub fn devant(f: &Fenetre) -> Result<()> {
    let w = h(f.hwnd);
    // SAFETY: fenêtre de la liste.
    unsafe {
        if IsIconic(w).as_bool() {
            let _ = ShowWindowAsync(w, SW_RESTORE);
            pause(200);
        }
    }
    if est_devant(f) {
        return Ok(());
    }
    passer_devant(w);
    for _ in 0..10 {
        if est_devant(f) {
            return Ok(());
        }
        pause(50);
    }
    bail!(
        "Windows refuse de mettre {} devant : demande à Jérémie de cliquer dessus",
        f.programme
    )
}

/// Fait un geste d'accessibilité en laissant devant ce qui y était : certains boutons de Windows
/// font passer leur fenêtre au premier plan quand on les actionne.
pub fn sans_deranger<T>(f: &Fenetre, geste: impl FnOnce() -> Result<T>) -> Result<T> {
    // SAFETY: lecture seule.
    let avant = unsafe { GetForegroundWindow() };
    let cachee = !est_devant(f) && !avant.is_invalid();
    let r = geste();
    if cachee {
        pause(50);
        // SAFETY: lecture seule. Une boîte ouverte par le geste, elle, reste devant.
        if unsafe { GetForegroundWindow() } == h(f.hwnd) {
            passer_devant(avant);
        }
    }
    r
}

/// Une fenêtre rendue visible le temps d'une demande, sans lui donner le clavier, puis remise
/// comme elle était.
pub enum Montree {
    /// Elle était réduite : rouverte derrière toutes les autres.
    Reduite(HWND),
    /// Elle était entièrement couverte : passée au-dessus un instant. La fenêtre qui était juste
    /// devant elle dit où la remettre.
    Couverte(HWND, Option<HWND>),
}

/// La vraie fenêtre juste au-dessus. Ni une invisible, ni une « toujours devant » : se ranger
/// derrière l'une de celles-là rendrait la nôtre « toujours devant » aussi.
fn juste_devant(w: HWND) -> Option<HWND> {
    let mut x = w;
    // SAFETY: lecture seule, bornée.
    unsafe {
        for _ in 0..2000 {
            x = GetWindow(x, GW_HWNDPREV).ok()?;
            let style = GetWindowLongPtrW(x, GWL_EXSTYLE) as u32;
            if IsWindowVisible(x).as_bool() && style & WS_EX_TOPMOST.0 == 0 && !voilee(x) {
                return Some(x);
            }
        }
    }
    None
}

/// Chromium ne remarque pas un simple changement d'empilement : cet événement lui fait revoir ce
/// qui est couvert.
fn signaler(w: HWND) {
    pause(30);
    // SAFETY: simple avis donné aux programmes à l'écoute.
    unsafe { NotifyWinEvent(EVENT_OBJECT_STATECHANGE, w, OBJID_WINDOW.0, 0) };
}

const SANS_BOUGER: SET_WINDOW_POS_FLAGS =
    SET_WINDOW_POS_FLAGS(SWP_NOMOVE.0 | SWP_NOSIZE.0 | SWP_NOACTIVATE.0 | SWP_ASYNCWINDOWPOS.0);

impl Montree {
    pub fn montrer(f: &Fenetre) -> Self {
        let w = h(f.hwnd);
        // SAFETY: fenêtre de la liste ; une fenêtre disparue est ignorée.
        unsafe {
            if !f.reduite {
                let devant = juste_devant(w);
                let _ = SetWindowPos(w, Some(HWND_TOPMOST), 0, 0, 0, 0, SANS_BOUGER);
                signaler(w);
                return Self::Couverte(w, devant);
            }
            let _ = ShowWindowAsync(w, SW_SHOWNOACTIVATE);
            for _ in 0..20 {
                pause(20);
                if !IsIconic(w).as_bool() {
                    break;
                }
            }
            let _ = SetWindowPos(w, Some(HWND_BOTTOM), 0, 0, 0, 0, SANS_BOUGER);
        }
        Self::Reduite(w)
    }
}

impl Drop for Montree {
    fn drop(&mut self) {
        // SAFETY: comme à l'ouverture. Si elle a maintenant le clavier, elle reste devant.
        unsafe {
            let active = GetForegroundWindow();
            match *self {
                Self::Reduite(w) if active != w => {
                    let _ = ShowWindowAsync(w, SW_SHOWMINNOACTIVE);
                }
                Self::Couverte(w, devant) => {
                    let _ = SetWindowPos(w, Some(HWND_NOTOPMOST), 0, 0, 0, 0, SANS_BOUGER);
                    if let Some(devant) = devant.filter(|_| active != w) {
                        let _ = SetWindowPos(w, Some(devant), 0, 0, 0, 0, SANS_BOUGER);
                        signaler(w);
                    }
                }
                _ => {}
            }
        }
    }
}

/// Le point tombe-t-il bien dans cette fenêtre (ou un de ses menus), et pas sur Embryon ?
pub fn meme_fenetre(f: &Fenetre, x: i32, y: i32) -> Result<()> {
    // SAFETY: lecture seule.
    let racine: HWND = unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
    if est_a_moi(racine) {
        bail!("ce point est sur ta propre fenêtre : tu n'y cliques jamais");
    }
    if racine == h(f.hwnd) || (pid(racine) == f.pid && classe(racine) == "#32768") {
        return Ok(());
    }
    // SAFETY: lecture seule.
    if unsafe { GetAncestor(racine, GA_ROOTOWNER) } == h(f.hwnd) {
        return Ok(());
    }
    bail!("une autre fenêtre couvre cet endroit")
}

fn curseur() -> (i32, i32) {
    let mut p = POINT::default();
    // SAFETY: structure locale.
    let _ = unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

/// Attend que Jérémie ne se serve plus de la souris ni du clavier, 4 s au plus.
fn attendre_repos(c: &Continuer) -> Result<()> {
    let t0 = Instant::now();
    loop {
        if !c() {
            bail!("Jérémie t'a arrêtée : n'agis plus");
        }
        let mut i = LASTINPUTINFO {
            cbSize: size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        // SAFETY: structure initialisée avec sa taille.
        let calme = unsafe {
            !GetLastInputInfo(&mut i).as_bool() || GetTickCount().wrapping_sub(i.dwTime) > 500
        };
        if calme {
            return Ok(());
        }
        if t0.elapsed() > Duration::from_secs(4) {
            return Err(Reprise.into());
        }
        pause(50);
    }
}

fn envoyer(v: &[INPUT]) -> Result<()> {
    // SAFETY: structures complètes, taille exacte.
    let n = unsafe { SendInput(v, size_of::<INPUT>() as i32) };
    if n as usize != v.len() {
        bail!("Windows a refusé le geste (programme lancé en administrateur ?)");
    }
    Ok(())
}

fn souris(d: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dwFlags: d,
                ..Default::default()
            },
        },
    }
}

fn clavier(code: u16, unicode: u16, haut: bool) -> INPUT {
    let mut d = KEYBD_EVENT_FLAGS(0);
    if unicode != 0 {
        d |= KEYEVENTF_UNICODE;
    }
    // Flèches, début, fin, page, suppr : touches « étendues ».
    if (0x21..=0x28).contains(&code) || code == 0x2E {
        d |= KEYEVENTF_EXTENDEDKEY;
    }
    if haut {
        d |= KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(code),
                wScan: unicode,
                dwFlags: d,
                ..Default::default()
            },
        },
    }
}

/// Clique à la souris. Si Jérémie la bouge en route, elle s'arrête et la lui laisse.
pub fn cliquer(f: &Fenetre, x: i32, y: i32, double: bool, c: &Continuer) -> Result<()> {
    attendre_repos(c)?;
    let depart = curseur();
    let pas = 8;
    for i in 1..=pas {
        let p = (
            depart.0 + (x - depart.0) * i / pas,
            depart.1 + (y - depart.1) * i / pas,
        );
        // SAFETY: simple déplacement du curseur.
        unsafe { SetCursorPos(p.0, p.1) }.map_err(|e| anyhow!("souris : {}", e.message()))?;
        pause(12);
        let la = curseur();
        // Un point hors écran est ramené au bord : ce n'est pas Jérémie.
        if (la.0 - p.0).abs() > 3 || (la.1 - p.1).abs() > 3 {
            return Err(Reprise.into());
        }
    }
    if !c() {
        bail!("Jérémie t'a arrêtée : n'agis plus");
    }
    meme_fenetre(f, x, y)?;
    let clic = [souris(MOUSEEVENTF_LEFTDOWN), souris(MOUSEEVENTF_LEFTUP)];
    envoyer(&clic)?;
    if double {
        pause(60);
        meme_fenetre(f, x, y)?;
        envoyer(&clic)?;
    }
    pause(60);
    if curseur() == (x, y) {
        // SAFETY: remet la souris où Jérémie l'avait laissée.
        let _ = unsafe { SetCursorPos(depart.0, depart.1) };
    }
    Ok(())
}

/// Encore la bonne fenêtre, et Jérémie n'a touché à rien ?
fn verifier(f: &Fenetre, depart: (i32, i32), c: &Continuer) -> Result<()> {
    if !c() {
        bail!("Jérémie t'a arrêtée : n'agis plus");
    }
    // SAFETY: lecture seule. Embryon n'envoie jamais Échap pendant une frappe.
    let echap = unsafe { GetAsyncKeyState(i32::from(VK_ESCAPE.0)) } < 0;
    if echap || curseur() != depart || !est_devant(f) {
        return Err(Reprise.into());
    }
    Ok(())
}

/// Tape un texte à la suite de ce qui est écrit.
pub fn taper(f: &Fenetre, texte: &str, c: &Continuer) -> Result<()> {
    attendre_repos(c)?;
    let depart = curseur();
    verifier(f, depart, c)?;
    // Ctrl+Fin : ne rien écraser, même si tout était sélectionné.
    envoyer(&[
        clavier(0x11, 0, false),
        clavier(0x23, 0, false),
        clavier(0x23, 0, true),
        clavier(0x11, 0, true),
    ])?;
    let caracteres: Vec<char> = texte.replace("\r\n", "\n").chars().collect();
    for bout in caracteres.chunks(12) {
        verifier(f, depart, c)?;
        let mut v = Vec::new();
        for x in bout {
            if *x == '\n' {
                v.extend([clavier(0x0D, 0, false), clavier(0x0D, 0, true)]);
                continue;
            }
            for u in x.encode_utf16(&mut [0; 2]) {
                v.extend([clavier(0, *u, false), clavier(0, *u, true)]);
            }
        }
        envoyer(&v)?;
        pause(8);
    }
    Ok(())
}

/// Appuie sur des touches ensemble.
pub fn touches(f: &Fenetre, codes: &[u16], c: &Continuer) -> Result<()> {
    attendre_repos(c)?;
    verifier(f, curseur(), c)?;
    let bas = codes.iter().map(|k| clavier(*k, 0, false));
    let haut = codes.iter().rev().map(|k| clavier(*k, 0, true));
    envoyer(&bas.chain(haut).collect::<Vec<_>>())
}
