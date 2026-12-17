//! Petits outils de géométrie (pixels physiques de l'écran).

use serde::{Deserialize, Serialize};

/// Point ou vecteur.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub const ZERO: Vec2 = Vec2 { x: 0.0, y: 0.0 };

    pub fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
    pub fn longueur(self) -> f32 {
        (self.x * self.x + self.y * self.y).sqrt()
    }
    pub fn distance(self, o: Vec2) -> f32 {
        (self - o).longueur()
    }
    /// Vecteur de longueur 1 (ou nul).
    pub fn unitaire(self) -> Vec2 {
        let l = self.longueur();
        if l < 1e-6 {
            Vec2::ZERO
        } else {
            self * (1.0 / l)
        }
    }
    /// Raccourci à `max` au plus.
    pub fn limite(self, max: f32) -> Vec2 {
        let l = self.longueur();
        if l > max {
            self * (max / l)
        } else {
            self
        }
    }
}

impl std::ops::Add for Vec2 {
    type Output = Vec2;
    fn add(self, o: Vec2) -> Vec2 {
        Vec2::new(self.x + o.x, self.y + o.y)
    }
}
impl std::ops::Sub for Vec2 {
    type Output = Vec2;
    fn sub(self, o: Vec2) -> Vec2 {
        Vec2::new(self.x - o.x, self.y - o.y)
    }
}
impl std::ops::Mul<f32> for Vec2 {
    type Output = Vec2;
    fn mul(self, k: f32) -> Vec2 {
        Vec2::new(self.x * k, self.y * k)
    }
}

/// Rectangle (coin haut-gauche, largeur, hauteur).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub l: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, l: f32, h: f32) -> Self {
        Self { x, y, l, h }
    }
    pub fn centre(&self) -> Vec2 {
        Vec2::new(self.x + self.l / 2.0, self.y + self.h / 2.0)
    }
    pub fn contient(&self, p: Vec2) -> bool {
        p.x >= self.x && p.x <= self.x + self.l && p.y >= self.y && p.y <= self.y + self.h
    }
    /// Ramène `p` à l'intérieur, avec une marge.
    pub fn borner(&self, p: Vec2, marge: f32) -> Vec2 {
        let mx = marge.min(self.l / 2.0);
        let my = marge.min(self.h / 2.0);
        Vec2::new(
            p.x.clamp(self.x + mx, self.x + self.l - mx),
            p.y.clamp(self.y + my, self.y + self.h - my),
        )
    }
    /// Point du rectangle le plus proche de `p`.
    pub fn point_proche(&self, p: Vec2) -> Vec2 {
        self.borner(p, 0.0)
    }
}
