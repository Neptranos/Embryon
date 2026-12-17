//! Hasard reproductible (xorshift) : les tests fixent la graine.

/// Générateur pseudo-aléatoire minimal.
#[derive(Debug, Clone)]
pub struct Hasard(u64);

impl Hasard {
    pub fn new(graine: u64) -> Self {
        Self(graine.max(1))
    }
    /// Graine tirée de l'horloge.
    pub fn depuis_horloge() -> Self {
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(42);
        Self::new(n ^ 0x9E37_79B9_7F4A_7C15)
    }
    pub fn suivant(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    /// Nombre dans [0, 1).
    pub fn reel(&mut self) -> f32 {
        (self.suivant() >> 40) as f32 / (1u64 << 24) as f32
    }
    /// Nombre dans [a, b).
    pub fn entre(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.reel()
    }
    /// Vrai avec la probabilité `p`.
    pub fn chance(&mut self, p: f32) -> bool {
        self.reel() < p
    }
}
