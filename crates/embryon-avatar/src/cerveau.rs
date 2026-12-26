//! Le « cerveau » de l'avatar : où aller, quelle expression prendre.
//!
//! Appelé ~30 fois par seconde avec ce qui se passe ([`Entrees`]), il renvoie une
//! [`Sortie`] : position du centre de la lumière (pixels physiques), expression,
//! direction du regard, éclat, cible éclairée et bulle de texte.
//!
//! Règles de conduite :
//! - quand Jérémie travaille (clavier ou souris actifs), elle reste dans son coin
//!   (ou là où il l'a posée) pour ne pas le gêner ;
//! - quand il ne fait rien depuis un moment, elle flâne, d'autant plus qu'elle est
//!   curieuse : le long des bords, ou s'approche du curseur pour voir ;
//! - quand elle parle, réfléchit ou écoute, elle reste sur place et s'anime ;
//! - pour montrer quelque chose, elle file à côté (sans le cacher) et l'éclaire ;
//! - coffre fermé, ou après un long moment sans personne, elle s'assoupit dans son coin.

use embryon_core::AvatarConfig;
use serde::{Deserialize, Serialize};

use crate::apparence::Apparence;
use crate::geometrie::{Rect, Vec2};
use crate::hasard::Hasard;
use crate::humeur::{self, Humeur};
use crate::pointage::Cible;

/// Ce que fait l'agent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Activite {
    #[default]
    Libre,
    Ecoute,
    Reflechit,
    Parle,
}

/// Expression de la lumière (la peau décide comment la rendre).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Expression {
    Dort,
    Repos,
    Curieuse,
    Regarde,
    Ecoute,
    Reflechit,
    Parle,
    Montre,
}

/// Ce que perçoit le cerveau à chaque pas.
#[derive(Debug, Clone)]
pub struct Entrees {
    /// Temps (secondes, croissant).
    pub t: f64,
    /// Zone de travail de l'écran (pixels physiques, sans la barre des tâches).
    pub ecran: Rect,
    /// Pixels physiques par pixel logique.
    pub echelle: f32,
    /// Position du curseur.
    pub curseur: Option<Vec2>,
    /// Secondes depuis la dernière action de Jérémie au clavier ou à la souris.
    pub inactif_s: f32,
    /// Ce que fait l'agent.
    pub activite: Activite,
    /// Coffre ouvert (sinon elle dort).
    pub eveillee: bool,
    /// Son regard sur l'écran est éveillé (cycle) et permis.
    pub regarde_ecran: bool,
    /// La caméra voit quelqu'un bouger devant l'écran.
    pub presence: bool,
    /// Heure locale (0-24, avec les minutes), pour l'ambiance du moment.
    pub heure: f32,
    /// Mois (1-12).
    pub mois: u32,
    /// Niveau du son de sa voix joué en ce moment (0 = silence), mesuré à la sortie.
    pub voix: f32,
}

/// Décision du cerveau.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Sortie {
    /// Centre de la lumière (pixels physiques).
    pub centre: Vec2,
    pub expression: Expression,
    /// Direction du regard (longueur 0 à 1 : 0 = droit devant, vers Jérémie).
    pub regard: Vec2,
    /// Éclat, de 0 à 1 (lissé).
    pub eclat: f32,
    /// Taille relative, très proche de 1 (0,94 à 1,06) : la forme, elle, ne change jamais.
    pub echelle: f32,
    /// Couleur : de -1 (blanc bleuté, lumière froide) à 1 (or chaud), 0 = blanc doré.
    pub chaleur: f32,
    /// Envie, curiosité éveillée, de 0 à 1.
    pub envie: f32,
    /// Rayons : longueur et intensité relatives (1 = apparence de départ, 0,5 à 1,5).
    pub rayons: f32,
    /// Vivacité : vitesse de rotation des rayons et des étincelles (1 = départ).
    pub vivacite: f32,
    /// Taille de la couronne (1 = départ).
    pub couronne: f32,
    /// Nombre de rayons (12 au départ).
    pub nombre_rayons: u32,
    /// Finesse des rayons (1 = départ, plus = plus fins).
    pub finesse: f32,
    /// Étincelles, de 0 à 1.
    pub etincelles: f32,
    /// Pulsation lente, de 0 à 1.
    pub pulsation: f32,
    /// Couleur de la couronne (RVB).
    pub couleur: [u8; 3],
    /// Humeur du moment : valence (-1 à 1), énergie (0 à 1), effort (0 à 1).
    pub valence: f32,
    pub energie: f32,
    pub effort: f32,
    /// Vitesse (pixels physiques par seconde), pour l'élan de la peau.
    pub vitesse: Vec2,
    /// Ce qu'elle éclaire.
    pub cible: Option<Cible>,
    /// Ce qu'elle dit.
    pub bulle: Option<String>,
    /// Réglages libres qu'elle a choisis et que seule la peau applique (absents :
    /// valeurs de départ de la peau).
    pub libre: Apparence,
    /// Compteur d'ondes lancées par ses gestes (une onde part quand il change).
    pub ondes: u32,
    /// Battement de la voix, syllabe par syllabe (0 à 1, non lissé : comme des lèvres).
    pub voix: f32,
    /// Force de la voix sur la dernière seconde et demie (0 = discrète, 1 = forte).
    pub force: f32,
}

/// Endroit de l'écran où Embryon décide d'aller (à sa demande ou à celle de Jérémie).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Place {
    /// Fractions de la zone de travail : (0, 0) = en haut à gauche, (1, 1) = en bas à droite.
    Fraction(f32, f32),
    /// À côté du curseur.
    Curseur,
}

