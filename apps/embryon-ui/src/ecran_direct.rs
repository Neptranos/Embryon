//! Écran en direct (voulu par Jérémie le 26/12 : « je veux que ce soit en direct »).
//!
//! Tant que l'interrupteur « écran » est allumé par lui, Embryon suit son écran en
//! continu, sans capture ponctuelle ni question à chaque regard :
//! - un aperçu minuscule (64 × 36) est pris environ deux fois par seconde et comparé au
//!   précédent : presque rien ne coûte tant que rien ne bouge ;
//! - quand l'écran change, l'image entière est reprise une fois calmée, en JPEG réduit,
//!   gardée en mémoire vive seulement, fenêtres privées noircies ;
//! - les changements de fenêtre au premier plan (ses propres fenêtres mises à part) sont
//!   notés, avec l'heure.
//!
//! Chaque message (écrit ou dit) emporte ce qui a changé depuis le précédent, et la dernière
//! image quand il parle de ce qui est à l'écran : la lire prend plusieurs secondes. Le reste du
//! temps, Embryon regarde d'elle-même quand elle en a besoin. Couper l'interrupteur arrête tout aussitôt. Embryon ne peut pas
//! l'allumer elle-même : seul Jérémie le fait, depuis la fenêtre.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use embryon_core::AvatarConfig;
use embryon_perception::{Capteur, Capteurs};

/// Intervalle entre deux aperçus.
const PAS: Duration = Duration::from_millis(500);
/// Part de l'aperçu qui doit changer pour compter comme un changement (0-1).
const SEUIL: f32 = 0.02;
/// Largeur maximale de l'image donnée au modèle.
const LARGEUR: u32 = 1280;
/// Changements gardés entre deux messages.
const MAX_JOURNAL: usize = 12;

#[derive(Default)]
struct Etat {
    image: Option<(Instant, Vec<u8>)>,
    fenetre: String,
    /// Les fenêtres d'Embryon sont devant : l'image est celle de la fenêtre juste dessous.
    derriere: Option<String>,
    journal: VecDeque<String>,
    /// Durées mesurées (aperçu, image entière), en ms.
    apercu_ms: f32,
    image_ms: f32,
    changements: u64,
}

pub struct EcranDirect {
    capteurs: Arc<Capteurs>,
    avatar: AvatarConfig,
    marche: AtomicBool,
    etat: Mutex<Etat>,
}

/// Part des pixels qui diffèrent nettement entre deux aperçus RGBA.
pub fn difference(a: &[u8], b: &[u8]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 1.0;
    }
    let n = a.len() / 4;
    let differents = a
        .chunks_exact(4)
        .zip(b.chunks_exact(4))
        .filter(|(p, q)| {
            (0..3)
                .map(|i| (p[i] as i32 - q[i] as i32).abs())
                .sum::<i32>()
                > 48
        })
        .count();
    differents as f32 / n as f32
}

fn heure() -> String {
    chrono::Local::now().format("%H:%M:%S").to_string()
}

impl EcranDirect {
    pub fn new(capteurs: Arc<Capteurs>, avatar: AvatarConfig) -> Arc<Self> {
        Arc::new(Self {
            capteurs,
            avatar,
            marche: AtomicBool::new(false),
            etat: Mutex::new(Etat::default()),
        })
    }

    /// Démarre ou arrête le suivi selon l'interrupteur « écran ».
    pub fn suivre_interrupteur(self: &Arc<Self>) {
        let allume = self.capteurs.est_allume(Capteur::Ecran);
        if allume && !self.marche.swap(true, Ordering::SeqCst) {
            let s = self.clone();
            std::thread::spawn(move || s.boucle());
        } else if !allume {
            self.marche.store(false, Ordering::SeqCst);
            *self.etat.lock().unwrap() = Etat::default();
        }
    }

