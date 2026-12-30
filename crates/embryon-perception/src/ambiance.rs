//! Écoute de ce qui l'entoure (voulue par Jérémie le 29/12 : « elle est curieuse, s'il y a un
//! bruit bizarre pour elle… elle voudra peut-être le connaître »).
//!
//! Tout ce qui est ici est du calcul pur, sans micro ni modèle, pour être essayé partout :
//! - [`Fond`] apprend le fond sonore permanent de la pièce (ventilateur, respiration légère)
//!   et sert de référence : seul ce qui en sort est remarqué ;
//! - [`Detecteur`] découpe les sons qui sortent du fond, avec un peu d'avant ;
//! - [`empreinte`] résume un son en quelques nombres (bandes de fréquences, leur évolution,
//!   durée) : de quoi le reconnaître plus tard, sans garder l'audio ;
//! - [`Repertoire`] retient les sons entendus (empreinte, nom donné par Jérémie, nombre de
//!   fois) et dit si un son est nouveau, rare ou habituel ;
//! - [`Voix`] compte les voix différentes entendues ces dernières minutes, sans savoir qui
//!   elles sont (sauf celle de Jérémie, déjà connue de l'empreinte vocale).
//!
//! Aucun échantillon n'est gardé au-delà de l'analyse d'un son.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

/// Fréquence des échantillons attendus.
pub const FREQUENCE: usize = 16_000;
/// Taille d'une trame d'analyse (100 ms).
pub const TRAME: usize = FREQUENCE / 10;

/// Niveau d'une trame en dB (pleine échelle) ; -100 pour le silence numérique.
pub fn niveau_db(t: &[f32]) -> f32 {
    if t.is_empty() {
        return -100.0;
    }
    let e = t.iter().map(|x| x * x).sum::<f32>() / t.len() as f32;
    if e <= 1e-10 {
        -100.0
    } else {
        10.0 * e.log10()
    }
}

/// Fond sonore permanent, appris en continu. Il monte lentement et descend vite : un son
/// passager ne l'élève presque pas, une pièce qui se calme est suivie aussitôt.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Fond {
    /// Niveau du fond (dB).
    pub niveau: f32,
    /// Trames vues (le fond est sûr après quelques secondes).
    pub trames: u64,
}

impl Default for Fond {
    fn default() -> Self {
        Self {
            niveau: -60.0,
            trames: 0,
        }
    }
}

impl Fond {
    /// Prend en compte une trame (dB).
    pub fn suivre(&mut self, db: f32) {
        if db <= -99.0 {
            return;
        }
        if self.trames == 0 {
            self.niveau = db;
        } else if db < self.niveau {
            self.niveau += 0.3 * (db - self.niveau);
        } else {
            // ~1 min pour s'habituer à un nouveau bruit permanent (10 trames par seconde).
            self.niveau += 0.004 * (db - self.niveau);
        }
        self.trames += 1;
    }

    /// Le fond est connu (au moins 3 s d'écoute).
    pub fn pret(&self) -> bool {
        self.trames >= 30
    }
}

/// Un son sorti du fond.
#[derive(Debug, Clone)]
pub struct Segment {
    /// Échantillons (avec 300 ms d'avant).
    pub echantillons: Vec<f32>,
    /// Plus fort niveau atteint au-dessus du fond (dB).
    pub saillance: f32,
    /// Durée du son lui-même (s).
    pub duree: f32,
    /// Coupé à la durée maximale : son durable (musique, aspirateur, conversation).
    pub durable: bool,
}

/// Découpe les sons qui sortent du fond.
pub struct Detecteur {
    pub fond: Fond,
    avant: VecDeque<Vec<f32>>,
    en_cours: Option<(Vec<f32>, f32, usize, usize)>,
    reste: Vec<f32>,
}