impl Place {
    /// Lit « en haut à gauche », « au milieu », « en bas », « près de la souris »,
    /// ou une position « x, y » sur une grille de 0 à 1000.
    pub fn lire(texte: &str) -> Option<Place> {
        let t = texte.to_lowercase();
        let nombres: Vec<f32> = t
            .split(|c: char| !(c.is_ascii_digit() || c == '.'))
            .filter_map(|x| x.parse().ok())
            .collect();
        if nombres.len() == 2 {
            return Some(Place::Fraction(
                (nombres[0] / 1000.0).clamp(0.0, 1.0),
                (nombres[1] / 1000.0).clamp(0.0, 1.0),
            ));
        }
        if t.contains("curseur") || t.contains("souris") {
            return Some(Place::Curseur);
        }
        let haut = t.contains("haut");
        let bas = t.contains("bas");
        let gauche = t.contains("gauche");
        let droite = t.contains("droit");
        let centre = t.contains("centre") || t.contains("milieu");
        if !(haut || bas || gauche || droite || centre) {
            return None;
        }
        let x = if gauche {
            0.0
        } else if droite {
            1.0
        } else {
            0.5
        };
        let y = if haut {
            0.0
        } else if bas {
            1.0
        } else {
            0.5
        };
        Some(Place::Fraction(x, y))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum But {
    Coin,
    Flaner(Vec2),
    Approcher,
}

/// Le cerveau.
#[derive(Debug, Clone)]
pub struct Cerveau {
    taille: f32,
    coin: String,
    curiosite: f32,
    hasard: Hasard,
    elan: crate::elan::Elan,
    /// Direction vers le centre de l'écran (pour se tourner vers Jérémie).
    vers_centre: Vec2,
    /// Prochaine fois qu'elle peut décider d'elle-même d'aller se poser ailleurs.
    prochain_ailleurs: f64,
    pos: Option<Vec2>,
    vel: Vec2,
    but: But,
    but_fin: f64,
    saisie: bool,
    posee: Option<(Vec2, f64)>,
    cible: Option<(Cible, f64)>,
    bulle: Option<(String, f64)>,
    regard_vers: Option<(Vec2, f64)>,
    dernier_t: Option<f64>,
    envie: f32,
    lum: [f32; 13],
    humeur: Humeur,
    choix: Option<(Apparence, f64)>,
    placement: Option<(Place, f64)>,
    clarte_meteo: f32,
    geste: Option<(crate::geste::Geste, f64, Option<usize>)>,
    ondes: u32,
    repos_meteo: (f32, f32),
    repos_esprit: Option<(f32, f32)>,
    voix_env: f32,
    voix_moy: f32,
    voix_max: f32,
    voix_jusqu: f64,
}

/// Durée pendant laquelle elle reste là où Jérémie l'a posée.
const POSEE_S: f64 = 15.0 * 60.0;
/// Après ce temps sans personne, elle s'assoupit.
const SOMME_S: f32 = 10.0 * 60.0;
/// En dessous de ce temps, Jérémie est en train de travailler.
const ACTIF_S: f32 = 6.0;

impl Cerveau {
    pub fn new(cfg: &AvatarConfig, hasard: Hasard) -> Self {
        Self {
            taille: cfg.taille.max(80) as f32,
            coin: cfg.coin.clone(),
            curiosite: cfg.curiosite.clamp(0.0, 1.0),
            elan: crate::elan::Elan::new(Hasard::new(hasard.clone().suivant() ^ 0x5EED)),
            vers_centre: Vec2::new(-1.0, -1.0).unitaire(),
            prochain_ailleurs: 120.0,
            hasard,
            pos: None,
            vel: Vec2::ZERO,
            but: But::Coin,
            but_fin: 0.0,
            saisie: false,
            posee: None,
            cible: None,
            bulle: None,
            regard_vers: None,
            dernier_t: None,
            envie: 0.0,
            lum: [
                0.65, 1.0, 0.0, 1.0, 1.0, 1.0, 12.0, 1.0, 0.6, 0.2, 255.0, 214.0, 150.0,
            ],
            humeur: Humeur::default(),
            choix: None,
            placement: None,
            clarte_meteo: 0.0,
            geste: None,
            ondes: 0,
            repos_meteo: (0.0, 0.5),
            repos_esprit: None,
            voix_env: 0.0,
            voix_moy: 0.0,
            voix_max: 0.02,
            voix_jusqu: f64::NEG_INFINITY,
        }
    }

    /// Rayon de la lumière (pixels physiques) : ce qui se clique.
    pub fn rayon(&self, echelle: f32) -> f32 {
        self.taille * 0.2 * echelle
    }

    /// Demi-côté de la fenêtre (pixels physiques).
    pub fn demi_fenetre(&self, echelle: f32) -> f32 {
        self.taille * 0.5 * echelle
    }

    /// Position actuelle du centre.
    pub fn position(&self) -> Option<Vec2> {
        self.pos
    }

    /// Jérémie la saisit (glisser) ou la lâche à `p`.
    pub fn saisir(&mut self, saisie: bool, p: Option<Vec2>, t: f64) {
        self.saisie = saisie;
        if let Some(p) = p {
            self.pos = Some(p);
            self.vel = Vec2::ZERO;
            if !saisie {
                self.posee = Some((p, t + POSEE_S));
                self.but = But::Coin;
            }
        }
    }

    /// Pendant qu'il la tient : elle suit le curseur.
    pub fn suivre(&mut self, p: Vec2) {
        self.pos = Some(p);
        self.vel = Vec2::ZERO;
    }

    /// Éclaire une zone pendant `duree` secondes.
    pub fn montrer(&mut self, cible: Cible, t: f64, duree: f64) {
        self.cible = Some((cible, t + duree));
    }

    /// Affiche une bulle pendant un temps proportionnel à sa longueur.
    pub fn dire(&mut self, texte: String, t: f64) {
        let d = (4.0 + texte.chars().count() as f64 / 14.0).min(20.0);
        self.bulle = Some((texte, t + d));
    }

    /// Quelque chose l'intrigue (changement à l'écran, sujet qu'elle connaît mal…) :
    /// `force` de 0 à 1, qui retombe doucement en une minute environ.
    pub fn intriguer(&mut self, force: f32) {
        self.envie = (self.envie + force.clamp(0.0, 1.0) * (0.5 + self.curiosite)).min(1.0);
    }

    /// Un ressenti (valence -1 à 1, énergie 0 à 1, poids 0 à 1) : ce qu'elle pense
    /// ou ressent en ce moment change sa lumière.
    pub fn ressentir(&mut self, valence: f32, energie: f32, poids: f32) {
        self.humeur.ressentir(valence, energie, poids);
    }

    /// Embryon choisit elle-même son apparence (déjà bornée par le cadre) pour
    /// `duree_s` secondes. Une apparence vide rend tout à l'automatique.
    pub fn choisir_apparence(&mut self, a: Apparence, t: f64, duree_s: f64) {
        self.choix = if a.est_vide() {
            None
        } else {
            // Un nouveau choix complète le précédent s'il court encore.
            let mut base = self
                .choix
                .take()
                .filter(|(_, fin)| t < *fin)
                .map(|(b, _)| b)
                .unwrap_or_default();
            macro_rules! fusion {
                ($($c:ident),*) => { $( if a.$c.is_some() { base.$c = a.$c; } )* };
            }
            fusion!(
                couleur,
                couleur_voix,
                eclat,
                taille,
                couronne,
                rayons,
                nombre_rayons,
                finesse,
                vivacite,
                etincelles,
                pulsation,
                coeur,
                ondulation,
                rythme,
                opacite,
                douceur,
                irregularite,
                sens,
                ampleur_voix,
                ovale,
                transition,
                portee_etincelles
            );
            Some((base, t + duree_s))
        };
    }

    /// Va à un endroit de l'écran et y reste `duree_s` secondes (sans flâner).
    pub fn placer(&mut self, place: Place, t: f64, duree_s: f64) {
        self.placement = Some((place, t + duree_s));
        self.posee = None;
        self.but = But::Coin;
    }

    /// Revient à son comportement libre (coin de repos, flâneries).
    pub fn liberer(&mut self) {
        self.placement = None;
        self.posee = None;
    }

    /// Endroit choisi en cours.
    pub fn placement(&self) -> Option<Place> {
        self.placement.map(|(p, _)| p)
    }

    /// Apparence choisie en cours, s'il y en a une.
    pub fn apparence_choisie(&self) -> Option<&Apparence> {
        self.choix.as_ref().map(|(a, _)| a)
    }

    /// Humeur actuelle.
    /// Le temps qu'il fait là où est Jérémie (None : inconnu) : il déplace son humeur
    /// de repos et un peu la clarté ambiante.
    pub fn meteo(&mut self, m: Option<crate::humeur::Meteo>) {
        let (v, e, clarte) = m.map(|m| m.ressenti()).unwrap_or((0.0, 0.5, 0.0));
        self.repos_meteo = (v, e);
        if self.repos_esprit.is_none() {
            self.humeur.repos = (v, e);
        }
        self.clarte_meteo = clarte;
    }

    /// Humeur de fond décidée par son état d'esprit (qui tient déjà compte de la
    /// météo) : elle remplace celle de la météo seule. None : retour à la météo seule.
    pub fn humeur_de_repos(&mut self, fond: Option<(f32, f32)>) {
        self.repos_esprit = fond.map(|(v, e)| (v.clamp(-1.0, 1.0), e.clamp(0.0, 1.0)));
        self.humeur.repos = self.repos_esprit.unwrap_or(self.repos_meteo);
    }

    /// Fait un geste qu'elle a composé (remplace celui en cours).
    pub fn jouer(&mut self, geste: crate::geste::Geste, t: f64) {
        self.elan.calmer(t);
        self.geste = Some((geste, t, None));
    }

    /// Ce qui vient de se passer : son corps y réagit de lui-même (réflexe composé sur
    /// le moment, sans le modèle), sauf pendant un geste qu'elle fait.
    pub fn evenement(&mut self, ev: crate::elan::Evenement, t: f64) {
        if self.geste.is_some() || self.saisie {
            return;
        }
        let v = self.vers_centre;
        if let Some(g) = self.elan.reagir(ev, &self.humeur, (v.x, v.y), t) {
            self.geste = Some((g, t, None));
        }
    }

    /// Un geste est-il en cours ?
    pub fn geste_en_cours(&self) -> bool {
        self.geste.is_some()
    }

    pub fn humeur(&self) -> &Humeur {
        &self.humeur
    }

    /// Tourne le regard vers un point de l'écran pendant `duree` secondes.
    pub fn regarder_vers(&mut self, p: Vec2, t: f64, duree: f64) {
        self.regard_vers = Some((p, t + duree));
    }

    fn coin_repos(&self, e: &Entrees) -> Vec2 {
        let m = self.demi_fenetre(e.echelle) + 12.0 * e.echelle;
        if let Some((place, fin)) = self.placement {
            if e.t < fin {
                return match place {
                    Place::Fraction(fx, fy) => {
                        let zone = Rect::new(
                            e.ecran.x + m,
                            e.ecran.y + m,
                            (e.ecran.l - 2.0 * m).max(0.0),
                            (e.ecran.h - 2.0 * m).max(0.0),
                        );
                        Vec2::new(zone.x + fx * zone.l, zone.y + fy * zone.h)
                    }
                    Place::Curseur => {
                        let c = e.curseur.unwrap_or(e.ecran.centre());
                        let r = self.rayon(e.echelle) * 3.0;
                        e.ecran.borner(c + Vec2::new(r, -r), m)
                    }
                };
            }
        }
        if let Some((p, fin)) = self.posee {
            if e.t < fin {
                return e.ecran.borner(p, self.demi_fenetre(e.echelle));
            }
        }
        let (gauche, haut) = match self.coin.as_str() {
            "bas-gauche" => (true, false),
            "haut-droite" => (false, true),
            "haut-gauche" => (true, true),
            _ => (false, false),
        };
        Vec2::new(
            if gauche {
                e.ecran.x + m
            } else {
                e.ecran.x + e.ecran.l - m
            },
            if haut {
                e.ecran.y + m
            } else {
                e.ecran.y + e.ecran.h - m
            },
        )
    }

    /// Point de flânerie : dans la bande des bords (jamais au milieu de son travail).
    fn point_de_flanerie(&mut self, e: &Entrees) -> Vec2 {
        let m = self.demi_fenetre(e.echelle);
        let r = e.ecran;
        let bande = (r.l.min(r.h) * 0.18).max(m * 2.0);
        let x = self.hasard.entre(r.x, r.x + r.l);
        let y = self.hasard.entre(r.y, r.y + r.h);
        let p = match self.hasard.suivant() % 4 {
            0 => Vec2::new(x, r.y + self.hasard.entre(0.0, bande)),
            1 => Vec2::new(x, r.y + r.h - self.hasard.entre(0.0, bande)),
            2 => Vec2::new(r.x + self.hasard.entre(0.0, bande), y),
            _ => Vec2::new(r.x + r.l - self.hasard.entre(0.0, bande), y),
        };
        r.borner(p, m)
    }

    /// Place pour montrer une zone : juste à côté, du côté du centre de l'écran.
    fn place_pour_montrer(&self, zone: Rect, e: &Entrees) -> Vec2 {
        let m = self.demi_fenetre(e.echelle);
        let c = zone.centre();
        let vers_centre = (e.ecran.centre() - c).unitaire();
        let dir = if vers_centre == Vec2::ZERO {
            Vec2::new(-1.0, 0.0)
        } else {
            vers_centre
        };
        let demi = (zone.l.max(zone.h) / 2.0).min(400.0 * e.echelle);
        e.ecran
            .borner(c + dir * (demi + self.rayon(e.echelle) * 2.5), m)
    }

    fn choisir_but(&mut self, e: &Entrees) {
        let placee = self.placement.is_some_and(|(_, fin)| e.t < fin);
        let flanerie = !placee && e.inactif_s >= ACTIF_S && e.inactif_s < SOMME_S;
        if !flanerie {
            self.but = But::Coin;
            self.but_fin = e.t;
            return;
        }
        if e.t < self.but_fin {
            return;
        }
        // Plus elle est curieuse, plus elle bouge souvent.
        let pause = self.hasard.entre(8.0, 30.0) * (1.6 - self.curiosite);
        self.but_fin = e.t + pause as f64;
        let x = self.hasard.reel();
        self.but = if e.curseur.is_some() && x < 0.15 + 0.35 * self.curiosite {
            But::Approcher
        } else if x < 0.75 {
            But::Flaner(self.point_de_flanerie(e))
        } else {
            But::Coin
        };
    }

    /// Un pas de temps.
    pub fn pas(&mut self, e: &Entrees) -> Sortie {
        let dt = self
            .dernier_t
            .map(|d| (e.t - d).clamp(0.0, 0.25) as f32)
            .unwrap_or(0.0);
        self.dernier_t = Some(e.t);
        if self.cible.as_ref().is_some_and(|(_, fin)| e.t >= *fin) {
            self.cible = None;
        }
        if self.bulle.as_ref().is_some_and(|(_, fin)| e.t >= *fin) {
            self.bulle = None;
        }
        if self
            .regard_vers
            .as_ref()
            .is_some_and(|(_, fin)| e.t >= *fin)
        {
            self.regard_vers = None;
        }
        if self.placement.is_some_and(|(_, fin)| e.t >= fin) {
            self.placement = None;
        }
        if self.choix.as_ref().is_some_and(|(_, fin)| e.t >= *fin) {
            self.choix = None;
        }
        if self.posee.is_some_and(|(_, fin)| e.t >= fin) {
            self.posee = None;
        }
        let r = self.rayon(e.echelle);
        let pos = match self.pos {
            Some(p) => p,
            None => {
                let p = self.coin_repos(e);
                self.pos = Some(p);
                p
            }
        };

        // Voix : enveloppe rapide (les syllabes, gain automatique) et moyenne lente
        // (parle-t-elle fort ou bas ?). Tant que le son joue, elle parle.
        let niveau = e.voix.clamp(0.0, 1.0);
        self.voix_max = (self.voix_max * (1.0 - dt * 0.3)).max(niveau).max(0.02);
        let cible_env = (niveau / self.voix_max).min(1.0);
        let k = if cible_env > self.voix_env {
            dt / 0.03
        } else {
            dt / 0.06
        };
        self.voix_env += (cible_env - self.voix_env) * k.min(1.0);
        self.voix_moy += (niveau - self.voix_moy) * (dt / 1.5).min(1.0);
        if niveau > 0.004 {
            self.voix_jusqu = e.t + 0.6;
        }
        let parle_voix = e.t < self.voix_jusqu;
        if !parle_voix {
            self.voix_env = 0.0;
        }

        let somnole = e.inactif_s >= SOMME_S && !e.presence && e.activite == Activite::Libre;
        let expression = if !e.eveillee {
            Expression::Dort
        } else if self.cible.is_some() {
            Expression::Montre
        } else if parle_voix {
            Expression::Parle
        } else {
            match e.activite {
                Activite::Parle => Expression::Parle,
                Activite::Reflechit => Expression::Reflechit,
                Activite::Ecoute => Expression::Ecoute,
                Activite::Libre if somnole => Expression::Dort,
                Activite::Libre if self.but == But::Approcher => Expression::Curieuse,
                Activite::Libre if e.regarde_ecran => Expression::Regarde,
                Activite::Libre => Expression::Repos,
            }
        };

        // Geste en cours : étape, écart à sa place, ondes.
        // Son corps vit de lui-même : gestes spontanés (repos, effort) et, de temps en
        // temps, elle va se poser ailleurs, d'elle-même.
        let c = (e.ecran.centre() - pos).unitaire();
        if c != Vec2::ZERO {
            self.vers_centre = c;
        }
        if self.geste.is_none() && !self.saisie && self.cible.is_none() {
            let endormie = expression == Expression::Dort;
            let reflechit = expression == Expression::Reflechit;
            if let Some(g) = self.elan.spontane(&self.humeur, reflechit, endormie, e.t) {
                self.geste = Some((g, e.t, None));
            }
        }
        if matches!(expression, Expression::Repos | Expression::Regarde)
            && self.placement.is_none()
            && !self.saisie
            && e.t >= self.prochain_ailleurs
        {
            let attente = self.hasard.entre(240.0, 900.0) * (1.5 - self.curiosite);
            self.prochain_ailleurs = e.t + attente as f64;
            if self.hasard.chance(0.3 + 0.5 * self.curiosite) {
                let p = self.point_de_flanerie(e);
                let rester = self.hasard.entre(180.0, 900.0) as f64;
                self.posee = Some((p, e.t + rester));
            }
        }
        let mut etape_geste: Option<crate::geste::Etape> = None;
        if let Some((g, debut, vue)) = &mut self.geste {
            match g.etape((e.t - *debut) as f32) {
                Some((i, et)) => {
                    if *vue != Some(i) {
                        *vue = Some(i);
                        if et.onde {
                            self.ondes = self.ondes.wrapping_add(1);
                        }
                    }
                    etape_geste = Some(et.clone());
                }
                None => self.geste = None,
            }
        }

        // But et point visé.
        let (vise, vmax) = if let Some((c, _)) = &self.cible {
            (self.place_pour_montrer(c.zone, e), 1400.0)
        } else {
            match expression {
                Expression::Dort => (self.coin_repos(e), 160.0),
                Expression::Parle | Expression::Reflechit | Expression::Ecoute => {
                    // Revenir du milieu de l'écran si elle s'y trouvait, sinon rester.
                    if self.but == But::Coin || e.inactif_s < ACTIF_S {
                        (self.coin_repos(e), 500.0)
                    } else {
                        (pos, 200.0)
                    }
                }
                _ => {
                    self.choisir_but(e);
                    match self.but {
                        But::Coin => (self.coin_repos(e), 400.0),
                        But::Flaner(p) => (p, 90.0 + 120.0 * self.curiosite),
                        But::Approcher => {
                            let c = e.curseur.unwrap_or(pos);
                            let d = (pos - c).unitaire();
                            let d = if d == Vec2::ZERO {
                                Vec2::new(1.0, -1.0).unitaire()
                            } else {
                                d
                            };
                            (
                                e.ecran
                                    .borner(c + d * (r * 3.0), self.demi_fenetre(e.echelle)),
                                160.0,
                            )
                        }
                    }
                }
            }
        };

        let (vise, vmax) = match &etape_geste {
            Some(et) if !self.saisie => (
                e.ecran.borner(
                    vise + Vec2::new(et.ecart.0, et.ecart.1) * r,
                    self.demi_fenetre(e.echelle),
                ),
                vmax.max(900.0),
            ),
            _ => (vise, vmax),
        };

        // Mouvement : ressort amorti, vitesse bornée.
        if self.saisie {
            self.vel = Vec2::ZERO;
        } else if dt > 0.0 {
            let k: f32 = 6.0;
            let amorti = 2.0 * k.sqrt() * 1.1;
            let acc = (vise - pos) * k - self.vel * amorti;
            self.vel = (self.vel + acc * dt).limite(vmax * e.echelle);
            let p = e
                .ecran
                .borner(pos + self.vel * dt, self.demi_fenetre(e.echelle));
            self.pos = Some(p);
        }
        let centre = self.pos.unwrap_or(pos);

        // Regard.
        let point_regarde = if let Some((c, _)) = &self.cible {
            Some(c.zone.centre())
        } else if let Some((p, _)) = &self.regard_vers {
            Some(*p)
        } else if expression == Expression::Curieuse {
            e.curseur
        } else if self.vel.longueur() > 30.0 * e.echelle {
            Some(centre + self.vel)
        } else {
            None
        };
        let regard = match point_regarde {
            Some(p) => {
                let d = p - centre;
                d.unitaire() * (d.longueur() / (250.0 * e.echelle)).min(1.0)
            }
            // Personne à regarder : droit devant, vers Jérémie.
            None => Vec2::ZERO,
        };

        // Lumière : éclat, taille, couleur. Changements très légers et lents.
        self.envie = (self.envie - dt * 0.015).max(0.0);
        let (eclat, echelle, chaleur) = match expression {
            Expression::Dort => (0.3, 0.95, -0.6),
            Expression::Repos => (0.65, 1.0, 0.0),
            Expression::Regarde => (0.7, 1.0, -0.15),
            Expression::Curieuse => (0.8, 1.025, 0.35),
            Expression::Ecoute => (0.8, 1.01, -0.3),
            Expression::Reflechit => (0.6, 0.98, -0.5),
            Expression::Parle => (0.85, 1.02, 0.25),
            Expression::Montre => (1.0, 1.03, 0.5),
        };
        let travaille = matches!(expression, Expression::Reflechit | Expression::Parle);
        self.humeur.avancer(dt, travaille);
        let (amb_chaleur, amb_eclat) = humeur::ambiance(e.heure, e.mois);
        let h = &self.humeur;
        let v = self.envie;
        let dort = expression == Expression::Dort;
        let chaleur_auto = (chaleur + 0.3 * v + 0.35 * h.valence + amb_chaleur).clamp(-1.0, 1.0);
        let rgb = couleur_de_chaleur(chaleur_auto);
        let mut voulu = [
            (eclat
                + 0.1 * v
                + 0.08 * h.valence
                + 0.12 * (h.energie - 0.5)
                + 0.06 * h.effort
                + amb_eclat
                + self.clarte_meteo)
                .clamp(0.15, 1.0),
            (echelle + 0.025 * v + 0.015 * h.valence + 0.01 * h.effort).clamp(0.94, 1.06),
            chaleur_auto,
            if dort {
                0.6
            } else {
                (0.85 + 0.35 * h.energie + 0.35 * h.effort + 0.2 * v + 0.1 * h.valence)
                    .clamp(0.5, 1.5)
            },
            if dort {
                0.4
            } else {
                (0.5 + h.energie + 2.0 * h.effort + v).clamp(0.3, 3.5)
            },
            1.0,
            12.0,
            1.0,
            (0.3 + 0.5 * eclat + 0.4 * v).min(1.0) * 0.6,
            if expression == Expression::Parle {
                0.35
            } else {
                0.2
            },
            rgb[0],
            rgb[1],
            rgb[2],
        ];
        // Elle réfléchit : couleur franche (lisible même sur fond blanc), rayons
        // ramassés qui tournent vite, étincelles rapprochées.
        if expression == Expression::Reflechit {
            voulu[3] *= 0.7;
            voulu[4] = (voulu[4] * 1.6).max(1.8);
            voulu[8] = 0.85;
            voulu[9] = 0.5;
            for (k, x) in REFLEXION.iter().enumerate() {
                voulu[10 + k] = *x;
            }
        }
        // Sa voix joue : forte, rayons qui portent loin et étincelles qui fusent ;
        // discrète, anneau calme et rayons courts. La couleur vient de ses couleurs de
        // base (selon son humeur) ou de celle qu'elle a choisie, n'importe laquelle.
        if expression == Expression::Parle && parle_voix {
            let f = (self.voix_moy / 0.1).clamp(0.0, 1.0);
            voulu[3] = 0.55 + 0.85 * f;
            voulu[8] = 0.12 + 0.8 * f;
            voulu[0] = (voulu[0] * (0.8 + 0.3 * f)).clamp(0.15, 1.0);
            let choisie = self
                .choix
                .as_ref()
                .and_then(|(a, _)| a.couleur_voix)
                .map(|c| c.map(|x| x as f32));
            let c = choisie.unwrap_or_else(|| couleur_de_voix(&self.humeur));
            voulu[10..13].copy_from_slice(&c);
        }
        // Ce qu'elle a choisi elle-même l'emporte (endormie, elle reste douce), puis
        // l'étape du geste en cours.
        if let Some((a, _)) = &self.choix {
            appliquer(&mut voulu, a, dort);
            // Pendant qu'elle parle, la couleur de voix qu'elle a choisie l'emporte.
            if let (Some(c), true) = (
                a.couleur_voix,
                expression == Expression::Parle && parle_voix,
            ) {
                voulu[10..13].copy_from_slice(&c.map(|x| x as f32));
            }
        }
        if let Some(et) = &etape_geste {
            appliquer(&mut voulu, &et.apparence, dort);
        }
        // Lissage : environ une seconde et demie pour changer d'état, bien plus vif
        // pendant un geste.
        // Ses réglages libres qui ne passent que par la peau (cœur, rythme, opacité…) :
        // son choix, puis l'étape du geste.
        let mut libre = Apparence::default();
        for a in self
            .choix
            .as_ref()
            .map(|(a, _)| a)
            .into_iter()
            .chain(etape_geste.as_ref().map(|e| &e.apparence))
        {
            macro_rules! prendre {
                ($($c:ident),*) => { $( if a.$c.is_some() { libre.$c = a.$c; } )* };
            }
            prendre!(
                coeur,
                ondulation,
                rythme,
                opacite,
                douceur,
                irregularite,
                sens,
                ampleur_voix,
                ovale,
                portee_etincelles
            );
        }
        let vitesse = self
            .choix
            .as_ref()
            .and_then(|(a, _)| a.transition)
            .unwrap_or(1.0);
        let a = if etape_geste.is_some() {
            (dt * 7.0).min(1.0)
        } else {
            (dt * 0.7 * vitesse).min(1.0)
        };
        for (l, w) in self.lum.iter_mut().zip(voulu) {
            *l += (w - *l) * a;
        }
        Sortie {
            centre,
            expression,
            regard,
            eclat: self.lum[0],
            echelle: self.lum[1],
            chaleur: self.lum[2],
            envie: self.envie,
            rayons: self.lum[3],
            vivacite: self.lum[4],
            couronne: self.lum[5],
            nombre_rayons: self.lum[6].round().max(0.0) as u32,
            finesse: self.lum[7],
            etincelles: self.lum[8],
            pulsation: self.lum[9],
            couleur: [self.lum[10], self.lum[11], self.lum[12]]
                .map(|x| x.round().clamp(0.0, 255.0) as u8),
            valence: self.humeur.valence,
            energie: self.humeur.energie,
            effort: self.humeur.effort,
            vitesse: self.vel,
            cible: self.cible.as_ref().map(|(c, _)| c.clone()),
            bulle: self.bulle.as_ref().map(|(b, _)| b.clone()),
            ondes: self.ondes,
            libre,
            voix: if parle_voix { self.voix_env } else { 0.0 },
            force: if parle_voix {
                (self.voix_moy / 0.1).clamp(0.0, 1.0)
            } else {
                0.0
            },
        }
    }
}

/// Couleur automatique de la couronne : froide (bleutée), neutre (or pâle), chaude (or).
/// Applique une apparence (déjà bornée) aux réglages voulus.
fn appliquer(voulu: &mut [f32; 13], a: &Apparence, dort: bool) {
    let mut mettre = |i: usize, x: Option<f32>| {
        if let Some(x) = x {
            voulu[i] = x;
        }
    };
    mettre(0, a.eclat.map(|x| if dort { x * 0.5 } else { x }));
    mettre(1, a.taille);
    mettre(3, a.rayons);
    mettre(4, a.vivacite);
    mettre(5, a.couronne);
    mettre(6, a.nombre_rayons.map(|n| n as f32));
    mettre(7, a.finesse);
    mettre(8, a.etincelles);
    mettre(9, a.pulsation);
    if let Some(c) = a.couleur {
        for k in 0..3 {
            voulu[10 + k] = c[k] as f32;
        }
    }
}

/// Couleur quand elle réfléchit : un indigo franc, visible sur tous les fonds.
const REFLEXION: [f32; 3] = [118.0, 92.0, 255.0];
/// Couleurs de base de sa voix (choix de Jérémie, 26/12) : vert d'eau doux, bleu
/// canard adouci, bleu-vert doux. Elle est libre d'en prendre une autre (outil).
pub const VOIX_DE_BASE: [[f32; 3]; 3] = [
    [170.0, 228.0, 212.0],
    [150.0, 212.0, 215.0],
    [155.0, 205.0, 228.0],
];

/// Couleur automatique de sa voix : entre ses trois couleurs de base, selon son
/// humeur (vive et gaie : vert d'eau ; posée : bleu canard ; calme : bleu-vert).
fn couleur_de_voix(h: &Humeur) -> [f32; 3] {
    let x = (0.5 + 0.6 * (h.energie - 0.5) + 0.3 * h.valence).clamp(0.0, 1.0);
    let (a, b, k) = if x >= 0.5 {
        (VOIX_DE_BASE[1], VOIX_DE_BASE[0], (x - 0.5) * 2.0)
    } else {
        (VOIX_DE_BASE[1], VOIX_DE_BASE[2], (0.5 - x) * 2.0)
    };
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * k)
}

fn couleur_de_chaleur(chaleur: f32) -> [f32; 3] {
    const FROID: [f32; 3] = [150.0, 196.0, 255.0];
    const NEUTRE: [f32; 3] = [255.0, 214.0, 150.0];
    const CHAUD: [f32; 3] = [255.0, 168.0, 72.0];
    let c = chaleur.clamp(-1.0, 1.0);
    let (b, k) = if c < 0.0 { (FROID, -c) } else { (CHAUD, c) };
    [0, 1, 2].map(|i| NEUTRE[i] + (b[i] - NEUTRE[i]) * k)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entrees(t: f64) -> Entrees {
        Entrees {
            t,
            ecran: Rect::new(0.0, 0.0, 2560.0, 1400.0),
            echelle: 1.0,
            curseur: Some(Vec2::new(1000.0, 700.0)),
            inactif_s: 0.0,
            activite: Activite::Libre,
            eveillee: true,
            regarde_ecran: false,
            presence: false,
            heure: 13.0,
            mois: 6,
            voix: 0.0,
        }
    }

    fn cerveau(curiosite: f32) -> Cerveau {
        Cerveau::new(
            &AvatarConfig {
                curiosite,
                ..AvatarConfig::default()
            },
            Hasard::new(3),
        )
    }

    /// Fait avancer le cerveau pendant `s` secondes à 30 pas par seconde.
    fn avancer(c: &mut Cerveau, e: &mut Entrees, s: f64, mut f: impl FnMut(&Sortie)) -> Sortie {
        let fin = e.t + s;
        let mut sortie = c.pas(e);
        while e.t < fin {
            e.t += 1.0 / 30.0;
            sortie = c.pas(e);
            f(&sortie);
        }
        sortie
    }

    #[test]
    fn reste_dans_son_coin_quand_jeremie_travaille() {
        let mut c = cerveau(1.0);
        let mut e = entrees(0.0);
        let s = avancer(&mut c, &mut e, 60.0, |_| {});
        // Coin bas-droite : centre à 110 + 12 px des bords.
        assert!(
            (s.centre.x - (2560.0 - 122.0)).abs() < 1.0,
            "{:?}",
            s.centre
        );
        assert!((s.centre.y - (1400.0 - 122.0)).abs() < 1.0);
        assert_eq!(s.expression, Expression::Repos);
    }

    #[test]
    fn flane_quand_il_ne_fait_rien_sans_sortir_de_l_ecran() {
        let mut c = cerveau(1.0);
        let mut e = entrees(0.0);
        e.inactif_s = 60.0;
        let depart = c.pas(&e).centre;
        let mut le_plus_loin: f32 = 0.0;
        let mut curieuse = false;
        avancer(&mut c, &mut e, 600.0, |s| {
            le_plus_loin = le_plus_loin.max(s.centre.distance(depart));
            curieuse |= s.expression == Expression::Curieuse;
            assert!(s.centre.x >= 110.0 && s.centre.x <= 2560.0 - 110.0);
            assert!(s.centre.y >= 110.0 && s.centre.y <= 1400.0 - 110.0);
        });
        assert!(le_plus_loin > 300.0, "elle n'a pas bougé : {le_plus_loin}");
        assert!(curieuse, "elle ne s'est jamais approchée du curseur");
    }

    #[test]
    fn montre_a_cote_sans_cacher() {
        let mut c = cerveau(0.5);
        let mut e = entrees(0.0);
        let zone = Rect::new(600.0, 300.0, 200.0, 40.0);
        c.montrer(
            Cible {
                zone,
                libelle: "le bouton".into(),
            },
            0.0,
            8.0,
        );
        let s = avancer(&mut c, &mut e, 4.0, |_| {});
        assert_eq!(s.expression, Expression::Montre);
        assert!(s.cible.is_some());
        // Arrivée près de la zone, sans la recouvrir.
        let d = s.centre.distance(zone.centre());
        assert!(d < 400.0, "trop loin : {d}");
        assert!(d > c.rayon(1.0) + 20.0, "elle cache la cible : {d}");
        // Elle regarde vers la cible.
        let vers = (zone.centre() - s.centre).unitaire();
        assert!(s.regard.unitaire().x * vers.x + s.regard.unitaire().y * vers.y > 0.9);
        // Puis la cible s'éteint.
        let s = avancer(&mut c, &mut e, 5.0, |_| {});
        assert!(s.cible.is_none());
    }

    #[test]
    fn dort_coffre_ferme_ou_personne() {
        let mut c = cerveau(0.5);
        let mut e = entrees(0.0);
        e.eveillee = false;
        assert_eq!(c.pas(&e).expression, Expression::Dort);
        e.eveillee = true;
        e.inactif_s = 3600.0;
        assert_eq!(c.pas(&e).expression, Expression::Dort);
        // Quelqu'un devant la caméra : elle se réveille.
        e.presence = true;
        assert_ne!(c.pas(&e).expression, Expression::Dort);
    }

    #[test]
    fn posee_par_jeremie_elle_y_reste() {
        let mut c = cerveau(0.5);
        let mut e = entrees(0.0);
        c.pas(&e);
        c.saisir(true, Some(Vec2::new(500.0, 500.0)), 0.0);
        c.suivre(Vec2::new(800.0, 600.0));
        c.saisir(false, Some(Vec2::new(800.0, 600.0)), 0.0);
        let s = avancer(&mut c, &mut e, 30.0, |_| {});
        assert!(s.centre.distance(Vec2::new(800.0, 600.0)) < 2.0);
        // Au bout d'un quart d'heure, elle s'en va (son coin, ou ailleurs d'elle-même).
        e.t = POSEE_S + 1.0;
        let s = avancer(&mut c, &mut e, 30.0, |_| {});
        assert!(
            s.centre.distance(Vec2::new(800.0, 600.0)) > 300.0,
            "{:?}",
            s.centre
        );
    }

    #[test]
    fn lumiere_change_tres_legerement_et_doucement() {
        let mut c = cerveau(0.5);
        let mut e = entrees(0.0);
        let s0 = c.pas(&e);
        e.activite = Activite::Parle;
        c.intriguer(1.0);
        // Juste après : à peine changé (lissage).
        e.t += 1.0 / 30.0;
        let s1 = c.pas(&e);
        assert!((s1.eclat - s0.eclat).abs() < 0.05);
        let s = avancer(&mut c, &mut e, 6.0, |s| {
            assert!(s.echelle >= 0.94 && s.echelle <= 1.06, "{}", s.echelle);
            assert!(s.chaleur >= -1.0 && s.chaleur <= 1.0);
        });
        assert!(
            s.eclat > 0.85 && s.chaleur > 0.3 && s.echelle > 1.02,
            "{s:?}"
        );
        // L'envie retombe.
        e.activite = Activite::Libre;
        let s = avancer(&mut c, &mut e, 120.0, |_| {});
        assert!(s.envie < 0.1 && (s.echelle - 1.0).abs() < 0.01, "{s:?}");
    }

    #[test]
    fn humeur_effort_et_moment_changent_la_lumiere() {
        let mut c = cerveau(0.5);
        let mut e = entrees(0.0);
        let repos = avancer(&mut c, &mut e, 10.0, |_| {});
        // Joyeuse et vive : plus chaude, rayons plus longs, plus vive.
        c.ressentir(1.0, 1.0, 1.0);
        let joie = avancer(&mut c, &mut e, 8.0, |_| {});
        assert!(joie.chaleur > repos.chaleur + 0.2, "{repos:?} {joie:?}");
        assert!(joie.rayons > repos.rayons && joie.vivacite > repos.vivacite);
        // Morose : plus froide et plus terne.
        c.ressentir(-1.0, 0.2, 1.0);
        let peine = avancer(&mut c, &mut e, 8.0, |_| {});
        assert!(peine.chaleur < repos.chaleur && peine.eclat < repos.eclat);
        // Gros effort : rayons et vivacité augmentent.
        let mut c = cerveau(0.5);
        let mut e = entrees(0.0);
        e.activite = Activite::Reflechit;
        let effort = avancer(&mut c, &mut e, 40.0, |_| {});
        assert!(effort.effort > 0.9 && effort.vivacite > 2.0, "{effort:?}");
        // La nuit : plus froide.
        let mut c = cerveau(0.5);
        let mut e = entrees(0.0);
        e.heure = 2.0;
        let nuit = avancer(&mut c, &mut e, 10.0, |_| {});
        assert!(nuit.chaleur < repos.chaleur - 0.15);
    }

    #[test]
    fn apparence_choisie_puis_retour_a_l_automatique() {
        let mut c = cerveau(0.5);
        let mut e = entrees(0.0);
        let auto = avancer(&mut c, &mut e, 10.0, |_| {});
        let a = Apparence {
            couleur: crate::apparence::lire_couleur("bleu"),
            nombre_rayons: Some(5),
            ..Apparence::default()
        };
        c.choisir_apparence(a, e.t, 60.0);
        // Un second choix complète le premier.
        c.choisir_apparence(
            Apparence {
                rayons: Some(1.5),
                ..Apparence::default()
            },
            e.t,
            60.0,
        );
        let s = avancer(&mut c, &mut e, 10.0, |_| {});
        assert!(s.couleur[2] > s.couleur[0], "{:?}", s.couleur);
        assert_eq!(s.nombre_rayons, 5);
        assert!((s.rayons - 1.5).abs() < 0.05);
        // Après la durée choisie, tout redevient automatique.
        let s = avancer(&mut c, &mut e, 70.0, |_| {});
        assert!(c.apparence_choisie().is_none());
        assert_eq!(s.nombre_rayons, auto.nombre_rayons);
        assert_eq!(s.couleur, auto.couleur);
    }

    #[test]
    fn va_ou_on_lui_demande_et_y_reste() {
        assert_eq!(
            Place::lire("en haut à gauche"),
            Some(Place::Fraction(0.0, 0.0))
        );
        assert_eq!(
            Place::lire("au milieu de l'écran"),
            Some(Place::Fraction(0.5, 0.5))
        );
        assert_eq!(Place::lire("en bas"), Some(Place::Fraction(0.5, 1.0)));
        assert_eq!(Place::lire("250, 750"), Some(Place::Fraction(0.25, 0.75)));
        assert_eq!(Place::lire("près de la souris"), Some(Place::Curseur));
        assert_eq!(Place::lire("ailleurs"), None);
        let mut c = cerveau(1.0);
        let mut e = entrees(0.0);
        e.inactif_s = 60.0; // il ne fait rien : d'habitude elle flânerait
        c.pas(&e);
        c.placer(Place::Fraction(0.0, 0.0), 0.0, 120.0);
        avancer(&mut c, &mut e, 100.0, |s| {
            if s.centre.distance(Vec2::new(122.0, 122.0)) < 2.0 {
                // une fois arrivée, elle ne repart pas
            }
        });
        let s = avancer(&mut c, &mut e, 10.0, |s| {
            assert!(
                s.centre.distance(Vec2::new(122.0, 122.0)) < 2.0,
                "{:?}",
                s.centre
            );
        });
        assert!(s.centre.x < 200.0);
        // Libérée, elle reprend sa vie.
        c.liberer();
        assert!(c.placement().is_none());
    }

    #[test]
    fn bat_au_rythme_de_sa_voix() {
        let mut c = cerveau(1.0);
        let mut e = entrees(0.0);
        c.pas(&e);
        // Syllabes : 120 ms de son, 80 ms de silence.
        let mut hauts = 0;
        let mut bas = 0;
        for i in 0..100 {
            e.t += 0.02;
            let dans_syllabe = (i % 10) < 6;
            e.voix = if dans_syllabe { 0.15 } else { 0.0 };
            let s = c.pas(&e);
            assert_eq!(s.expression, Expression::Parle);
            if i > 20 {
                if s.voix > 0.7 {
                    hauts += 1;
                }
                if s.voix < 0.3 {
                    bas += 1;
                }
            }
        }
        assert!(hauts > 10 && bas > 5, "hauts {hauts} bas {bas}");
        let forte = c.pas(&e).force;
        // Discrète : même rythme, quatre fois moins fort.
        let mut c2 = cerveau(1.0);
        let mut e2 = entrees(0.0);
        for i in 0..100 {
            e2.t += 0.02;
            e2.voix = if (i % 10) < 6 { 0.035 } else { 0.0 };
            c2.pas(&e2);
        }
        assert!(c2.pas(&e2).force < forte * 0.5);
        // La voix se tait : elle cesse de parler peu après.
        e.voix = 0.0;
        e.t += 1.0;
        assert_ne!(c.pas(&e).expression, Expression::Parle);
    }

    #[test]
    fn fait_un_geste_puis_revient() {
        let mut c = cerveau(1.0);
        let mut e = entrees(0.0);
        let s0 = avancer(&mut c, &mut e, 5.0, |_| {});
        let (g, _) = crate::geste::Geste::lire(
            r#"[{"x": -2, "eclat": 1, "couleur": "rose vif", "onde": true, "duree_s": 1.5},
                {"x": 0, "duree_s": 0.5}]"#,
        )
        .unwrap();
        c.jouer(g, e.t);
        let s1 = avancer(&mut c, &mut e, 1.2, |_| {});
        assert!(c.geste_en_cours());
        assert!(
            s1.centre.x < s0.centre.x - 50.0,
            "{:?} {:?}",
            s1.centre,
            s0.centre
        );
        assert!(s1.couleur[0] > s1.couleur[1] && s1.ondes == 1);
        let s2 = avancer(&mut c, &mut e, 4.0, |_| {});
        assert!(!c.geste_en_cours());
        assert!((s2.centre.x - s0.centre.x).abs() < 3.0);
    }

