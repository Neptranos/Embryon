//! Ses objectifs d'apprentissage, côté application : carnet dans le coffre, barrière des
//! téléchargements, et la part de la nuit qu'elle leur consacre.
//!
//! **Barrière** : au départ, tout téléchargement passe par l'accord de Jérémie, données libres
//! comprises (décision du 26/12). Lui seul peut la lever, par `[evolution]
//! donnees_sans_accord` dans `embryon.toml`, qu'Embryon ne peut pas écrire : ses outils
//! n'écrivent que dans ses projets (chemins relatifs, voir [`crate::projets::chemin_sur`]) et
//! dans son coffre, et la configuration n'est lue que depuis le fichier. Les programmes et les
//! modèles demandent toujours son accord, quel que soit le réglage.
//!
//! Un objectif qui attend un accord ne se bloque pas : elle continue avec ce qu'elle a déjà
//! (lire, retenir, s'exercer sur d'autres jeux), et les demandes d'un même objectif sont
//! regroupées sur une seule carte.

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use anyhow::{bail, Result};
use embryon_core::Config;
use embryon_evolution::donnees::{self, Quantites, Recette};
use embryon_evolution::objectifs::{self, Objectif, Objectifs, Voie};
use embryon_evolution::registre::aujourdhui;
use embryon_evolution::sources::Reglage;
use embryon_memory::Memory;
use serde::{Deserialize, Serialize};
use serde_json::json;

use embryon_evolution::Generateur;

use crate::evolution::Seance;
use crate::outils::ToolOutput;

/// Clé coffre du carnet d'objectifs.
pub const META_OBJECTIFS: &str = "objectifs";
/// Clé coffre des téléchargements qui attendent l'accord de Jérémie.
pub const META_ATTENTE: &str = "telechargements_attente";
/// Script de téléchargement des données (PowerShell, Windows).
pub const SCRIPT: &str = include_str!("../../../scripts/windows/donnees.ps1");

/// Demandes dont Jérémie a déjà été prévenu.
const META_DITES: &str = "objectifs_demandes_dites";

/// Carnet d'objectifs.
pub fn charger(mem: &Memory) -> Objectifs {
    mem.meta(META_OBJECTIFS)
        .ok()
        .flatten()
        .and_then(|j| serde_json::from_str(&j).ok())
        .unwrap_or_default()
}

pub fn sauver(mem: &Memory, o: &Objectifs) -> Result<()> {
    mem.set_meta(META_OBJECTIFS, &serde_json::to_string(o)?)
}

/// Se donne un objectif (outil « apprendre » de la conversation, lacune constatée,
/// curiosité). `raison` : demande, projet, lacune ou curiosite. Rend l'identifiant.
pub fn proposer(mem: &Memory, sujet: &str, raison: &str, contexte: &str) -> Result<String> {
    if objectifs::vise_l_examen(sujet) {
        bail!("ce sujet vise des questions d'examen : jamais appris");
    }
    let mut o = charger(mem);
    let id = o.proposer(sujet, Objectifs::raison(raison), contexte, &aujourdhui());
    sauver(mem, &o)?;
    let _ = mem.journal_add("objectif", &format!("« {sujet} » ({raison})"));
    Ok(id)
}

/// Ce qu'on télécharge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Nature {
    /// Textes, exercices, images : rien qui s'exécute.
    Donnees,
    /// Un programme (interprète, compilateur, outil).
    Programme,
    /// Un modèle (poids).
    Modele,
}

/// Faut-il l'accord de Jérémie ? Toujours pour un programme ou un modèle ; pour des données,
/// tant qu'il n'a pas levé la barrière lui-même dans `embryon.toml`.
pub fn accord_requis(cfg: &Config, n: Nature) -> bool {
    match n {
        Nature::Donnees => !cfg.evolution.donnees_sans_accord,
        Nature::Programme | Nature::Modele => true,
    }
}

