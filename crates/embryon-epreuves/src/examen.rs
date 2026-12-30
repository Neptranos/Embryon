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
use crate::reflexion::Regle;

/// Réponse du modèle.
#[derive(Debug, Clone, Default)]
pub struct Reponse {
    pub texte: String,
    /// Jetons écrits, réflexion comprise.
    pub jetons: usize,
    /// Dont jetons de réflexion ; 0 si le moteur ne le dit pas.
    pub pensees: usize,
    /// Réflexion permise à cette question par la [règle](Regle).
    pub permise: usize,
    /// Secondes de calcul, lecture de la question comprise.
    pub duree: f64,
    /// Dont lecture de la question (et de son image) ; 0 si le moteur ne le dit pas.
    pub lecture: f64,
    /// Dont secondes où le moteur était à l'arrêt (carte mise en pause pour refroidir).
    pub pause: f64,
    /// Arrêtée par la limite de longueur.
    pub coupee: bool,
    /// Arrêtée parce qu'elle tournait en rond ; elle dit où elle bloque.
    pub doute: bool,
    /// Phrases où le modèle se reprend.
    pub hesitations: usize,
}

/// Dans quelles conditions le modèle répond. Deux modèles ne se départagent équitablement
/// qu'à conditions égales.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Conditions {
    /// Programme qui fait tourner le modèle.
    pub moteur: String,
    /// Tokens de réflexion permis par question (0 = réponse directe).
    pub reflexion: usize,
    /// Qui décide de s'en servir.
    #[serde(default, skip_serializing_if = "Regle::est_toujours")]
    pub regle: Regle,
    /// Taille du contexte.
    pub contexte: u32,
    /// 0 = toujours le mot le plus probable.
    pub temperature: f32,
    /// Réponses et raisonnements demandés en français.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub francais: bool,
    /// Hésitations permises avant d'arrêter une réponse qui tourne en rond.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doutes_max: Option<usize>,
}

/// Le modèle ne peut plus répondre à rien (programme arrêté, mémoire épuisée) : l'examen
/// s'interrompt et pourra reprendre. Toute autre erreur ne vaut que pour la question posée.
#[derive(Debug)]
pub struct Panne(pub String);

impl std::fmt::Display for Panne {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Panne {}

/// Le modèle interrogé.
pub trait Modele {
    /// Nom écrit dans le rapport (fichier du modèle, experts actifs).
    fn nom(&self) -> String;
    fn conditions(&self) -> Conditions;
    /// Longueur permise à cette réponse, réflexion comprise ; 0 si elle n'est pas connue.
    fn limite(&self, _: &Epreuve) -> usize {
        0
    }
    /// Une réponse à des outils s'écrit avec [`juge::ecrire_appels`].
    fn repondre(&mut self, e: &Epreuve) -> Result<Reponse>;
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
    #[serde(default)]
    pub conditions: Conditions,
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
    /// Heure où la question est posée (ISO 8601), à rapprocher des relevés de la carte.
    #[serde(default)]
    pub debut: String,
    /// Réponse coupée par la limite de longueur.
    #[serde(default)]
    pub coupee: bool,
    /// Arrêtée parce qu'elle tournait en rond.
    #[serde(default)]
    pub doute: bool,
    #[serde(default)]
    pub hesitations: usize,
    /// Longueur qui était permise ; 0 dans les journaux d'avant le 30/12.
    #[serde(default)]
    pub limite: usize,
    pub jetons: usize,
    /// Dont jetons de réflexion, et combien étaient permis à cette question ; 0 dans les
    /// journaux d'avant le 30/12.
    #[serde(default)]
    pub pensees: usize,
    #[serde(default)]
    pub permise: usize,
    pub duree: f64,
    #[serde(default)]
    pub lecture: f64,
    /// Secondes d'arrêt comprises dans `duree`.
    #[serde(default)]
    pub pause: f64,
    /// Réflexion permise, reprise de l'en-tête du passage.
    #[serde(skip)]
    pub reflexion: usize,
    pub reponse: String,
}

impl Resultat {
    /// Secondes de calcul, sans les pauses : ce que Jérémie attendrait pour cette réponse.
    pub fn calcul(&self) -> f64 {
        (self.duree - self.pause).max(0.0)
    }
}

/// Un examen lu dans son journal.
#[derive(Debug, Clone)]
pub struct Examen {
    pub entete: Entete,
    pub resultats: Vec<Resultat>,
}

impl Examen {
    /// Lit un journal, sans les réponses à des questions [périmées](banque::perimee). Une dernière ligne coupée (panne de courant) est ignorée, et la
    /// dernière ligne d'une épreuve l'emporte (note ajoutée après coup).
    pub fn lire(f: &Path) -> Result<Self> {
        let texte =
            std::fs::read_to_string(f).with_context(|| format!("lecture de {}", f.display()))?;
        let mut lignes = texte.lines();
        let entete: Entete = serde_json::from_str(lignes.next().unwrap_or(""))
            .with_context(|| format!("{} n'est pas un examen", f.display()))?;
        let mut v: BTreeMap<String, Resultat> = BTreeMap::new();
        for l in lignes {
            if let Ok(mut r) = serde_json::from_str::<Resultat>(l) {
                if !banque::perimee(&r.id) {
                    r.reflexion = entete.conditions.reflexion;
                    v.insert(r.id.clone(), r);
                }
            }
        }
        Ok(Self {
            entete,
            resultats: v.into_values().collect(),
        })
    }