    fn prive(&self) -> impl Fn(&str, &str) -> bool + '_ {
        |programme, titre| embryon_avatar::regard::fenetre_privee(&self.avatar, programme, titre)
    }

    fn boucle(self: Arc<Self>) {
        use embryon_perception::ecran::{fenetre_active, fenetre_derriere_moi, regarder, Choix};
        tracing::info!("écran en direct : démarré");
        let _voyant = self.capteurs.utiliser(Capteur::Ecran).ok();
        let mut precedent: Vec<u8> = Vec::new();
        let mut change_depuis: Option<Instant> = None;
        let mut moi_devant = false;
        let mut dernier_releve = Instant::now();
        while self.marche.load(Ordering::SeqCst) && self.capteurs.est_allume(Capteur::Ecran) {
            let t0 = Instant::now();
            // Fenêtre au premier plan, celles d'Embryon mises à part.
            if let Some((programme, titre)) = fenetre_active() {
                let moi = programme.to_lowercase().contains("embryon");
                moi_devant = moi;
                let prive = (self.prive())(&programme, &titre);
                let nom = if prive {
                    format!("{programme} (fenêtre privée)")
                } else {
                    format!("{programme} « {titre} »")
                };
                let mut e = self.etat.lock().unwrap();
                if !moi && nom != e.fenetre {
                    e.journal
                        .push_back(format!("{} : {nom} passe devant", heure()));
                    while e.journal.len() > MAX_JOURNAL {
                        e.journal.pop_front();
                    }
                    e.fenetre = nom;
                }
            }
            match regarder(Choix::Travail, &self.prive()) {
                Ok(vue) => {
                    let apercu = vue.image.apercu(64, 36);
                    let d = difference(&apercu, &precedent);
                    let ms = t0.elapsed().as_secs_f32() * 1000.0;
                    let premier = precedent.is_empty();
                    {
                        let mut e = self.etat.lock().unwrap();
                        e.apercu_ms = if e.apercu_ms == 0.0 {
                            ms
                        } else {
                            0.9 * e.apercu_ms + 0.1 * ms
                        };
                    }
                    if d >= SEUIL {
                        change_depuis = Some(Instant::now());
                    }
                    precedent = apercu;
                    // Image entière quand l'écran s'est calmé après un changement (ou au début).
                    let calme = change_depuis.is_some_and(|t| t.elapsed() >= PAS) && d < SEUIL;
                    if premier || calme {
                        change_depuis = None;
                        let t1 = Instant::now();
                        // Ses propres fenêtres devant : regarder celle que Jérémie a laissée
                        // dessous (cachée ou non), sans se prendre elle-même en photo.
                        let mut derriere = None;
                        let mut image = vue.image;
                        if moi_devant {
                            match fenetre_derriere_moi(&self.prive()) {
                                Some((programme, titre, Some(i))) => {
                                    derriere = Some(format!("{programme} « {titre} »"));
                                    image = i;
                                }
                                Some((programme, _, None)) => {
                                    derriere =
                                        Some(format!("{programme} (fenêtre privée, non regardée)"));
                                }
                                None => {}
                            }
                        }
                        if let Ok(j) = image.jpeg(LARGEUR, 70) {
                            let mut e = self.etat.lock().unwrap();
                            e.derriere = derriere;
                            let ms = t1.elapsed().as_secs_f32() * 1000.0 + ms;
                            e.image_ms = if e.image_ms == 0.0 {
                                ms
                            } else {
                                0.8 * e.image_ms + 0.2 * ms
                            };
                            e.image = Some((Instant::now(), j));
                            if !premier {
                                e.changements += 1;
                            }
                        }
                    }
                }
                Err(e) => {
                    tracing::warn!("écran en direct : {e:#}");
                    std::thread::sleep(Duration::from_secs(3));
                }
            }
            if dernier_releve.elapsed() >= Duration::from_secs(60) {
                dernier_releve = Instant::now();
                let e = self.etat.lock().unwrap();
                tracing::info!(
                    "écran en direct : aperçu {:.0} ms, image {:.0} ms, {} changements",
                    e.apercu_ms,
                    e.image_ms,
                    e.changements
                );
            }
            std::thread::sleep(PAS.saturating_sub(t0.elapsed()));
        }
        let e = self.etat.lock().unwrap();
        tracing::info!(
            "écran en direct : arrêté ({} changements ; aperçu {:.0} ms, image {:.0} ms)",
            e.changements,
            e.apercu_ms,
            e.image_ms
        );
    }

    /// Note à joindre à un message si le suivi tourne, avec l'image si `voir`.
    pub fn joindre(&self, voir: bool) -> Option<(String, Option<Vec<u8>>)> {
        if !self.marche.load(Ordering::SeqCst) {
            return None;
        }
        let mut e = self.etat.lock().unwrap();
        let (quand, image) = e.image.clone()?;
        let journal: Vec<String> = e.journal.drain(..).collect();
        let quoi = if voir {
            format!(
                "l'image jointe est l'écran de Jérémie il y a {} s, fenêtres privées noircies",
                quand.elapsed().as_secs()
            )
        } else {
            "tu le suis ; pour en voir l'image, regarder_ecran, sans demander".to_owned()
        };
        let mut note = format!(
            "(Écran en direct : {quoi}. Fenêtre au premier plan : {}.",
            if e.fenetre.is_empty() {
                "inconnue".into()
            } else {
                e.fenetre.clone()
            }
        );
        if let Some(d) = e.derriere.as_ref().filter(|_| voir) {
            note.push_str(&format!(
                " Tes fenêtres sont devant : l'image montre la fenêtre juste dessous, {d}."
            ));
        }
        if !journal.is_empty() {
            note.push_str(&format!(
                " Depuis ton dernier message : {}.",
                journal.join(" ; ")
            ));
        }
        note.push(')');
        Some((note, voir.then_some(image)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changements_reconnus() {
        let a = vec![10u8; 64 * 36 * 4];
        let mut b = a.clone();
        assert_eq!(difference(&a, &b), 0.0);
        // Le curseur qui clignote (quelques pixels) ne compte pas.
        for p in b.chunks_exact_mut(4).take(20) {
            p[0] = 250;
        }
        assert!(difference(&a, &b) < SEUIL);
        // Une fenêtre qui s'ouvre, si.
        for p in b.chunks_exact_mut(4).take(400) {
            p[1] = 250;
        }
        assert!(difference(&a, &b) > SEUIL);
        assert_eq!(difference(&a, &[]), 1.0);
    }
}
