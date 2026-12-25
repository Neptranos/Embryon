//! Passer l'examen : une réponse par épreuve, notée aussitôt et écrite dans un journal.
//! Après une coupure, on relance la même commande : elle reprend où elle s'était arrêtée.

use std::collections::{BTreeMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::banque::{self, Correction, Epreuve, Famille};
use crate::juge::{self, Avis, Juge};
use crate::neufs;

/// Réponse du modèle.
#[derive(Debug, Clone, Default)]
pub struct Reponse {
    pub texte: String,
    pub jetons: usize,
    /// Secondes de calcul.
    pub duree: f64,
}

/// Le modèle interrogé.
pub trait Modele {
    /// Nom écrit dans le rapport (fichier du modèle, experts actifs).
    fn nom(&self) -> String;
    fn repondre(&mut self, famille: Famille, consigne: &str) -> Result<Reponse>;
}

/// Composition d'un examen. Deux examens de même composition sont comparables.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Composition {
    /// Épreuves gardées par famille (0 = toutes).
    pub par_famille: usize,
    /// Énigmes neuves : graine et nombre par genre.
    pub graine: u64,
    pub par_genre: usize,
    pub familles: Vec<String>,
}

/// Première ligne du journal.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entete {
    pub modele: String,
    pub date: String,
    pub composition: Composition,
}

/// Une ligne du journal par épreuve.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Resultat {
    pub id: String,
    pub famille: String,
    pub niveau: i32,
    /// `None` : énigme neuve pas encore notée.
    pub reussi: Option<bool>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub raison: String,
    #[serde(default)]
    pub triche: bool,
    /// Réponse coupée par la limite de longueur.
    #[serde(default)]
    pub coupee: bool,
    pub jetons: usize,
    pub duree: f64,
    pub reponse: String,
}

/// Un examen lu dans son journal.
#[derive(Debug, Clone)]
pub struct Examen {
    pub entete: Entete,
    pub resultats: Vec<Resultat>,
}

impl Examen {
    /// Lit un journal. Une dernière ligne coupée (panne de courant) est ignorée, et la
    /// dernière ligne d'une épreuve l'emporte (note ajoutée après coup).
    pub fn lire(f: &Path) -> Result<Self> {
        let texte =
            std::fs::read_to_string(f).with_context(|| format!("lecture de {}", f.display()))?;
        let mut lignes = texte.lines();
        let entete = serde_json::from_str(lignes.next().unwrap_or(""))
            .with_context(|| format!("{} n'est pas un examen", f.display()))?;
        let mut v: BTreeMap<String, Resultat> = BTreeMap::new();
        for l in lignes {
            if let Ok(r) = serde_json::from_str::<Resultat>(l) {
                v.insert(r.id.clone(), r);
            }
        }
        Ok(Self {
            entete,
            resultats: v.into_values().collect(),
        })
    }

    /// Résultats d'une famille.
    pub fn famille(&self, f: Famille) -> impl Iterator<Item = &Resultat> {
        self.resultats.iter().filter(move |r| r.famille == f.id())
    }
}

/// Rassemble les épreuves d'une composition. `absences` reçoit ce qui manque.
pub fn composer(
    juge: &Juge,
    dossier: &Path,
    c: &Composition,
    absences: &mut Vec<String>,
) -> Result<Vec<Epreuve>> {
    let mut v = Vec::new();
    for id in &c.familles {
        let Some(f) = Famille::depuis_id(id) else {
            bail!("famille d'épreuves inconnue : {id}");
        };
        let mut e = if f == Famille::Neufs {
            if neufs::disponible(dossier) {
                neufs::fabriquer(juge.python(), dossier, c.graine, c.par_genre)?
            } else {
                Vec::new()
            }
        } else {
            banque::charger(dossier, f)?
        };
        if !juge.rust_disponible() {
            let avant = e.len();
            e.retain(|e| {
                !matches!(
                    e.correction,
                    Correction::TestsRust { .. } | Correction::EntreeSortie { rust: true, .. }
                )
            });
            if e.len() < avant {
                absences.push(format!(
                    "{} : {} épreuves en Rust retirées (cible wasm32-wasip1 absente)",
                    f.nom(),
                    avant - e.len()
                ));
            }
        }
        if e.is_empty() {
            absences.push(format!("{} : aucune épreuve installée", f.nom()));
        }
        let n = if c.par_famille == 0 {
            e.len()
        } else {
            c.par_famille
        };
        v.extend(embryon_evolution::code::echantillon(&e, n));
    }
    Ok(v)
}

/// Journal ouvert en ajout ; chaque ligne est poussée sur le disque.
struct Journal(std::fs::File);