/// Au-dessus du fond pour commencer un son (dB).
const DEBUT_DB: f32 = 10.0;
/// En dessous pour le finir (dB).
const FIN_DB: f32 = 5.0;
/// Trames calmes qui finissent un son.
const FIN_TRAMES: usize = 4;
/// Trames gardées avant le début.
const AVANT_TRAMES: usize = 3;
/// Durée maximale d'un son (trames) : au-delà il est coupé et marqué durable.
const MAX_TRAMES: usize = 40;

impl Default for Detecteur {
    fn default() -> Self {
        Self::new(Fond::default())
    }
}

impl Detecteur {
    pub fn new(fond: Fond) -> Self {
        Self {
            fond,
            avant: VecDeque::new(),
            en_cours: None,
            reste: Vec::new(),
        }
    }

    /// Reçoit des échantillons (16 kHz mono) et rend les sons terminés.
    pub fn nourrir(&mut self, echantillons: &[f32]) -> Vec<Segment> {
        self.reste.extend_from_slice(echantillons);
        let mut sortis = Vec::new();
        while self.reste.len() >= TRAME {
            let t: Vec<f32> = self.reste.drain(..TRAME).collect();
            if let Some(s) = self.trame(t) {
                sortis.push(s);
            }
        }
        sortis
    }

    fn trame(&mut self, t: Vec<f32>) -> Option<Segment> {
        let db = niveau_db(&t);
        let ecart = db - self.fond.niveau;
        match self.en_cours.as_mut() {
            None => {
                if self.fond.pret() && ecart >= DEBUT_DB {
                    let mut e: Vec<f32> = self.avant.drain(..).flatten().collect();
                    e.extend_from_slice(&t);
                    self.en_cours = Some((e, ecart, 1, 0));
                } else {
                    self.fond.suivre(db);
                    self.avant.push_back(t);
                    if self.avant.len() > AVANT_TRAMES {
                        self.avant.pop_front();
                    }
                }
                None
            }
            Some((e, saillance, n, calmes)) => {
                e.extend_from_slice(&t);
                *n += 1;
                *saillance = saillance.max(ecart);
                *calmes = if ecart < FIN_DB { *calmes + 1 } else { 0 };
                let durable = *n >= MAX_TRAMES;
                if *calmes >= FIN_TRAMES || durable {
                    let (e, saillance, n, calmes) = self.en_cours.take().expect("en cours");
                    // Un son durable apprend aussi le fond, lentement : s'il ne s'arrête
                    // jamais, il finit par en faire partie.
                    if durable {
                        self.fond.suivre(db);
                    }
                    return Some(Segment {
                        echantillons: e,
                        saillance,
                        duree: (n - calmes) as f32 / 10.0,
                        durable,
                    });
                }
                None
            }
        }
    }
}

/// Bandes de l'empreinte.
pub const BANDES: usize = 24;
/// Coefficients cepstraux gardés (le 0, le volume, est écarté ; le 1, la pente générale
/// du spectre que presque tous les sons partagent, aussi).
const CEPSTRES: std::ops::Range<usize> = 2..14;

