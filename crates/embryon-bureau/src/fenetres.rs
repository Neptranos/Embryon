//! Les fenêtres ouvertes, même cachées derrière une autre ou réduites.

use serde::Serialize;

use crate::texte::ressemblance;

/// Une fenêtre ouverte. La liste va de la plus en avant à la plus en arrière.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Fenetre {
    /// Identifiant Windows (HWND).
    pub hwnd: isize,
    /// Processus.
    pub pid: u32,
    /// Programme, sans « .exe ».
    pub programme: String,
    /// Chemin complet du programme (vide si Windows le refuse : programme administrateur).
    pub chemin: String,
    /// Classe de la fenêtre.
    pub classe: String,
    /// Titre.
    pub titre: String,
    /// Place sur le bureau : x, y, largeur, hauteur (pixels physiques).
    pub zone: [i32; 4],
    /// Réduite dans la barre des tâches.
    pub reduite: bool,
    /// Au premier plan, avec le clavier.
    pub active: bool,
    /// Part visible, de 0 (entièrement cachée) à 100.
    pub visible: u8,
    /// Fenêtre d'Embryon, ou d'un programme qu'elle a lancé (WebView2 compris).
    pub a_moi: bool,
}

/// Toutes les fenêtres ouvertes, de la plus en avant à la plus en arrière. Celles d'Embryon y
/// sont, marquées `a_moi`.
#[cfg(windows)]
pub fn lister() -> anyhow::Result<Vec<Fenetre>> {
    crate::win::fenetres::lister()
}

/// Toutes les fenêtres ouvertes (Windows seulement).
#[cfg(not(windows))]
pub fn lister() -> anyhow::Result<Vec<Fenetre>> {
    anyhow::bail!("les fenêtres ne se lisent que sous Windows")
}

/// Remplit `visible` d'après ce qui passe devant (grille de 10 × 10 points).
pub fn calculer_visibles(f: &mut [Fenetre]) {
    for i in 0..f.len() {
        let (devant, reste) = f.split_at_mut(i);
        let moi = &mut reste[0];
        if moi.reduite || moi.zone[2] <= 0 || moi.zone[3] <= 0 {
            moi.visible = 0;
            continue;
        }
        let z = moi.zone;
        let vus = (0..100)
            .filter(|k| {
                let x = z[0] + z[2] * (2 * (k % 10) + 1) / 20;
                let y = z[1] + z[3] * (2 * (k / 10) + 1) / 20;
                !devant.iter().any(|d| {
                    let d = (d.reduite, d.zone);
                    !d.0 && x >= d.1[0] && y >= d.1[1] && x < d.1[0] + d.1[2] && y < d.1[1] + d.1[3]
                })
            })
            .count();
        moi.visible = vus as u8;
    }
}

/// La fenêtre que Jérémie désigne : nom d'application ou mots du titre ; vide = celle de
/// devant, Embryon mise à part.
pub fn choisir<'a>(fenetres: &'a [Fenetre], demande: &str) -> Option<&'a Fenetre> {
    let mut autres = fenetres.iter().filter(|f| !f.a_moi);
    if demande.trim().is_empty() {
        return autres.find(|f| !f.reduite);
    }
    let note = |f: &Fenetre| {
        let p = ressemblance(demande, &f.programme);
        // À égalité, le nom du programme l'emporte sur un mot du titre.
        (u16::from(p) * 2 + u16::from(p > 0)).max(u16::from(ressemblance(demande, &f.titre)) * 2)
    };
    // `max_by_key` garde la dernière à égalité : on veut la plus en avant.
    fenetres
        .iter()
        .rev()
        .filter(|f| !f.a_moi && note(f) > 0)
        .max_by_key(|f| note(f))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(programme: &str, titre: &str, zone: [i32; 4]) -> Fenetre {
        Fenetre {
            programme: programme.into(),
            titre: titre.into(),
            zone,
            a_moi: programme == "embryon-fenetre",
            ..Default::default()
        }
    }

    #[test]
    fn trouve_claude_cachee_derriere_embryon() {
        let mut v = vec![
            f("embryon-fenetre", "Embryon", [0, 0, 1000, 800]),
            f("claude", "Claude", [100, 100, 600, 400]),
            f("brave", "Claude AI - Brave", [500, 0, 1000, 800]),
            f("TIDAL", "Nina Simone", [0, 0, 100, 100]),
        ];
        v[3].reduite = true;
        calculer_visibles(&mut v);
        assert_eq!([v[0].visible, v[1].visible, v[2].visible], [100, 0, 50]);
        assert_eq!(v[3].visible, 0);
        assert_eq!(choisir(&v, "Claude").unwrap().programme, "claude");
        assert_eq!(choisir(&v, "taïdal").unwrap().programme, "TIDAL");
        assert_eq!(choisir(&v, "").unwrap().programme, "claude");
        assert!(choisir(&v, "Embryon").is_none());
        assert!(choisir(&v, "photoshop").is_none());
    }
}