/// Une demande de téléchargement, en mots simples pour la carte d'accord.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Demande {
    /// Objectif qui en a besoin (les demandes d'un même objectif sont regroupées).
    pub objectif: String,
    pub nature: Nature,
    /// Quoi (nom du jeu).
    pub quoi: String,
    /// Pourquoi elle le veut.
    pub pourquoi: String,
    /// D'où (page lue).
    pub ou: String,
    pub licence: String,
    /// Taille estimée, en Mo.
    pub taille_mo: u64,
    /// Recette à appliquer une fois l'accord donné.
    pub recette: String,
}

impl Demande {
    pub fn risque(&self) -> &'static str {
        match self.nature {
            Nature::Donnees => {
                "Faible : du texte rangé dans L:\\Embryon, rien ne s'exécute. Les questions \
                 qui ressemblent à ses examens sont écartées."
            }
            Nature::Programme => {
                "Moyen : un programme, qui ne tourne que dans le bac à sable (ni Internet, ni tes fichiers)."
            }
            Nature::Modele => "Moyen : des poids de modèle, qui prennent de la place et de la mémoire.",
        }
    }
}

/// Titre et texte de la carte d'accord, pour un objectif (demandes regroupées).
pub fn carte(sujet: &str, demandes: &[Demande]) -> (String, String) {
    let titre = format!("Embryon voudrait télécharger de quoi apprendre : {sujet}");
    let mut t = String::new();
    for d in demandes {
        t.push_str(&format!(
            "• {} — {}\n  Pourquoi : {}\n  D'où : {}\n  Licence : {}\n  Taille : environ {} Mo\n  Risque : {}\n",
            d.quoi,
            match d.nature {
                Nature::Donnees => "données",
                Nature::Programme => "programme",
                Nature::Modele => "modèle",
            },
            d.pourquoi,
            d.ou,
            d.licence,
            d.taille_mo.max(1),
            d.risque()
        ));
    }
    t.push_str("Tant que tu n'as pas répondu, elle continue avec ce qu'elle a déjà.");
    (titre, t)
}

/// Demandes en attente.
pub fn en_attente(mem: &Memory) -> Vec<Demande> {
    mem.meta(META_ATTENTE)
        .ok()
        .flatten()
        .and_then(|j| serde_json::from_str(&j).ok())
        .unwrap_or_default()
}

/// Ajoute une demande (sans doublon). Rend vrai si elle est nouvelle.
pub fn demander(mem: &Memory, d: Demande) -> Result<bool> {
    let mut v = en_attente(mem);
    if v.iter().any(|x| x.recette == d.recette && x.quoi == d.quoi) {
        return Ok(false);
    }
    v.push(d);
    mem.set_meta(META_ATTENTE, &serde_json::to_string(&v)?)?;
    Ok(true)
}

/// Demandes regroupées par objectif : (objectif, sujet, demandes).
pub fn cartes_a_montrer(mem: &Memory) -> Vec<(String, String, Vec<Demande>)> {
    let o = charger(mem);
    let mut par: Vec<(String, String, Vec<Demande>)> = Vec::new();
    for d in en_attente(mem) {
        match par.iter_mut().find(|(id, _, _)| *id == d.objectif) {
            Some((_, _, v)) => v.push(d),
            None => {
                let sujet = o
                    .liste
                    .iter()
                    .find(|x| x.id == d.objectif)
                    .map_or_else(|| d.objectif.clone(), |x| x.sujet.clone());
                par.push((d.objectif.clone(), sujet, vec![d]));
            }
        }
    }
    par
}

/// Ce qu'il faut écrire dans l'argument `recette` de l'outil « apprendre ».
const FORMAT_RECETTE: &str = "Pour t'exercer en vérifiant tes réponses, cherche un jeu de \
questions-réponses à licence libre sur huggingface.co, lis sa page, puis rappelle apprendre avec \
le même sujet et recette = id = \"nom-court\"\nsujet = \"…\"\nlicence = \"lue sur la page\"\npage = \
\"adresse lue\"\ncontrole = \"nombre, texte ou choix\"\n[hf]\ndataset = \"auteur/jeu\"\nconfig = \
\"default\"\nsplit = \"train\"\nlignes = 2000\n[champs]\nquestion = \"nom du champ\"\nreponse = \
\"nom du champ\". Sans jeu, tu apprendras en lisant pendant tes moments calmes.";