    /// Réunit plusieurs passages d'un même modèle (familles posées en plusieurs fois). Une
    /// question reposée avec plus de réflexion remplace la première réponse.
    pub fn reunir(passages: Vec<Examen>) -> Result<Self> {
        let mut v = passages.into_iter();
        let mut e = v.next().context("aucun examen")?;
        for p in v {
            let memes = Conditions {
                reflexion: e.entete.conditions.reflexion,
                ..p.entete.conditions.clone()
            } == e.entete.conditions;
            if p.entete.modele != e.entete.modele || !memes {
                bail!(
                    "{} et {} ne sont pas le même modèle dans les mêmes conditions",
                    e.entete.modele,
                    p.entete.modele
                );
            }
            for r in p.resultats {
                match e.resultats.iter_mut().find(|x| x.id == r.id) {
                    Some(x) if r.reflexion > x.reflexion => *x = r,
                    Some(_) => {}
                    None => e.resultats.push(r),
                }
            }
        }
        Ok(e)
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
    // Ordre mélangé, le même à chaque fois : un examen arrêté en route garde un échantillon
    // équilibré, et deux examens arrêtés en route ont le plus d'épreuves en commun.
    v.sort_by_cached_key(|e| (melange(&e.id), e.id.clone()));
    Ok(v)
}

/// Rang d'une épreuve : une empreinte, stable d'une version de Rust à l'autre contrairement à
/// `Hash`. FNV seule donne des valeurs voisines à des noms voisins (« classeval-1 »,
/// « classeval-2 ») et regrouperait donc les familles ; le brassage final les disperse.
fn melange(id: &str) -> u64 {
    let mut h = banque::empreinte(id);
    h = (h ^ (h >> 33)).wrapping_mul(0xff51_afd7_ed55_8ccd);
    h = (h ^ (h >> 33)).wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    h ^ (h >> 33)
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

/// Passe (ou reprend) l'examen dont le journal est `fichier`. Passé `limite`, plus aucune
/// question n'est posée : le reste attend la prochaine fois.
#[allow(clippy::too_many_arguments)]
pub fn passer(
    modele: &mut dyn Modele,
    juge: &Juge,
    dossier: &Path,
    epreuves: &[Epreuve],
    composition: &Composition,
    fichier: &Path,
    limite: Option<Instant>,
    progres: &mut Progres<'_>,
) -> Result<Examen> {
    let (nom, conditions) = (modele.nom(), modele.conditions());
    let mut deja: HashSet<String> = HashSet::new();
    let mut a_revoir = Vec::new();
    if fichier.is_file() {
        let e = Examen::lire(fichier)?;
        if e.entete.composition != *composition
            || e.entete.modele != nom
            || e.entete.conditions != conditions
        {
            bail!(
                "{} est un autre examen ({}) : choisis un autre nom de fichier",
                fichier.display(),
                e.entete.modele
            );
        }
        // Une réponse coupée plus tôt que la limite d'aujourd'hui est reposée. Les autres
        // auraient été les mêmes : elles restent.
        a_revoir = e.resultats;
        a_revoir.retain(|r| {
            !r.coupee
                || epreuves
                    .iter()
                    .find(|e| e.id == r.id)
                    .is_none_or(|e| r.limite >= modele.limite(e))
        });
        deja.extend(a_revoir.iter().map(|r| r.id.clone()));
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
            conditions,
        })?;
    }
    // Un passage arrêté net n'a pas noté ses énigmes, et le juge a pu être corrigé depuis.
    revoir(juge, epreuves, a_revoir, &mut journal)?;
    noter_neufs(juge, dossier, epreuves, fichier, &mut journal)?;
    let reste: Vec<&Epreuve> = epreuves.iter().filter(|e| !deja.contains(&e.id)).collect();
    let debut = Instant::now();
    let mut reussies = 0;
    let mut faites = deja.len();
    for (i, e) in reste.iter().enumerate() {
        if limite.is_some_and(|l| Instant::now() >= l) {
            break;
        }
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
            debut: chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, false),
            coupee: false,
            doute: false,
            hesitations: 0,
            limite: modele.limite(e),
            jetons: 0,
            pensees: 0,
            permise: 0,
            duree: 0.0,
            lecture: 0.0,
            pause: 0.0,
            reflexion: modele.conditions().reflexion,
            reponse: String::new(),
        };
        match modele.repondre(e) {
            Ok(rep) => {
                r.coupee = rep.coupee;
                r.doute = rep.doute;
                r.hesitations = rep.hesitations;
                r.jetons = rep.jetons;
                r.pensees = rep.pensees;
                r.permise = rep.permise;
                r.duree = rep.duree;
                r.lecture = rep.lecture;
                r.pause = rep.pause;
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
            // Compter fausses les questions restantes fausserait la note.
            Err(x) if x.is::<Panne>() => {
                return Err(x.context(format!(
                    "examen interrompu après {faites} questions ; elles sont gardées, relance la \
                     même commande pour continuer"
                )));
            }
            Err(x) => {
                // Énoncé trop long pour le contexte, par exemple : raté, avec la raison.
                r.reussi = Some(false);
                r.raison = format!("pas de réponse : {x:#}");
            }
        }
        reussies += usize::from(r.reussi == Some(true));
        journal.ajouter(&r)?;
        faites += 1;
    }
    noter_neufs(juge, dossier, epreuves, fichier, &mut journal)?;
    progres(faites, epreuves.len(), reussies, 0.0);
    Examen::lire(fichier)
}