    #[test]
    fn voix_entre_ses_couleurs_de_base_ou_celle_qu_elle_choisit() {
        for (v, en) in [(1.0, 1.0), (0.0, 0.5), (-1.0, 0.0)] {
            let h = Humeur {
                valence: v,
                energie: en,
                ..Humeur::default()
            };
            let c = couleur_de_voix(&h);
            for k in 0..3 {
                let (lo, hi) = VOIX_DE_BASE
                    .iter()
                    .fold((255f32, 0f32), |(lo, hi), b| (lo.min(b[k]), hi.max(b[k])));
                assert!(c[k] >= lo - 0.01 && c[k] <= hi + 0.01, "{c:?}");
            }
        }
        let gaie = couleur_de_voix(&Humeur {
            valence: 1.0,
            energie: 1.0,
            ..Humeur::default()
        });
        assert_eq!(gaie, VOIX_DE_BASE[0]);
        // Elle choisit une autre couleur pour sa voix.
        let mut c = cerveau(1.0);
        let mut e = entrees(0.0);
        let a = Apparence {
            couleur_voix: Some([255, 180, 200]),
            ..Apparence::default()
        };
        c.choisir_apparence(a, 0.0, 600.0);
        e.voix = 0.1;
        let s = avancer(&mut c, &mut e, 8.0, |_| {});
        assert_eq!(s.expression, Expression::Parle);
        assert!(s.couleur[0] > 245 && s.couleur[1] < 190, "{:?}", s.couleur);
    }

    #[test]
    fn parle_et_bulle() {
        let mut c = cerveau(0.5);
        let mut e = entrees(0.0);
        e.activite = Activite::Parle;
        c.dire("Il manque une parenthèse.".into(), 0.0);
        let s = c.pas(&e);
        assert_eq!(s.expression, Expression::Parle);
        assert_eq!(s.bulle.as_deref(), Some("Il manque une parenthèse."));
        e.t = 30.0;
        assert!(c.pas(&e).bulle.is_none());
    }
}
