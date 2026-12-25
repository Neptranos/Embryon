//! Humeur de la lumière : ce qui fait varier son apparence au fil du temps.
//!
//! L'apparence de départ (couleur, couronne, rayons) n'est qu'un point de repos.
//! Elle s'en écarte selon :
//! - **son humeur** (valence : de morose à joyeuse ; énergie : de calme à vive), lue
//!   dans ce qu'elle écrit et dans ce qu'elle dit penser après un coup d'œil ;
//! - **son effort** : quand elle réfléchit ou écrit longtemps, les rayons s'allongent
//!   et tournent plus vite ;
//! - **le moment** : chaude à l'aube et au crépuscule, plus froide et plus douce la
//!   nuit, claire en plein jour, un peu plus froide l'hiver.
//!
//! - **la météo** : soleil, pluie, neige, orage… déplacent son humeur de repos (et
//!   un peu la clarté ambiante), comme le temps qu'il fait joue sur le moral.
//!
//! Tout revient lentement vers le repos (une dizaine de minutes pour l'humeur).

/// Humeur et effort, de valeurs bornées.
#[derive(Debug, Clone, PartialEq)]
pub struct Humeur {
    /// De -1 (morose) à 1 (joyeuse).
    pub valence: f32,
    /// De 0 (calme) à 1 (vive) ; 0,5 au repos.
    pub energie: f32,
    /// De 0 à 1 : à quel point elle travaille en ce moment.
    pub effort: f32,
    /// Humeur de repos, vers laquelle elle revient (déplacée par la météo).
    pub repos: (f32, f32),
}

impl Default for Humeur {
    fn default() -> Self {
        Self {
            valence: 0.0,
            energie: 0.5,
            effort: 0.0,
            repos: (0.0, 0.5),
        }
    }
}

/// Le temps qu'il fait (Open-Meteo, champs « current »).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Meteo {
    /// Code météo OMM (0 = ciel clair, 61 = pluie, 71 = neige, 95 = orage…).
    pub code: u32,
    /// Température (°C).
    pub temperature: f32,
    /// Couverture nuageuse (%).
    #[serde(default)]
    pub nuages: f32,
    /// Vent (km/h).
    #[serde(default)]
    pub vent: f32,
    /// Fait-il jour ?
    #[serde(default = "vrai")]
    pub jour: bool,
}

fn vrai() -> bool {
    true
}

impl Meteo {
    /// Ce que ce temps fait à son humeur : (valence de repos, énergie de repos,
    /// clarté ambiante à ajouter). Des touches légères, bornées.
    pub fn ressenti(&self) -> (f32, f32, f32) {
        let (mut v, mut e, mut clarte): (f32, f32, f32) = match self.code {
            0 => (0.2, 0.6, 0.04),
            1 | 2 => (0.1, 0.55, 0.02),
            3 => (-0.05, 0.45, -0.03),
            45 | 48 => (-0.05, 0.4, -0.05),
            51..=57 => (-0.08, 0.42, -0.04),
            61..=67 | 80..=82 => (-0.12, 0.4, -0.05),
            71..=77 | 85 | 86 => (0.12, 0.55, 0.0),
            95..=99 => (-0.05, 0.8, -0.04),
            _ => (0.0, 0.5, 0.0),
        };
        if !self.jour {
            // La nuit, le soleil ne compte plus ; l'heure fait déjà le reste.
            clarte = clarte.min(0.0);
            v = v.min(0.1);
        }
        if (15.0..=25.0).contains(&self.temperature) {
            v += 0.05;
        } else if self.temperature < 0.0 {
            e -= 0.05;
        } else if self.temperature > 30.0 {
            e -= 0.1;
        }
        if self.vent > 40.0 {
            e += 0.1;
        }
        (v.clamp(-0.3, 0.3), e.clamp(0.3, 0.8), clarte)
    }
}

impl Humeur {
    /// Un ressenti : l'humeur s'en approche d'autant plus que `poids` (0 à 1) est fort.
    pub fn ressentir(&mut self, valence: f32, energie: f32, poids: f32) {
        let p = poids.clamp(0.0, 1.0);
        self.valence += (valence.clamp(-1.0, 1.0) - self.valence) * p;
        self.energie += (energie.clamp(0.0, 1.0) - self.energie) * p;
    }

    /// Avance le temps : l'effort monte quand elle travaille (une demi-minute pour
    /// le maximum) et retombe vite ; l'humeur revient au repos en ~10 minutes.
    pub fn avancer(&mut self, dt: f32, travaille: bool) {
        if travaille {
            self.effort = (self.effort + dt / 30.0).min(1.0);
        } else {
            self.effort = (self.effort - dt / 8.0).max(0.0);
        }
        let k = (dt / 300.0).min(1.0);
        self.valence += (self.repos.0 - self.valence) * k;
        self.energie += (self.repos.1 - self.energie) * k;
    }
}

/// Ambiance du moment : (chaleur, éclat) à ajouter, d'après l'heure (0-24) et le mois (1-12).
pub fn ambiance(heure: f32, mois: u32) -> (f32, f32) {
    let h = heure.rem_euclid(24.0);
    // Proximité de l'aube (7 h) et du crépuscule (19 h) : lumière chaude.
    let pres = |centre: f32| (1.0 - ((h - centre).abs() / 2.0)).max(0.0);
    let doree = pres(7.0).max(pres(19.0));
    // Nuit (22 h - 5 h) : froide et douce ; plein jour (11 h - 15 h) : claire.
    let nuit = if !(5.0..22.0).contains(&h) { 1.0 } else { 0.0 };
    let midi = (1.0 - ((h - 13.0).abs() / 3.0)).max(0.0);
    let hiver = match mois {
        12 | 1 | 2 => 1.0,
        11 | 3 => 0.5,
        _ => 0.0,
    };
    let chaleur = 0.3 * doree - 0.25 * nuit - 0.1 * hiver;
    let eclat = -0.12 * nuit + 0.05 * midi;
    (chaleur, eclat)
}