impl Demande {
    /// La demande qu'il faut faire pour s'exercer avec cette recette.
    fn pour(o: &Objectif, r: &Recette) -> Self {
        Self {
            objectif: o.id.clone(),
            nature: Nature::Donnees,
            quoi: r.hf.dataset.clone(),
            pourquoi: format!("s'exercer sur « {} » ({})", o.sujet, o.contexte),
            ou: r.page.clone(),
            licence: r.licence.clone(),
            taille_mo: (r.hf.lignes as u64 * 2) / 1000,
            recette: r.id.clone(),
        }
    }
}

/// Outil « apprendre » : se donne un objectif (sans accord : rien ne sort ni n'entre), range la
/// recette rédigée, et montre à Jérémie la carte de ce qu'il faudrait télécharger.
pub fn outil(
    cfg: &Config,
    mem: &Memory,
    call: &embryon_llm::ToolCall,
    accord: &dyn Fn(&str, &str) -> bool,
) -> Result<ToolOutput> {
    let sujet = call.str("sujet").unwrap_or_default().trim();
    if sujet.is_empty() {
        bail!("sujet vide");
    }
    let id = proposer(
        mem,
        sujet,
        call.str("raison").unwrap_or("demande"),
        call.str("contexte").unwrap_or_default(),
    )?;
    if let Some(texte) = call.str("recette").filter(|t| !t.trim().is_empty()) {
        let r = enregistrer_recette(cfg, texte)?;
        let mut carnet = charger(mem);
        if let Some(o) = carnet.objectif(&id) {
            o.recette = Some(r.id.clone());
            if o.voies.is_empty() {
                o.voies = vec![Voie::Decouvrir, Voie::Retenir];
            }
            if !o.voies.contains(&Voie::Pratiquer) {
                o.voies.push(Voie::Pratiquer);
            }
            if o.mesure == objectifs::Mesure::Aucune {
                o.mesure = objectifs::Mesure::Reponses;
            }
            if !r.fichier(&cfg.evolution.exercices_dir).is_file() {
                demander(mem, Demande::pour(o, &r))?;
            }
        }
        sauver(mem, &carnet)?;
    }
    let mut faits = Vec::new();
    if let Some((_, sujet, demandes)) = cartes_a_montrer(mem).into_iter().find(|c| c.0 == id) {
        let libre = demandes.iter().all(|d| !accord_requis(cfg, d.nature));
        let (titre, texte) = carte(&sujet, &demandes);
        faits = repondre(cfg, mem, &id, libre || accord(&titre, &texte))?;
    }
    let a_une_recette = charger(mem)
        .objectif(&id)
        .is_some_and(|o| o.recette.is_some());
    Ok(ToolOutput::ok(
        format!("objectif noté : {sujet}"),
        json!({
            "statut": "objectif noté : tu y travailles pendant tes moments calmes et la nuit",
            "telechargements": faits,
            "suite": if a_une_recette { "" } else { FORMAT_RECETTE },
        }),
    ))
}

/// Note à joindre à un message quand un téléchargement attend l'accord de Jérémie (une fois par
/// demande).
pub fn note_a_dire(mem: &Memory) -> Option<String> {
    let cartes = cartes_a_montrer(mem);
    let etat = cartes
        .iter()
        .flat_map(|c| c.2.iter().map(|d| d.recette.clone()))
        .collect::<Vec<_>>()
        .join(",");
    if etat.is_empty() || mem.meta(META_DITES).ok().flatten().as_deref() == Some(&etat) {
        return None;
    }
    let _ = mem.set_meta(META_DITES, &etat);
    let sujets: Vec<&str> = cartes.iter().map(|c| c.1.as_str()).collect();
    Some(format!(
        "\n\n[Note pour toi, pas de Jérémie : pour continuer à apprendre {}, il te faut des \
         exercices à télécharger. Après ta réponse, dis-le-lui en une phrase. S'il est d'accord, \
         appelle apprendre avec ce sujet : une carte lui montrera quoi et d'où.]",
        sujets.join(", ")
    ))
}