/// Empreinte d'un son : sa « couleur » (coefficients cepstraux sur une échelle proche de
/// l'oreille, comme pour la parole), en moyenne et en variation dans le temps. Normalisée :
/// le même son plus fort ou plus faible garde la même empreinte. Le 29/12, une première
/// version (niveaux de bande bruts) rendait presque tous les sons semblables.
pub fn empreinte(echantillons: &[f32], _duree: f32) -> Vec<f32> {
    use realfft::RealFftPlanner;
    const N: usize = 512;
    let mut planner = RealFftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(N);
    let mut entree = fft.make_input_vec();
    let mut sortie = fft.make_output_vec();
    // Limites des bandes : espacées en échelle « mel » de 50 Hz à 8 kHz.
    let mel = |f: f32| 2595.0 * (1.0 + f / 700.0).log10();
    let hz = |m: f32| 700.0 * (10f32.powf(m / 2595.0) - 1.0);
    let (m0, m1) = (mel(50.0), mel(7900.0));
    let bornes: Vec<usize> = (0..=BANDES)
        .map(|i| {
            let f = hz(m0 + (m1 - m0) * i as f32 / BANDES as f32);
            ((f / FREQUENCE as f32 * N as f32) as usize).clamp(1, N / 2)
        })
        .collect();
    let nc = CEPSTRES.len();
    let mut trames: Vec<Vec<f32>> = Vec::new();
    let mut i = 0;
    // Seules les trames qui portent le son comptent (pas le silence autour).
    let seuil = niveau_db(echantillons) - 15.0;
    while i + N <= echantillons.len() {
        if niveau_db(&echantillons[i..i + N]) >= seuil {
            for (k, x) in entree.iter_mut().enumerate() {
                // Fenêtre de Hann.
                let w = 0.5 - 0.5 * (2.0 * std::f32::consts::PI * k as f32 / N as f32).cos();
                *x = echantillons[i + k] * w;
            }
            if fft.process(&mut entree, &mut sortie).is_ok() {
                let mut b = [0f32; BANDES];
                for (j, v) in b.iter_mut().enumerate() {
                    let (a, z) = (bornes[j], bornes[j + 1].max(bornes[j] + 1));
                    let e: f32 = sortie[a..z].iter().map(|c| c.norm_sqr()).sum::<f32>();
                    *v = (e / (z - a) as f32 + 1e-9).ln();
                }
                let c: Vec<f32> = CEPSTRES
                    .map(|k| {
                        b.iter()
                            .enumerate()
                            .map(|(j, x)| {
                                x * (std::f32::consts::PI * k as f32 * (j as f32 + 0.5)
                                    / BANDES as f32)
                                    .cos()
                            })
                            .sum::<f32>()
                    })
                    .collect();
                trames.push(c);
            }
        }
        i += N / 2;
    }
    let mut v = vec![0f32; 2 * nc];
    if trames.is_empty() {
        return v;
    }
    let n = trames.len() as f32;
    for k in 0..nc {
        let m = trames.iter().map(|t| t[k]).sum::<f32>() / n;
        let var = trames.iter().map(|t| (t[k] - m).powi(2)).sum::<f32>() / n;
        v[k] = m;
        v[nc + k] = var.sqrt();
    }
    normaliser(&mut v);
    v
}

/// Ce que le modèle de sons pense d'un son : catégories et probabilités (les plus sûres).
pub type Profil = Vec<(String, f32)>;

/// Ressemblance de deux profils (cosinus sur la racine des probabilités) ; `None` si l'un
/// est vide (modèle absent).
pub fn ressemblance_profils(a: &Profil, b: &Profil) -> Option<f32> {
    if a.is_empty() || b.is_empty() {
        return None;
    }
    let na: f32 = a.iter().map(|(_, p)| p).sum();
    let nb: f32 = b.iter().map(|(_, p)| p).sum();
    let p: f32 = a
        .iter()
        .filter_map(|(n, x)| b.iter().find(|(m, _)| m == n).map(|(_, y)| (x * y).sqrt()))
        .sum();
    Some(p / (na * nb).sqrt().max(1e-9))
}

fn normaliser(v: &mut [f32]) {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if n > 1e-9 {
        for x in v {
            *x /= n;
        }
    }
}

/// Cosinus entre deux vecteurs (0 si l'un est vide ou de taille différente).
pub fn cosinus(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let p: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let na = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let nb = b.iter().map(|x| x * x).sum::<f32>().sqrt();
    if na < 1e-9 || nb < 1e-9 {
        0.0
    } else {
        p / (na * nb)
    }
}

