//! Point chaud, puissance et fréquence de la carte AMD, lus par le pilote lui-même (ADL, `atiadlxx.dll`).
//!
//! Windows n'offre pas cette température ailleurs. La bibliothèque est prise dans le dossier
//! système, où le pilote l'installe : rien n'est livré avec Embryon.
//! Référence : <https://gpuopen-librariesandsdks.github.io/adl/>.

/// Ce que la carte dit d'elle-même. Un capteur absent reste vide.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mesure {
    /// Degrés.
    pub point_chaud: Option<i32>,
    /// Watts de la puce.
    pub watts: Option<i32>,
    /// MHz.
    pub frequence: Option<i32>,
    /// Ventilateurs, en pour cent.
    pub ventilateurs: Option<i32>,
}

/// Lecteur du point chaud, à garder ouvert. Il reste sur le fil qui l'a ouvert.
#[cfg(not(windows))]
pub struct PointChaud;

#[cfg(not(windows))]
impl PointChaud {
    /// Hors de Windows, rien à lire.
    pub fn ouvrir() -> Option<Self> {
        None
    }

    /// Degrés du point chaud.
    pub fn lire(&self) -> Option<i32> {
        None
    }

    /// Les autres capteurs utiles, d'un coup.
    pub fn mesurer(&self) -> Mesure {
        Mesure::default()
    }
}

#[cfg(windows)]
pub use windows_adl::PointChaud;

#[cfg(windows)]
mod windows_adl {
    use std::ffi::c_void;

    use windows::core::{s, w, PCSTR};
    use windows::Win32::Foundation::{FreeLibrary, HMODULE};
    use windows::Win32::System::LibraryLoader::{
        GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
    };

    /// `PMLOG_TEMPERATURE_HOTSPOT` dans `adl_defines.h`.
    const CAPTEUR: usize = 27;
    /// `PMLOG_ASIC_POWER`, `PMLOG_CLK_GFXCLK` et `PMLOG_FAN_PERCENTAGE`, au même endroit.
    const WATTS: usize = 23;
    const FREQUENCE: usize = 1;
    const VENTILATEURS: usize = 15;
    /// Au-delà, ce n'est pas une température.
    const PLAUSIBLE: std::ops::RangeInclusive<i32> = 1..=130;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Valeur {
        lisible: i32,
        valeur: i32,
    }

    /// `ADLPMLogDataOutput`.
    #[repr(C)]
    struct Releve {
        taille: i32,
        capteurs: [Valeur; 256],
    }

    type Contexte = *mut c_void;
    type Allouer = unsafe extern "system" fn(i32) -> *mut c_void;
    type Creer = unsafe extern "system" fn(Allouer, i32, *mut Contexte) -> i32;
    type Detruire = unsafe extern "system" fn(Contexte) -> i32;
    type Compter = unsafe extern "system" fn(Contexte, *mut i32) -> i32;
    type Relever = unsafe extern "system" fn(Contexte, i32, *mut Releve) -> i32;

    extern "C" {
        fn malloc(octets: usize) -> *mut c_void;
    }

    /// ADL demande qu'on lui fournisse sa mémoire.
    unsafe extern "system" fn allouer(octets: i32) -> *mut c_void {
        malloc(octets.max(0) as usize)
    }

    /// La bibliothèque chargée, rendue à la fin.
    struct Dll(HMODULE);

    impl Drop for Dll {
        fn drop(&mut self) {
            // SAFETY : chargée par `LoadLibraryExW`, rendue une seule fois, après son contexte.
            let _ = unsafe { FreeLibrary(self.0) };
        }
    }

    /// Lecteur du point chaud, à garder ouvert. Il reste sur le fil qui l'a ouvert.
    pub struct PointChaud {
        contexte: Contexte,
        carte: i32,
        relever: Relever,
        detruire: Detruire,
        // Après le contexte : les champs sont rendus dans l'ordre, une fois `drop` passé.
        _dll: Dll,
    }