/// Une recette rédigée par elle : contrôlée puis rangée (rien n'est téléchargé ici).
pub fn enregistrer_recette(cfg: &Config, texte: &str) -> Result<Recette> {
    let r = Recette::lire(texte, reglage(cfg))?;
    let d = cfg.evolution.exercices_dir.join(donnees::DOSSIER);
    std::fs::create_dir_all(&d)?;
    std::fs::write(d.join(format!("{}.toml", r.id)), toml::to_string(&r)?)?;
    Ok(r)
}

fn reglage(cfg: &Config) -> Reglage {
    Reglage {
        nc: cfg.evolution.licences_nc,
        nd: cfg.evolution.licences_nd,
    }
}

/// Réponse de Jérémie à la carte d'un objectif : oui → téléchargement de ses jeux de données,
/// non → demandes retirées (l'objectif continue sans).
pub fn repondre(cfg: &Config, mem: &Memory, objectif: &str, oui: bool) -> Result<Vec<String>> {
    let (miennes, autres): (Vec<Demande>, Vec<Demande>) = en_attente(mem)
        .into_iter()
        .partition(|d| d.objectif == objectif);
    mem.set_meta(META_ATTENTE, &serde_json::to_string(&autres)?)?;
    let mut lignes = Vec::new();
    let mut carnet = charger(mem);
    for d in miennes {
        if !oui {
            lignes.push(format!("{} : refusé, rien téléchargé", d.quoi));
            if let Some(o) = carnet.objectif(objectif) {
                o.journal
                    .push(format!("{} : Jérémie a refusé {}", aujourdhui(), d.quoi));
            }
            continue;
        }
        if d.nature != Nature::Donnees {
            lignes.push(format!(
                "{} : pas une donnée, passe par son installation à part",
                d.quoi
            ));
            continue;
        }
        let r = recettes(cfg).into_iter().find(|r| r.id == d.recette);
        match r.map(|r| telecharger(cfg, &r)) {
            Some(Ok(l)) => lignes.push(format!("{} : {l}", d.quoi)),
            Some(Err(e)) => lignes.push(format!("{} : échec ({e:#})", d.quoi)),
            None => lignes.push(format!("{} : recette introuvable", d.quoi)),
        }
    }
    sauver(mem, &carnet)?;
    Ok(lignes)
}

fn recettes(cfg: &Config) -> Vec<Recette> {
    donnees::recettes(&cfg.evolution.exercices_dir, reglage(cfg))
}

/// Lance `donnees.ps1` (données seulement, jamais de programme).
fn telecharger(cfg: &Config, r: &Recette) -> Result<String> {
    if !cfg!(windows) && std::env::var_os("EMBRYON_POWERSHELL").is_none() {
        bail!("le téléchargement se fait sous Windows (PowerShell)");
    }
    let sortie = r.fichier(&cfg.evolution.exercices_dir);
    let d = sortie.parent().map(PathBuf::from).unwrap_or_default();
    std::fs::create_dir_all(&d)?;
    let plan = json!({
        "sortie": sortie,
        "dataset": r.hf.dataset,
        "config": r.hf.config,
        "split": r.hf.split,
        "lignes": r.hf.lignes,
    });
    let plan_f = d.join(format!("{}.plan.json", r.id));
    std::fs::write(&plan_f, serde_json::to_string_pretty(&plan)?)?;
    let script = d.join("donnees.ps1");
    let mut octets = vec![0xEF, 0xBB, 0xBF];
    octets.extend(SCRIPT.trim_start_matches('\u{feff}').as_bytes());
    std::fs::write(&script, octets)?;
    let ps: PathBuf = std::env::var_os("EMBRYON_POWERSHELL")
        .map(PathBuf::from)
        .unwrap_or_else(|| "powershell.exe".into());
    let o = Command::new(ps)
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&script)
        .arg("-Plan")
        .arg(&plan_f)
        .output()?;
    let journal = String::from_utf8_lossy(&o.stdout).trim().to_string();
    if !o.status.success() {
        bail!("{}", String::from_utf8_lossy(&o.stderr).trim());
    }
    Ok(journal)
}