/// Un son qu'elle a déjà entendu.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SonConnu {
    pub id: u32,
    /// Nom donné par Jérémie (« mon chat qui gratte la porte »).
    #[serde(default)]
    pub nom: Option<String>,
    /// Meilleure catégorie du modèle de sons, s'il en a une sûre.
    #[serde(default)]
    pub categorie: Option<String>,
    pub empreinte: Vec<f32>,
    /// Ce que le modèle de sons en pensait (sert à ne pas confondre deux sons).
    #[serde(default)]
    pub profil: Profil,
    pub fois: u32,
    /// Première et dernière fois (« AAAA-MM-JJ HH:MM »).
    pub premier: String,
    pub dernier: String,
}

/// Ce qu'un son est pour elle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Familiarite {
    /// Jamais entendu.
    Nouveau,
    /// Entendu une ou deux fois.
    Rare,
    /// Elle s'y est habituée : elle ne le remarque plus, sauf s'il est très fort.
    Habituel,
}

/// Sons retenus, gardés dans le coffre (clé `habitudes_sons`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Repertoire {
    pub sons: Vec<SonConnu>,
    #[serde(default)]
    pub suivant: u32,
}

/// Ressemblance à partir de laquelle deux empreintes sont le même son.
pub const MEME_SON: f32 = 0.9;
/// Et celle de leurs profils, quand le modèle de sons est là.
pub const MEME_PROFIL: f32 = 0.6;
/// Fois à partir desquelles un son est habituel.
pub const HABITUEL: u32 = 6;
/// Sons retenus au plus (les moins entendus et sans nom partent d'abord).
pub const MAX_SONS: usize = 300;