    impl PointChaud {
        /// Trouve la première carte qui donne son point chaud. `None` : pas de carte AMD, ou
        /// pilote qui ne le donne pas.
        pub fn ouvrir() -> Option<Self> {
            // SAFETY : signatures de `adl_sdk.h` ; en 64 bits, une seule convention d'appel.
            // Les pointeurs désignent des variables vivantes pendant l'appel.
            unsafe {
                let dll = LoadLibraryExW(w!("atiadlxx.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32);
                let dll = Dll(dll.ok()?);
                let f = |nom: PCSTR| GetProcAddress(dll.0, nom);
                let creer: Creer = std::mem::transmute(f(s!("ADL2_Main_Control_Create"))?);
                let detruire: Detruire = std::mem::transmute(f(s!("ADL2_Main_Control_Destroy"))?);
                let compter: Compter =
                    std::mem::transmute(f(s!("ADL2_Adapter_NumberOfAdapters_Get"))?);
                let relever: Relever = std::mem::transmute(f(s!("ADL2_New_QueryPMLogData_Get"))?);
                let mut contexte: Contexte = std::ptr::null_mut();
                if creer(allouer, 1, &mut contexte) != 0 {
                    return None;
                }
                let mut p = PointChaud {
                    contexte,
                    carte: 0,
                    relever,
                    detruire,
                    _dll: dll,
                };
                let mut n = 0;
                if compter(contexte, &mut n) != 0 {
                    return None;
                }
                p.carte = (0..n).find(|&i| p.de(i).is_some())?;
                Some(p)
            }
        }

        /// Degrés du point chaud.
        pub fn lire(&self) -> Option<i32> {
            self.de(self.carte)
        }

        /// Les autres capteurs utiles, d'un coup.
        pub fn mesurer(&self) -> super::Mesure {
            let Some(r) = self.relever(self.carte) else {
                return super::Mesure::default();
            };
            let lu = |capteur: usize, plausible: std::ops::RangeInclusive<i32>| {
                let c = r.capteurs[capteur];
                (c.lisible != 0 && plausible.contains(&c.valeur)).then_some(c.valeur)
            };
            super::Mesure {
                point_chaud: lu(CAPTEUR, PLAUSIBLE),
                watts: lu(WATTS, 0..=1_000),
                frequence: lu(FREQUENCE, 0..=5_000),
                ventilateurs: lu(VENTILATEURS, 0..=100),
            }
        }

        fn de(&self, carte: i32) -> Option<i32> {
            let c = self.relever(carte)?.capteurs[CAPTEUR];
            (c.lisible != 0 && PLAUSIBLE.contains(&c.valeur)).then_some(c.valeur)
        }

        fn relever(&self, carte: i32) -> Option<Releve> {
            let mut r = Releve {
                taille: std::mem::size_of::<Releve>() as i32,
                capteurs: [Valeur {
                    lisible: 0,
                    valeur: 0,
                }; 256],
            };
            // SAFETY : contexte ouvert par `ouvrir` ; `r` a la forme de `ADLPMLogDataOutput`.
            let ok = unsafe { (self.relever)(self.contexte, carte, &mut r) } == 0;
            ok.then_some(r)
        }
    }

    impl Drop for PointChaud {
        fn drop(&mut self) {
            // SAFETY : contexte ouvert par `ouvrir`, fermé une seule fois.
            unsafe { (self.detruire)(self.contexte) };
        }
    }
}

/// Point chaud à cet instant, pour une lecture isolée.
pub fn point_chaud() -> Option<i32> {
    PointChaud::ouvrir()?.lire()
}

#[cfg(test)]
mod tests {
    /// Une machine sans carte AMD (celle des contrôles) rend `None`, sans planter.
    #[test]
    fn la_lecture_ne_plante_pas() {
        let t = super::point_chaud();
        assert!(t.is_none_or(|t| (1..=130).contains(&t)), "{t:?}");
        println!("point chaud : {t:?}");
    }
}
