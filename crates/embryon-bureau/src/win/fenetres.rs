//! Liste des fenêtres, dans l'ordre où elles sont empilées.

use std::collections::HashMap;

use anyhow::Result;
use windows::core::{BOOL, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GetClassNameW, GetForegroundWindow, GetWindowLongPtrW,
    GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    GWL_EXSTYLE, WS_EX_TOOLWINDOW,
};

use super::h;
use crate::fenetres::{calculer_visibles, Fenetre};

unsafe extern "system" fn ajouter(w: HWND, l: LPARAM) -> BOOL {
    // SAFETY: `l` est l'adresse du vecteur de `toutes`, vivant pendant l'énumération.
    unsafe { (*(l.0 as *mut Vec<HWND>)).push(w) };
    true.into()
}

/// Fenêtres de premier niveau, de la plus en avant à la plus en arrière.
pub(super) fn toutes() -> Result<Vec<HWND>> {
    let mut v: Vec<HWND> = Vec::new();
    // SAFETY: le vecteur vit plus longtemps que l'énumération, qui est synchrone.
    unsafe { EnumWindows(Some(ajouter), LPARAM(&raw mut v as isize))? };
    Ok(v)
}

pub(super) fn classe(w: HWND) -> String {
    let mut b = [0u16; 256];
    // SAFETY: tampon local.
    let n = unsafe { GetClassNameW(w, &mut b) };
    String::from_utf16_lossy(&b[..n as usize])
}

pub(super) fn titre(w: HWND) -> String {
    let mut b = [0u16; 512];
    // SAFETY: tampon local. Pour une autre application, Windows lit une copie : pas de blocage.
    let n = unsafe { GetWindowTextW(w, &mut b) };
    String::from_utf16_lossy(&b[..n as usize])
}

pub(super) fn pid(w: HWND) -> u32 {
    let mut p = 0;
    // SAFETY: écrit dans une variable locale.
    unsafe { GetWindowThreadProcessId(w, Some(&mut p)) };
    p
}

/// Tous les processus : parent et nom du programme.
fn processus() -> HashMap<u32, (u32, String)> {
    let mut m = HashMap::new();
    // SAFETY: structure initialisée avec sa taille ; poignée fermée à la fin.
    unsafe {
        let Ok(s) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return m;
        };
        let mut e = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut suite = Process32FirstW(s, &mut e).is_ok();
        while suite {
            let n = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
            let nom = String::from_utf16_lossy(&e.szExeFile[..n]);
            m.insert(e.th32ProcessID, (e.th32ParentProcessID, nom));
            suite = Process32NextW(s, &mut e).is_ok();
        }
        let _ = CloseHandle(s);
    }
    m
}

/// Embryon, ou un programme qu'elle a lancé (les WebView2 de ses propres fenêtres compris) ?
fn a_moi(processus: &HashMap<u32, (u32, String)>, pid: u32) -> bool {
    let moi = std::process::id();
    let mut p = pid;
    // Un numéro de processus peut resservir : borne contre une boucle.
    for _ in 0..32 {
        if p == moi {
            return true;
        }
        match processus.get(&p) {
            Some((parent, _)) if *parent != 0 && *parent != p => p = *parent,
            _ => return false,
        }
    }
    false
}

/// Cette fenêtre est-elle à Embryon ?
pub(super) fn est_a_moi(w: HWND) -> bool {
    a_moi(&processus(), pid(w))
}

fn chemin(pid: u32) -> String {
    let mut b = [0u16; 1024];
    let mut n = b.len() as u32;
    // SAFETY: tampon local et sa taille ; poignée fermée ensuite.
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let r = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n);
        let _ = CloseHandle(p);
        if r.is_err() {
            return String::new();
        }
    }
    String::from_utf16_lossy(&b[..n as usize])
}