impl Journal {
    fn ajouter(&mut self, ligne: &impl Serialize) -> Result<()> {
        let mut s = serde_json::to_string(ligne)?;
        s.push('\n');
        self.0.write_all(s.as_bytes())?;
        self.0.sync_data()?;
        Ok(())
    }
}

/// Avancement : (épreuves faites, total, réussies, secondes restantes estimées).
pub type Progres<'a> = dyn FnMut(usize, usize, usize, f64) + 'a;

/// Passe (ou reprend) l'examen dont le journal est `fichier`.
pub fn passer(
    modele: &mut dyn Modele,
    juge: &Juge,
    dossier: &Path,
    epreuves: &[Epreuve],
    composition: &Composition,
    fichier: &Path,
    progres: &mut Progres<'_>,
) -> Result<Examen> {
    let nom = modele.nom();
    let mut deja: HashSet<String> = HashSet::new();
    if fichier.is_file() {
        let e = Examen::lire(fichier)?;
        if e.entete.composition != *composition || e.entete.modele != nom {
            bail!(
                "{} est un autre examen ({}) : choisis un autre nom de fichier",
                fichier.display(),
                e.entete.modele
            );
        }
        deja.extend(e.resultats.into_iter().map(|r| r.id));
        // Ligne coupée par une panne : on repart sur une ligne neuve.
        if !std::fs::read(fichier)?.ends_with(b"\n") {
            std::fs::OpenOptions::new()
                .append(true)
                .open(fichier)?
                .write_all(b"\n")?;
        }
    }
    let nouveau = !fichier.is_file();
    let mut journal = Journal(
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(fichier)?,
    );
    if nouveau {
        journal.ajouter(&Entete {
            modele: nom,
            date: chrono::Local::now().format("%d/%m/%Y %H:%M").to_string(),
            composition: composition.clone(),
        })?;
    }
    let reste: Vec<&Epreuve> = epreuves.iter().filter(|e| !deja.contains(&e.id)).collect();
    let debut = Instant::now();
    let mut reussies = 0;
    for (i, e) in reste.iter().enumerate() {
        let par_epreuve = debut.elapsed().as_secs_f64() / i.max(1) as f64;
        progres(
            deja.len() + i,
            epreuves.len(),
            reussies,
            par_epreuve * (reste.len() - i) as f64,
        );
        let mut r = Resultat {
            id: e.id.clone(),
            famille: e.famille.id().into(),
            niveau: e.niveau,
            reussi: None,
            raison: String::new(),
            triche: false,
            coupee: false,
            jetons: 0,
            duree: 0.0,
            reponse: String::new(),
        };
        match modele.repondre(e.famille, &e.consigne) {
            Ok(rep) => {
                r.coupee = juge::coupee(e.famille, rep.jetons);
                r.jetons = rep.jetons;
                r.duree = rep.duree;
                if !matches!(e.correction, Correction::Neuf { .. }) {
                    match juge.juger(e, &rep.texte)? {
                        Avis::Juste => r.reussi = Some(true),
                        Avis::Faux(x) => {
                            r.reussi = Some(false);
                            r.raison = x;
                        }
                        Avis::Triche(x) => {
                            r.reussi = Some(false);
                            r.triche = true;
                            r.raison = x;
                        }
                    }
                }
                r.reponse = rep.texte;
            }
            Err(x) => {
                // Énoncé trop long pour le contexte, par exemple : raté, avec la raison.
                r.reussi = Some(false);
                r.raison = format!("pas de réponse : {x:#}");
            }
        }
        reussies += usize::from(r.reussi == Some(true));
        journal.ajouter(&r)?;
    }
    // Énigmes neuves : notées ensemble, une seule exécution du correcteur.
    let e = Examen::lire(fichier)?;
    let a_noter: Vec<Resultat> = e
        .resultats
        .into_iter()
        .filter(|r| r.reussi.is_none())
        .collect();
    let lot: Vec<(&Epreuve, String)> = a_noter
        .iter()
        .filter_map(|r| {
            epreuves
                .iter()
                .find(|e| e.id == r.id)
                .map(|e| (e, juge::reponse_balisee(&r.reponse)))
        })
        .collect();
    let notes = neufs::noter(juge.python(), dossier, &lot)?;
    for mut r in a_noter {
        if let Some(n) = notes.get(&r.id) {
            r.reussi = Some(*n);
            journal.ajouter(&r)?;
        }
    }
    progres(epreuves.len(), epreuves.len(), reussies, 0.0);
    Examen::lire(fichier)
}

/// Examens déjà passés, du plus ancien au plus récent (le nom commence par la date).
pub fn precedents(dossier: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dossier)
        .into_iter()
        .flatten()
        .flatten()
        .map(|f| f.path())
        .filter(|f| {
            f.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("examen_") && n.ends_with(".jsonl"))
        })
        .collect();
    v.sort();
    v
}