/// La part de la nuit consacrée à ses objectifs : plan s'il manque, puis pratique sur ses
/// jeux de données (réussites vérifiées → exemples de l'expert du domaine) et mesure sur son
/// examen à elle. Découvrir et retenir passent par la veille. Rend les lignes du rapport.
pub fn seance(s: &Seance<'_>, gen: &mut dyn Generateur, duree: Duration) -> Result<Vec<String>> {
    let Some(mem) = s.memoire else {
        return Ok(Vec::new());
    };
    let debut = Instant::now();
    let jour = aujourdhui();
    let mut carnet = charger(mem);
    let connues = recettes(s.cfg);
    let ids: Vec<String> = connues
        .iter()
        .map(|r| format!("{} ({})", r.id, r.sujet))
        .collect();
    let examen = embryon_evolution::decontamination::Index::examen(
        &s.cfg.evolution.exercices_dir.join("examen"),
    )
    .ok();
    let arret = || s.arret.load(Ordering::Relaxed) || debut.elapsed() > duree;
    let mut lignes = Vec::new();
    let minutes = (duree.as_secs() / 60) as u32;
    for (id, min) in carnet.repartir(minutes) {
        if arret() {
            break;
        }
        let fin_obj = Instant::now() + Duration::from_secs(min as u64 * 60);
        let Some(o) = carnet.objectif(&id) else {
            continue;
        };
        if o.voies.is_empty() {
            let invite = objectifs::invite_plan(o, &ids);
            let rep = gen.repondre(
                &invite,
                &[embryon_evolution::Message::user("Ton plan ?")],
                0.3,
                400,
            )?;
            if !objectifs::lire_plan(o, &rep) {
                o.journal
                    .push(format!("{jour} : plan illisible, je réessaierai"));
                continue;
            }
            lignes.push(format!(
                "Objectif « {} » : {}",
                o.sujet,
                o.journal.last().cloned().unwrap_or_default()
            ));
        }
        let pratique = o
            .voies
            .iter()
            .any(|v| matches!(v, Voie::Pratiquer | Voie::Entrainer));
        let Some(rid) = o.recette.clone().filter(|_| pratique) else {
            continue;
        };
        let Some(r) = connues.iter().find(|r| r.id == rid) else {
            o.journal
                .push(format!("{jour} : recette « {rid} » à écrire"));
            continue;
        };
        let fichier = r.fichier(&s.cfg.evolution.exercices_dir);
        let texte = match std::fs::read_to_string(&fichier) {
            Ok(t) => t,
            Err(_) => {
                let d = Demande::pour(o, r);
                if accord_requis(s.cfg, Nature::Donnees) {
                    if demander(mem, d)? {
                        o.journal.push(format!(
                            "{jour} : j'attends l'accord de Jérémie pour {}",
                            r.hf.dataset
                        ));
                    }
                } else if let Err(e) = telecharger(s.cfg, r) {
                    o.journal
                        .push(format!("{jour} : téléchargement raté ({e:#})"));
                }
                continue; // elle continue avec ce qu'elle a déjà
            }
        };
        let qs = donnees::questions(r, &texte, examen.as_ref());
        let domaine = if o.domaine.is_empty() {
            o.id.clone()
        } else {
            o.domaine.clone()
        };
        let stop = || arret() || Instant::now() > fin_obj;
        let b = donnees::seance(
            gen,
            r,
            &qs,
            &domaine,
            Quantites {
                pratique: 40,
                mesure: 30,
            },
            &jour,
            &stop,
        )?;
        let sujet = o.sujet.clone();
        let entrainer = o.voies.contains(&Voie::Entrainer);
        if entrainer {
            for e in &b.exemples {
                mem.add_exemple(&e.domaine, &serde_json::to_string(e)?, &e.date)?;
            }
        }
        let mut l = format!(
            "Objectif « {sujet} » : {} questions pratiquées, {} réussites vérifiées{}",
            b.pratiquees,
            b.exemples.len(),
            if entrainer { " pour son expert" } else { "" }
        );
        if let Some((score, n)) = b.mesure {
            l.push_str(&format!(
                ", {:.0} % à son examen ({n} questions)",
                score * 100.0
            ));
            if let Some(msg) = carnet.mesurer(&id, &jour, score, n) {
                l.push_str(&format!(" — {msg}"));
                let _ = mem.journal_add("objectif", &msg);
            }
        }
        lignes.push(l);
    }
    sauver(mem, &carnet)?;
    Ok(lignes)
}