impl Repertoire {
    /// Le son connu le plus proche par l'empreinte, et sa ressemblance.
    pub fn plus_proche(&self, e: &[f32]) -> Option<(&SonConnu, f32)> {
        self.sons
            .iter()
            .map(|s| (s, cosinus(&s.empreinte, e)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// Le même son déjà entendu : empreinte proche et, si le modèle était là les deux fois,
    /// profil proche aussi.
    pub fn meme_son(&self, e: &[f32], profil: &Profil) -> Option<u32> {
        self.sons
            .iter()
            .filter(|s| ressemblance_profils(&s.profil, profil).is_none_or(|c| c >= MEME_PROFIL))
            .map(|s| (s.id, cosinus(&s.empreinte, e)))
            .filter(|(_, c)| *c >= MEME_SON)
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id)
    }

    /// Retient un son entendu et dit ce qu'il est pour elle (avant cette écoute).
    pub fn entendre(
        &mut self,
        e: Vec<f32>,
        profil: Profil,
        categorie: Option<&str>,
        quand: &str,
    ) -> (u32, Familiarite) {
        let proche = self.meme_son(&e, &profil);
        if let Some(id) = proche {
            let s = self.sons.iter_mut().find(|s| s.id == id).expect("trouvé");
            let f = if s.fois >= HABITUEL {
                Familiarite::Habituel
            } else {
                Familiarite::Rare
            };
            s.fois += 1;
            s.dernier = quand.to_owned();
            // L'empreinte suit doucement le son (il varie un peu à chaque fois).
            for (a, b) in s.empreinte.iter_mut().zip(&e) {
                *a = 0.9 * *a + 0.1 * b;
            }
            normaliser(&mut s.empreinte);
            if s.categorie.is_none() {
                s.categorie = categorie.map(str::to_owned);
            }
            if s.profil.is_empty() {
                s.profil = profil;
            }
            return (id, f);
        }
        self.suivant += 1;
        let id = self.suivant;
        self.sons.push(SonConnu {
            id,
            nom: None,
            categorie: categorie.map(str::to_owned),
            empreinte: e,
            profil,
            fois: 1,
            premier: quand.to_owned(),
            dernier: quand.to_owned(),
        });
        if self.sons.len() > MAX_SONS {
            if let Some(i) = self
                .sons
                .iter()
                .enumerate()
                .filter(|(_, s)| s.nom.is_none())
                .min_by_key(|(_, s)| (s.fois, s.dernier.clone()))
                .map(|(i, _)| i)
            {
                self.sons.remove(i);
            }
        }
        (id, Familiarite::Nouveau)
    }

    /// Donne un nom à un son (dit par Jérémie, ou trouvé par elle).
    pub fn nommer(&mut self, id: u32, nom: &str) -> bool {
        match self.sons.iter_mut().find(|s| s.id == id) {
            Some(s) => {
                s.nom = Some(nom.trim().to_owned()).filter(|n| !n.is_empty());
                true
            }
            None => false,
        }
    }

    /// Oublie un son.
    pub fn oublier(&mut self, id: u32) -> bool {
        let n = self.sons.len();
        self.sons.retain(|s| s.id != id);
        self.sons.len() < n
    }

    pub fn son(&self, id: u32) -> Option<&SonConnu> {
        self.sons.iter().find(|s| s.id == id)
    }
}

/// Voix entendues récemment, par groupes d'empreintes vocales qui se ressemblent.
#[derive(Default)]
pub struct Voix {
    groupes: Vec<GroupeVoix>,
}

struct GroupeVoix {
    centre: Vec<f32>,
    parole_s: f32,
    dernier_s: f64,
    jeremie: bool,
}

/// Ressemblance de deux empreintes vocales de la même personne (WeSpeaker).
pub const MEME_VOIX: f32 = 0.55;
/// Voix comptées sur cette durée (s).
pub const FENETRE_VOIX_S: f64 = 180.0;

impl Voix {
    /// Ajoute un passage de parole de `duree` s, entendu au temps `t` (s). `jeremie` : la
    /// ressemblance avec l'empreinte vocale de Jérémie, si elle est connue.
    pub fn entendre(&mut self, e: &[f32], duree: f32, t: f64, jeremie: Option<f32>) {
        self.groupes.retain(|g| t - g.dernier_s <= FENETRE_VOIX_S);
        let est_jeremie = jeremie.is_some_and(|c| c >= MEME_VOIX);
        let proche = self
            .groupes
            .iter_mut()
            .map(|g| {
                let c = cosinus(&g.centre, e);
                (g, c)
            })
            .filter(|(_, c)| *c >= MEME_VOIX)
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(g, _)| g);
        match proche {
            Some(g) => {
                let w = duree / (g.parole_s + duree).max(1e-3);
                for (a, b) in g.centre.iter_mut().zip(e) {
                    *a += w * (b - *a);
                }
                g.parole_s += duree;
                g.dernier_s = t;
                g.jeremie |= est_jeremie;
            }
            None => self.groupes.push(GroupeVoix {
                centre: e.to_vec(),
                parole_s: duree,
                dernier_s: t,
                jeremie: est_jeremie,
            }),
        }
    }

    /// (voix différentes, dont celle de Jérémie ?) au temps `t`. Une voix compte après 2 s
    /// de parole, pour qu'un mot mal entendu ne fasse pas une personne de plus.
    pub fn compter(&self, t: f64) -> (usize, bool) {
        let vivants = self
            .groupes
            .iter()
            .filter(|g| t - g.dernier_s <= FENETRE_VOIX_S && g.parole_s >= 2.0);
        let mut n = 0;
        let mut j = false;
        for g in vivants {
            n += 1;
            j |= g.jeremie;
        }
        (n, j)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bruit(n: usize, amp: f32, graine: &mut u32) -> Vec<f32> {
        (0..n)
            .map(|_| {
                *graine = graine.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (*graine as f32 / u32::MAX as f32 - 0.5) * 2.0 * amp
            })
            .collect()
    }

    fn sinus(n: usize, f: f32, amp: f32) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (2.0 * std::f32::consts::PI * f * i as f32 / FREQUENCE as f32).sin())
            .collect()
    }

