//! Mémoire vraiment occupée sur la carte graphique, tous programmes compris.
//!
//! Vulkan n'annonce que le budget donné à ce programme : ce que Windows pense pouvoir reprendre
//! aux autres y compte comme libre. Mesuré le 30/12 : 982 Mo annoncés, environ 700 réels.
//! Windows tient le vrai compte, celui du gestionnaire des tâches.

/// Octets de mémoire dédiée occupés sur la carte la plus chargée. `None` : pas de compteur.
#[cfg(not(windows))]
pub fn occupee() -> Option<usize> {
    None
}

/// Octets de mémoire dédiée occupés sur la carte la plus chargée. `None` : pas de compteur.
#[cfg(windows)]
pub fn occupee() -> Option<usize> {
    use windows::core::w;
    use windows::Win32::System::Performance::{
        PdhAddEnglishCounterW, PdhCloseQuery, PdhOpenQueryW, PDH_HCOUNTER, PDH_HQUERY,
    };

    /// Ferme la requête quoi qu'il arrive.
    struct Requete(PDH_HQUERY);
    impl Drop for Requete {
        fn drop(&mut self) {
            // SAFETY : requête ouverte par `PdhOpenQueryW`, fermée une seule fois.
            unsafe { PdhCloseQuery(self.0) };
        }
    }

    /// Ouvre le compteur. `None` : Windows ne l'a pas.
    fn ouvrir() -> Option<(Requete, PDH_HCOUNTER)> {
        // SAFETY : les pointeurs désignent des variables vivantes.
        unsafe {
            let mut q = PDH_HQUERY::default();
            if PdhOpenQueryW(None, 0, &mut q) != 0 {
                return None;
            }
            let q = Requete(q);
            let mut c = PDH_HCOUNTER::default();
            let nom = w!("\\GPU Adapter Memory(*)\\Dedicated Usage");
            (PdhAddEnglishCounterW(q.0, nom, 0, &mut c) == 0).then_some((q, c))
        }
    }

    thread_local! {
        /// Gardé ouvert : la place se regarde toutes les deux secondes, et l'ouvrir coûte bien
        /// plus que le lire.
        static COMPTEUR: std::cell::RefCell<Option<(Requete, PDH_HCOUNTER)>> =
            const { std::cell::RefCell::new(None) };
    }

    COMPTEUR.with_borrow_mut(|garde| {
        if garde.is_none() {
            *garde = ouvrir();
        }
        let lu = garde.as_ref().and_then(|(q, c)| lire(q.0, *c));
        if lu.is_none() {
            // Pilote redémarré, par exemple : rouvrir la prochaine fois.
            *garde = None;
        }
        lu
    })
}

/// Lit le compteur ouvert.
#[cfg(windows)]
fn lire(
    q: windows::Win32::System::Performance::PDH_HQUERY,
    c: windows::Win32::System::Performance::PDH_HCOUNTER,
) -> Option<usize> {
    use windows::Win32::System::Performance::{
        PdhCollectQueryData, PdhGetFormattedCounterArrayW, PDH_FMT_COUNTERVALUE_ITEM_W,
        PDH_FMT_LARGE, PDH_MORE_DATA,
    };

    // SAFETY : la requête et le compteur sont ouverts ; le tampon a la taille et l'alignement
    // demandés par Windows, et n'est lu que pour le nombre d'éléments rendu.
    unsafe {
        if PdhCollectQueryData(q) != 0 {
            return None;
        }
        let (mut octets, mut n) = (0u32, 0u32);
        if PdhGetFormattedCounterArrayW(c, PDH_FMT_LARGE, &mut octets, &mut n, None)
            != PDH_MORE_DATA
        {
            return None;
        }
        let taille = std::mem::size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
        // Les noms des cartes sont rangés après les éléments, dans le même tampon.
        let mut v = vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); octets as usize / taille + 1];
        let r = PdhGetFormattedCounterArrayW(
            c,
            PDH_FMT_LARGE,
            &mut octets,
            &mut n,
            Some(v.as_mut_ptr()),
        );
        if r != 0 {
            return None;
        }
        v.iter()
            .take(n as usize)
            .filter(|i| i.FmtValue.CStatus <= 1)
            .map(|i| i.FmtValue.Anonymous.largeValue.max(0) as usize)
            .max()
            .filter(|&o| o > 0)
    }
}

#[cfg(test)]
mod tests {
    /// Une machine sans carte (celle des contrôles) rend `None`, sans planter.
    #[test]
    fn la_mesure_ne_plante_pas() {
        let o = super::occupee();
        assert!(o.is_none_or(|o| o < 1 << 40), "{o:?}");
        println!("carte occupée : {o:?}");
    }
}
