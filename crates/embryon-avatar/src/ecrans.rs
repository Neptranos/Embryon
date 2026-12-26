//! Plusieurs écrans : sur lequel vit la lumière.
//!
//! Elle habite un écran (le principal au départ) et y reste. Jérémie l'emmène ailleurs en la
//! faisant glisser, Embryon en le demandant. Pour montrer quelque chose sur un autre écran, elle
//! y va, puis rentre.

use crate::geometrie::{Rect, Vec2};

/// Un écran (pixels physiques du bureau entier).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Moniteur {
    /// L'écran entier.
    pub zone: Rect,
    /// Sans la barre des tâches.
    pub travail: Rect,
    /// Mise à l'échelle de Windows (1,0 = 100 %).
    pub echelle: f32,
    /// Écran principal de Windows.
    pub principal: bool,
}

/// L'écran où vit la lumière, retenu par un de ses points : il survit au débranchement d'un
/// autre écran, et l'on revient au principal si c'est lui qui disparaît.
#[derive(Debug, Clone, Copy, Default)]
pub struct Maison(Option<Vec2>);

impl Maison {
    /// Emménager sur l'écran qui contient ce point.
    pub fn emmenager(&mut self, p: Vec2) {
        self.0 = Some(p);
    }

    /// L'écran où être maintenant. `prise` : le curseur, si Jérémie la tient ; `cible` : ce
    /// qu'elle montre. `None` s'il n'y a aucun écran.
    pub fn choisir(
        &mut self,
        ecrans: &[Moniteur],
        prise: Option<Vec2>,
        cible: Option<Vec2>,
    ) -> Option<Moniteur> {
        let sur = |p: Option<Vec2>| p.and_then(|p| ecrans.iter().find(|m| m.zone.contient(p)));
        if let Some(m) = sur(prise) {
            self.0 = Some(m.zone.centre());
            return Some(*m);
        }
        sur(cible)
            .or_else(|| sur(self.0))
            .or_else(|| ecrans.iter().find(|m| m.principal))
            .or_else(|| ecrans.first())
            .copied()
    }
}

/// Range les écrans de gauche à droite : le premier porte le numéro 1, comme dans les captures.
pub fn ranger(ecrans: &mut [Moniteur]) {
    ecrans.sort_by(|a, b| {
        (a.zone.x, a.zone.y)
            .partial_cmp(&(b.zone.x, b.zone.y))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ecran(x: f32, principal: bool) -> Moniteur {
        let zone = Rect::new(x, 0.0, 1920.0, 1080.0);
        Moniteur {
            zone,
            travail: zone,
            echelle: 1.0,
            principal,
        }
    }

    #[test]
    fn elle_vit_ou_on_la_pose() {
        let mut v = vec![ecran(0.0, true), ecran(-1920.0, false)];
        ranger(&mut v);
        assert_eq!(v[0].zone.x, -1920.0);
        let gauche = Vec2::new(-500.0, 500.0);
        let droite = Vec2::new(500.0, 500.0);
        let mut m = Maison::default();
        let x = |r: Option<Moniteur>| r.unwrap().zone.x;
        // Au départ : l'écran principal.
        assert_eq!(x(m.choisir(&v, None, None)), 0.0);
        // Elle montre à gauche, puis rentre.
        assert_eq!(x(m.choisir(&v, None, Some(gauche))), -1920.0);
        assert_eq!(x(m.choisir(&v, None, None)), 0.0);
        // Glissée à gauche : elle y reste.
        assert_eq!(x(m.choisir(&v, Some(gauche), None)), -1920.0);
        assert_eq!(x(m.choisir(&v, None, None)), -1920.0);
        // Écran débranché : retour au principal ; rebranché : elle y revient.
        assert_eq!(x(m.choisir(&v[1..], None, None)), 0.0);
        assert_eq!(x(m.choisir(&v, None, None)), -1920.0);
        m.emmenager(droite);
        assert_eq!(x(m.choisir(&v, None, None)), 0.0);
        assert!(m.choisir(&[], None, None).is_none());
    }
}