/// Sujets à creuser pendant la veille : ses objectifs ouverts qui veulent découvrir ou
/// retenir (sujet, pourquoi, mots à chercher, identifiant).
pub fn sujets_de_veille(mem: &Memory) -> Vec<(String, String, String, String)> {
    charger(mem)
        .ouverts()
        .into_iter()
        .filter(|o| {
            o.voies.is_empty()
                || o.voies
                    .iter()
                    .any(|v| matches!(v, Voie::Decouvrir | Voie::Retenir))
        })
        .map(|o| {
            let r = if o.recherche.is_empty() {
                o.sujet.clone()
            } else {
                o.recherche.clone()
            };
            (
                o.sujet.clone(),
                format!("{:?} : {}", o.raison, o.contexte),
                r,
                o.id.clone(),
            )
        })
        .collect()
}

/// Après une fiche de veille sur un objectif : une découverte pure est close (ce qu'elle a lu
/// reste en mémoire, sans examen) ; sinon c'est noté et l'objectif continue.
pub fn fiche_rangee(mem: &Memory, id: &str, resume: &str) -> Result<()> {
    let mut c = charger(mem);
    let jour = aujourdhui();
    if let Some(o) = c.objectif(id) {
        if o.voies.iter().all(|v| *v == Voie::Decouvrir) && !o.voies.is_empty() {
            c.decouvert(id, &jour, resume);
        } else {
            o.journal.push(format!("{jour} : fiche rangée — {resume}"));
        }
    }
    sauver(mem, &c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn barriere_par_defaut_et_jamais_pour_programmes() {
        let mut cfg = Config::default();
        assert!(
            accord_requis(&cfg, Nature::Donnees),
            "au départ, tout passe par son accord"
        );
        assert!(accord_requis(&cfg, Nature::Programme));
        assert!(accord_requis(&cfg, Nature::Modele));
        cfg.evolution.donnees_sans_accord = true; // levée par Jérémie dans embryon.toml
        assert!(!accord_requis(&cfg, Nature::Donnees));
        assert!(accord_requis(&cfg, Nature::Programme));
        assert!(accord_requis(&cfg, Nature::Modele));
    }

    /// Embryon ne peut pas lever la barrière : ses outils n'écrivent que des chemins relatifs
    /// dans ses projets, le réglage n'existe que dans `embryon.toml`, et aucun code ne l'écrit.
    #[test]
    fn barriere_hors_de_portee_d_embryon() {
        for c in [
            "../embryon.toml",
            "../../config/embryon.toml",
            "L:/Embryon/embryon.toml",
            "/home/x/embryon.toml",
            "C:\\Users\\x\\AppData\\Roaming\\Embryon\\embryon.toml",
            "a/../../embryon.toml",
        ] {
            assert!(crate::projets::chemin_sur(c).is_err(), "{c}");
        }
        // Le réglage ne se lit que dans la configuration, jamais dans le coffre (qu'elle
        // écrit : charte, carnets, initiatives).
        let racine = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        // Nom écrit en deux morceaux pour que ce test ne se trouve pas lui-même.
        let cle = ["donnees_", "sans_accord"].concat();
        let (ecriture, chaine) = (format!("{cle} ="), format!("{cle}\""));
        let mut fautifs = Vec::new();
        for d in ["crates", "apps"] {
            for f in walk(&racine.join(d)) {
                let t = std::fs::read_to_string(&f).unwrap_or_default();
                for (i, l) in t.lines().enumerate() {
                    let l = l.trim();
                    let ecrit = l.contains(&ecriture) && !l.starts_with("//");
                    let permis = f.ends_with("config.rs") || l.contains("// levée par Jérémie");
                    if (ecrit || l.contains(&chaine)) && !permis {
                        fautifs.push(format!("{}:{}", f.display(), i + 1));
                    }
                }
            }
        }
        assert!(
            fautifs.is_empty(),
            "le réglage est écrit ailleurs : {fautifs:?}"
        );
    }

    fn walk(d: &std::path::Path) -> Vec<PathBuf> {
        let mut v = Vec::new();
        if let Ok(e) = std::fs::read_dir(d) {
            for x in e.flatten() {
                let p = x.path();
                if p.is_dir() {
                    if !p.ends_with("target") && !p.ends_with("node_modules") {
                        v.extend(walk(&p));
                    }
                } else if p.extension().is_some_and(|e| e == "rs" || e == "js") {
                    v.push(p);
                }
            }
        }
        v
    }

    /// L'outil note le sujet sans rien demander ; une recette passe par la carte, et un refus
    /// ne télécharge rien.
    #[test]
    fn l_outil_apprendre_demande_avant_de_telecharger() {
        let dir = tempfile::tempdir().unwrap();
        let (coffre, _) = embryon_memory::Vault::create(
            dir.path(),
            "mot de passe test",
            embryon_memory::KdfParams::insecure_for_tests(),
        )
        .unwrap();
        let mem = Memory::open(&coffre).unwrap();
        let mut cfg = Config::default();
        cfg.evolution.exercices_dir = dir.path().join("exercices");
        let appel = |recette: &str| embryon_llm::ToolCall {
            name: "apprendre".into(),
            args: serde_json::from_value(json!({
                "sujet": "les champignons", "raison": "demande", "recette": recette
            }))
            .unwrap(),
        };
        let vues = std::cell::Cell::new(0);
        let non = |_: &str, texte: &str| {
            assert!(texte.contains("mycologie/quiz"));
            vues.set(vues.get() + 1);
            false
        };
        outil(&cfg, &mem, &appel(""), &non).unwrap();
        assert_eq!(vues.get(), 0);
        let recette = "id = \"champignons\"\nsujet = \"les champignons\"\nlicence = \"MIT\"\n\
                       page = \"https://huggingface.co/datasets/mycologie/quiz\"\ncontrole = \"texte\"\n\
                       [hf]\ndataset = \"mycologie/quiz\"\n[champs]\nquestion = \"q\"\nreponse = \"r\"\n";
        outil(&cfg, &mem, &appel(recette), &non).unwrap();
        assert_eq!(vues.get(), 1);
        assert!(en_attente(&mem).is_empty());
        assert!(!cfg
            .evolution
            .exercices_dir
            .join("donnees/champignons.jsonl")
            .exists());
        let o = charger(&mem);
        assert_eq!(o.liste[0].recette.as_deref(), Some("champignons"));
    }

    #[test]
    fn carte_en_mots_simples() {
        let d = Demande {
            objectif: "calcul".into(),
            nature: Nature::Donnees,
            quoi: "openai/gsm8k".into(),
            pourquoi: "s'exercer au calcul".into(),
            ou: "https://huggingface.co/datasets/openai/gsm8k".into(),
            licence: "MIT".into(),
            taille_mo: 10,
            recette: "gsm".into(),
        };
        let (titre, t) = carte(
            "le calcul",
            &[
                d.clone(),
                Demande {
                    quoi: "autre".into(),
                    ..d
                },
            ],
        );
        assert!(titre.contains("le calcul"));
        for m in [
            "Pourquoi", "D'où", "Licence", "Taille", "Risque", "autre", "continue",
        ] {
            assert!(t.contains(m), "{m}");
        }
    }
}