/// Application du Microsoft Store : sa fenêtre appartient à un cadre commun à toutes.
fn vrai_pid(w: HWND, cadre: u32) -> u32 {
    let mut enfants: Vec<HWND> = Vec::new();
    // SAFETY: comme `toutes`.
    let _ = unsafe { EnumChildWindows(Some(w), Some(ajouter), LPARAM(&raw mut enfants as isize)) };
    enfants
        .into_iter()
        .filter(|e| classe(*e) == "Windows.UI.Core.CoreWindow")
        .map(pid)
        .find(|p| *p != cadre)
        .unwrap_or(cadre)
}

fn zone(w: HWND) -> [i32; 4] {
    let mut r = RECT::default();
    // SAFETY: structure locale de la taille annoncée.
    unsafe {
        let taille = size_of::<RECT>() as u32;
        let sans_ombre =
            DwmGetWindowAttribute(w, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast(), taille);
        if sans_ombre.is_err() {
            let _ = GetWindowRect(w, &mut r);
        }
    }
    [r.left, r.top, r.right - r.left, r.bottom - r.top]
}

/// Suspendue ou sur un autre bureau virtuel : Windows la dit visible, mais ne l'affiche pas.
pub(super) fn voilee(w: HWND) -> bool {
    let mut v = 0u32;
    // SAFETY: entier local de la taille annoncée.
    let lu = unsafe { DwmGetWindowAttribute(w, DWMWA_CLOAKED, (&raw mut v).cast(), 4) };
    lu.is_ok() && v != 0
}

/// Voir [`crate::fenetres::lister`].
pub fn lister() -> Result<Vec<Fenetre>> {
    let processus = processus();
    // SAFETY: lecture seule.
    let active = unsafe { GetForegroundWindow() };
    let mut v = Vec::new();
    for w in toutes()? {
        // SAFETY: lecture seule de l'état d'une fenêtre ; une fenêtre disparue répond faux.
        let (visible, reduite, style) = unsafe {
            (
                IsWindowVisible(w).as_bool(),
                IsIconic(w).as_bool(),
                GetWindowLongPtrW(w, GWL_EXSTYLE) as u32,
            )
        };
        if !visible || voilee(w) {
            continue;
        }
        let (titre, classe) = (titre(w), classe(w));
        if titre.is_empty() || style & WS_EX_TOOLWINDOW.0 != 0 || classe == "Progman" {
            continue;
        }
        let mut p = pid(w);
        if classe == "ApplicationFrameWindow" {
            p = vrai_pid(w, p);
        }
        let chemin = chemin(p);
        let exe = chemin
            .rsplit('\\')
            .next()
            .filter(|x| !x.is_empty())
            .or(processus.get(&p).map(|(_, n)| n.as_str()))
            .unwrap_or("inconnu");
        let programme = match exe.to_lowercase().strip_suffix(".exe") {
            Some(n) => exe[..n.len()].to_owned(),
            None => exe.to_owned(),
        };
        v.push(Fenetre {
            hwnd: w.0 as isize,
            pid: p,
            programme,
            chemin,
            classe,
            titre,
            zone: zone(w),
            reduite,
            active: w == active,
            visible: 0,
            a_moi: a_moi(&processus, p),
        });
    }
    calculer_visibles(&mut v);
    Ok(v)
}

/// Menus ouverts et boîtes de dialogue d'une fenêtre : Windows en fait des fenêtres à part.
pub(super) fn satellites(f: &Fenetre) -> Vec<HWND> {
    use windows::Win32::UI::WindowsAndMessaging::{GetWindow, GW_OWNER};
    toutes()
        .unwrap_or_default()
        .into_iter()
        .filter(|w| w.0 as isize != f.hwnd && pid(*w) == f.pid)
        // SAFETY: lecture seule.
        .filter(|w| unsafe { IsWindowVisible(*w).as_bool() } && !voilee(*w))
        .filter(|w| {
            let proprietaire = unsafe { GetWindow(*w, GW_OWNER) };
            proprietaire.is_ok_and(|p| p == h(f.hwnd)) || classe(*w) == "#32768"
        })
        .collect()
}