/// Énigmes neuves : notées ensemble, une seule exécution du correcteur.
fn noter_neufs(
    juge: &Juge,
    dossier: &Path,
    epreuves: &[Epreuve],
    fichier: &Path,
    journal: &mut Journal,
) -> Result<()> {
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
    Ok(())
}

/// Rejuge les réponses refusées qui se relisent sans rien exécuter. Une note changée est
/// ajoutée au journal, où la dernière ligne l'emporte.
fn revoir(
    juge: &Juge,
    epreuves: &[Epreuve],
    resultats: Vec<Resultat>,
    journal: &mut Journal,
) -> Result<()> {
    for mut r in resultats {
        if r.reussi != Some(false) || r.reponse.trim().is_empty() {
            continue;
        }
        let Some(e) = epreuves.iter().find(|e| e.id == r.id) else {
            continue;
        };
        if e.famille.code() || matches!(e.correction, Correction::Neuf { .. }) {
            continue;
        }
        let avant = (r.reussi, r.raison.clone());
        match juge.juger(e, &r.reponse)? {
            Avis::Juste => {
                r.reussi = Some(true);
                r.raison.clear();
            }
            Avis::Faux(x) | Avis::Triche(x) => r.raison = x,
        }
        if (r.reussi, &r.raison) != (avant.0, &avant.1) {
            journal.ajouter(&r)?;
        }
    }
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Un examen arrêté en route doit avoir touché à toutes les familles.
    #[test]
    fn familles_bien_melangees() {
        let mut v: Vec<(&str, String)> = Vec::new();
        for f in ["classeval", "gpqa", "langue", "contest", "bbeh-tache"] {
            v.extend((0..25).map(|i| (f, format!("{f}-{i}"))));
        }
        v.sort_by_key(|(_, id)| melange(id));
        for f in ["classeval", "gpqa", "langue", "contest", "bbeh-tache"] {
            let debut = v[..50].iter().filter(|(g, _)| *g == f).count();
            assert!((4..=17).contains(&debut), "{f} : {debut} sur 50");
        }
    }
}