/// Ce que son propre texte dit de son humeur : (valence, énergie, confiance 0-1).
/// Lecture volontairement simple (mots, ponctuation, émojis), sans calcul du modèle.
pub fn lire_texte(texte: &str) -> (f32, f32, f32) {
    const JOIE: &[&str] = &[
        "super",
        "génial",
        "parfait",
        "bravo",
        "excellent",
        "content",
        "contente",
        "ravie",
        "heureuse",
        "plaisir",
        "merci",
        "chouette",
        "magnifique",
        "réussi",
        "fonctionne",
        "passionnant",
        "fascinant",
        "adore",
        "j'aime",
        "bonne nouvelle",
        "😊",
        "🙂",
        "😄",
        "🎉",
        "✨",
        "👍",
    ];
    const PEINE: &[&str] = &[
        "désolée",
        "désolé",
        "malheureusement",
        "erreur",
        "échec",
        "échoué",
        "impossible",
        "hélas",
        "triste",
        "dommage",
        "problème",
        "inquiète",
        "crains",
        "bloquée",
        "😕",
        "😢",
        "😞",
    ];
    let bas = texte.to_lowercase();
    let compte = |l: &[&str]| l.iter().filter(|m| bas.contains(*m)).count() as f32;
    let (j, p) = (compte(JOIE), compte(PEINE));
    let exclam = texte.matches('!').count() as f32;
    let questions = texte.matches('?').count() as f32;
    let mots = texte.split_whitespace().count().max(1) as f32;
    let valence = ((j - p) / 3.0).clamp(-1.0, 1.0);
    // Énergie : exclamations et questions (curiosité), rapportées à la longueur.
    let energie =
        (0.5 + (exclam * 0.6 + questions * 0.3) / (mots / 25.0).max(1.0) * 0.25).clamp(0.0, 1.0);
    let confiance = ((j + p + exclam + questions) / 4.0).min(1.0);
    (valence, energie, confiance)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_meteo_joue_sur_l_humeur() {
        let soleil = Meteo {
            code: 0,
            temperature: 20.0,
            nuages: 0.0,
            vent: 5.0,
            jour: true,
        };
        let pluie = Meteo {
            code: 63,
            temperature: 8.0,
            nuages: 100.0,
            vent: 20.0,
            jour: true,
        };
        let orage = Meteo {
            code: 95,
            temperature: 22.0,
            nuages: 100.0,
            vent: 50.0,
            jour: true,
        };
        let (vs, _, cs) = soleil.ressenti();
        let (vp, ep, cp) = pluie.ressenti();
        let (_, eo, _) = orage.ressenti();
        assert!(vs > 0.15 && cs > 0.0);
        assert!(vp < 0.0 && cp < 0.0 && ep < 0.5);
        assert!(eo > 0.7);
        // Sous le soleil, elle revient vers une humeur plus gaie.
        let mut h = Humeur {
            repos: (vs, 0.6),
            ..Humeur::default()
        };
        for _ in 0..(20 * 60 * 10) {
            h.avancer(0.1, false);
        }
        assert!((h.valence - vs).abs() < 0.02);
    }

    #[test]
    fn humeur_revient_au_repos() {
        let mut h = Humeur::default();
        h.ressentir(1.0, 1.0, 1.0);
        assert_eq!((h.valence, h.energie), (1.0, 1.0));
        for _ in 0..(20 * 60 * 10) {
            h.avancer(0.1, false);
        }
        assert!(
            h.valence.abs() < 0.05 && (h.energie - 0.5).abs() < 0.05,
            "{h:?}"
        );
    }

    #[test]
    fn effort_monte_et_retombe() {
        let mut h = Humeur::default();
        for _ in 0..300 {
            h.avancer(0.1, true);
        }
        assert!(h.effort > 0.95);
        for _ in 0..100 {
            h.avancer(0.1, false);
        }
        assert!(h.effort < 0.01);
    }

    #[test]
    fn ambiance_selon_l_heure() {
        let (aube, _) = ambiance(7.0, 6);
        let (midi_c, midi_e) = ambiance(13.0, 6);
        let (nuit_c, nuit_e) = ambiance(2.0, 6);
        assert!(aube > 0.25 && aube > midi_c && midi_c > nuit_c);
        assert!(midi_e > 0.0 && nuit_e < 0.0);
        // L'hiver est un peu plus froid.
        assert!(ambiance(13.0, 1).0 < midi_c);
    }

    #[test]
    fn lecture_du_texte() {
        let (v, e, c) = lire_texte("Génial, ça fonctionne ! Bravo 🎉");
        assert!(v > 0.5 && e > 0.6 && c > 0.5, "{v} {e} {c}");
        let (v, _, c) = lire_texte("Désolée, malheureusement la compilation a échoué.");
        assert!(v < -0.5 && c > 0.5);
        let (_, _, c) = lire_texte("Voici le fichier demandé.");
        assert!(c < 0.01);
    }
}
