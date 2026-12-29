//! Lancer une application du menu Démarrer, et savoir quel dossier l'explorateur montre.

use std::path::PathBuf;

use anyhow::{Context, Result};
use windows::core::{Interface, PWSTR};
use windows::Win32::Storage::EnhancedStorage::PKEY_Link_TargetParsingPath;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, IShellItem2, IShellWindows,
    IWebBrowser2, SHGetKnownFolderItem, ShellWindows, KF_FLAG_DEFAULT, SIGDN, SIGDN_NORMALDISPLAY,
    SIGDN_PARENTRELATIVEPARSING,
};

use crate::fenetres::Fenetre;
use crate::mains::Installee;

/// Texte rendu par la coquille de Windows, puis libéré.
fn prendre(p: windows::core::Result<PWSTR>) -> String {
    let Ok(p) = p else {
        return String::new();
    };
    // SAFETY: chaîne terminée par zéro, allouée par Windows pour nous.
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

/// Toutes les applications du menu Démarrer, celles du Microsoft Store comprises.
pub fn installees() -> Result<Vec<Installee>> {
    let mut v = Vec::new();
    // SAFETY: énumération COM ordinaire.
    unsafe {
        let dossier: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)
            .context("liste des applications")?;
        let suite: IEnumShellItems = dossier.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let mut un = [None];
            let mut n = 0;
            if suite.Next(&mut un, Some(&mut n)).is_err() || n == 0 {
                break;
            }
            let Some(i) = un[0].take() else { break };
            let nom = |s: SIGDN| prendre(i.GetDisplayName(s));
            let cible = i
                .cast::<IShellItem2>()
                .map(|x| prendre(x.GetString(&PKEY_Link_TargetParsingPath)))
                .unwrap_or_default();
            v.push(Installee {
                nom: nom(SIGDN_NORMALDISPLAY),
                id: nom(SIGDN_PARENTRELATIVEPARSING),
                cible,
            });
        }
    }
    v.retain(|a| !a.nom.is_empty() && !a.id.is_empty());
    Ok(v)
}

/// Lance par l'explorateur, comme un clic dans le menu Démarrer : l'application n'est pas
/// l'enfant d'Embryon, et ne compte donc pas parmi ses propres fenêtres.
pub fn lancer(a: &Installee) -> Result<()> {
    let windir = std::env::var_os("SystemRoot").map_or_else(|| "C:\\Windows".into(), PathBuf::from);
    std::process::Command::new(windir.join("explorer.exe"))
        .arg(format!("shell:AppsFolder\\{}", a.id))
        .spawn()
        .with_context(|| format!("lancer {}", a.nom))?;
    Ok(())
}

/// Dossier montré par une fenêtre de l'explorateur. Avec plusieurs onglets, celui qui touche à
/// Embryon l'emporte, pour que les barrières jugent le pire. Vide pour « Accueil ».
pub fn dossier(f: &Fenetre) -> Option<PathBuf> {
    if !f.programme.eq_ignore_ascii_case("explorer") {
        return None;
    }
    let mut dossiers = Vec::new();
    // SAFETY: énumération COM ordinaire.
    unsafe {
        let v: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL).ok()?;
        for i in 0..v.Count().ok()? {
            let Ok(b) = v
                .Item(&VARIANT::from(i))
                .and_then(|d| d.cast::<IWebBrowser2>())
            else {
                continue;
            };
            if b.HWND().is_ok_and(|w| w.0 == f.hwnd) {
                dossiers.push(PathBuf::from(chemin(&b.LocationURL().ok()?.to_string())));
            }
        }
    }
    let pire = dossiers
        .iter()
        .position(|d| crate::garde::nomme_embryon(&d.to_string_lossy()));
    let i = pire.unwrap_or(0);
    (i < dossiers.len()).then(|| dossiers.swap_remove(i))
}

/// « file:///L:/Mes%20photos » → « L:\Mes photos ».
fn chemin(url: &str) -> String {
    let u = url
        .strip_prefix("file:///")
        .or(url.strip_prefix("file:"))
        .unwrap_or(url);
    let b = u.as_bytes();
    let mut v = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let code = (b[i] == b'%')
            .then(|| {
                u.get(i + 1..i + 3)
                    .and_then(|x| u8::from_str_radix(x, 16).ok())
            })
            .flatten();
        v.push(match code {
            Some(c) => {
                i += 3;
                c
            }
            None => {
                i += 1;
                if b[i - 1] == b'/' {
                    b'\\'
                } else {
                    b[i - 1]
                }
            }
        });
    }
    String::from_utf8_lossy(&v).into_owned()
}

#[cfg(test)]
mod tests {
    #[test]
    fn adresses_de_dossiers() {
        assert_eq!(
            super::chemin("file:///L:/Mes%20photos/%C3%A9t%C3%A9"),
            "L:\\Mes photos\\été"
        );
        assert_eq!(super::chemin(""), "");
    }
}