    #[test]
    fn fond_ignore_et_son_remarque() {
        let mut g = 7;
        let mut d = Detecteur::default();
        // 5 s de fond léger (ventilateur) : rien n'est remarqué.
        assert!(d.nourrir(&bruit(5 * FREQUENCE, 0.01, &mut g)).is_empty());
        assert!(d.fond.pret());
        // Un claquement de 300 ms bien plus fort, puis le fond.
        let mut x = bruit(FREQUENCE * 3 / 10, 0.3, &mut g);
        x.extend(bruit(FREQUENCE, 0.01, &mut g));
        let s = d.nourrir(&x);
        assert_eq!(s.len(), 1, "un seul son");
        assert!(s[0].saillance > 20.0, "{}", s[0].saillance);
        assert!(!s[0].durable);
        assert!((0.2..=0.6).contains(&s[0].duree), "{}", s[0].duree);
    }

    #[test]
    fn son_permanent_devient_le_fond() {
        let mut g = 3;
        let mut d = Detecteur::default();
        d.nourrir(&bruit(5 * FREQUENCE, 0.01, &mut g));
        // Un aspirateur allumé 3 min : coupé en sons durables, puis oublié dans le fond.
        let s = d.nourrir(&bruit(180 * FREQUENCE, 0.2, &mut g));
        assert!(s.iter().all(|s| s.durable));
        let fin = d.nourrir(&bruit(30 * FREQUENCE, 0.2, &mut g));
        assert!(fin.len() < s.len() / 4, "{} puis {}", s.len(), fin.len());
    }

    #[test]
    fn empreintes_et_repertoire() {
        let mut g = 11;
        let mut aigu = sinus(FREQUENCE / 2, 3000.0, 0.3);
        let grave = sinus(FREQUENCE / 2, 200.0, 0.3);
        let aigu_fort: Vec<f32> = aigu.iter().map(|x| x * 3.0).collect();
        for (a, b) in aigu.iter_mut().zip(bruit(FREQUENCE / 2, 0.005, &mut g)) {
            *a += b;
        }
        let (ea, eg, ef) = (
            empreinte(&aigu, 0.5),
            empreinte(&grave, 0.5),
            empreinte(&aigu_fort, 0.5),
        );
        assert!(cosinus(&ea, &ef) > MEME_SON, "même son plus fort");
        assert!(cosinus(&ea, &eg) < MEME_SON, "deux sons différents");

        let mut r = Repertoire::default();
        let (id, f) = r.entendre(ea.clone(), vec![], None, "2026-12-29 23:00");
        assert_eq!(f, Familiarite::Nouveau);
        assert_eq!(
            r.entendre(ef.clone(), vec![], None, "t").1,
            Familiarite::Rare
        );
        assert_eq!(r.entendre(eg, vec![], None, "t").1, Familiarite::Nouveau);
        for _ in 0..HABITUEL {
            r.entendre(ea.clone(), vec![], None, "t");
        }
        assert_eq!(r.entendre(ea, vec![], None, "t").1, Familiarite::Habituel);
        assert!(r.nommer(id, "la bouilloire"));
        let json = serde_json::to_string(&r).unwrap();
        let r2: Repertoire = serde_json::from_str(&json).unwrap();
        assert_eq!(r2.son(id).unwrap().nom.as_deref(), Some("la bouilloire"));
    }

    #[test]
    fn voix_comptees() {
        let mut v = Voix::default();
        let a = [1.0, 0.0, 0.0];
        let b = [0.0, 1.0, 0.0];
        v.entendre(&a, 3.0, 0.0, Some(0.8));
        v.entendre(&[0.9, 0.1, 0.0], 2.0, 10.0, Some(0.7));
        v.entendre(&b, 1.0, 20.0, None);
        assert_eq!(
            v.compter(20.0),
            (1, true),
            "une voix trop brève ne compte pas"
        );
        v.entendre(&b, 2.0, 30.0, None);
        assert_eq!(v.compter(30.0), (2, true));
        // Quatre minutes plus tard, tout le monde est oublié.
        assert_eq!(v.compter(30.0 + FENETRE_VOIX_S + 1.0), (0, false));
    }
}
