//! Registre des experts : quels adaptateurs LoRA existent, pour quel modèle de base,
//! avec quels scores, et lesquels sont actifs.
//!
//! Le registre est un fichier JSON (`<experts>/registre.json`) écrit de façon atomique
//! (fichier temporaire puis renommage) : une coupure de courant pendant la nuit ne
//! peut pas le corrompre. Il ne contient aucune donnée personnelle : noms, domaines,
//! scores et chemins seulement. Les versions remplacées restent sur le disque
//! (`historique`) pour pouvoir revenir en arrière.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

/// État d'un expert.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Statut {
    /// Entraîné, bat le modèle de base sur son banc : l'aiguilleur peut le choisir.
    Actif,
    /// Gardé mais pas utilisé (ne bat pas, ou plus, le modèle de base).
    EnSommeil,
    /// Retiré : plus jamais choisi ; ses fichiers peuvent être effacés.
    Retire,
}

/// Une version d'un expert (un fichier d'adaptateur et ses mesures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Version {
    pub numero: u32,
    /// Fichier `.gguf` de l'adaptateur.
    pub adaptateur: PathBuf,
    /// Score de cette version sur le banc du domaine (0 à 1).
    pub score: f64,
    /// Score du modèle de base seul sur le même banc, mesuré le même jour.
    pub score_base: f64,
    /// Exemples (vérifiés) vus à l'entraînement.
    pub exemples: usize,
    /// Date (AAAA-MM-JJ HH:MM).
    pub date: String,
    /// Ce qui a produit cette version (« création », « affinage », « fusion de … »).
    pub motif: String,
}

/// Un expert : un savoir-faire appris, attaché à un modèle de base précis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Expert {
    /// Identifiant stable (« code-python »).
    pub id: String,
    /// Domaine servi (sert à l'aiguilleur et au tri des exemples).
    pub domaine: String,
    /// Description en une phrase.
    pub description: String,
    /// Mots qui orientent l'aiguilleur vers cet expert.
    #[serde(default)]
    pub mots_cles: Vec<String>,
    /// Vecteur moyen (embedding) des questions d'entraînement, s'il est connu.
    #[serde(default)]
    pub centre: Option<Vec<f32>>,
    /// Modèle de base auquel l'adaptateur s'applique (nom de fichier GGUF).
    pub base: String,
    pub statut: Statut,
    /// Version en service puis les précédentes (la dernière de la liste est la plus récente).
    pub historique: Vec<Version>,
    /// Nombre de fois où l'aiguilleur l'a choisi.
    #[serde(default)]
    pub utilisations: u64,
    /// Dernière utilisation (AAAA-MM-JJ).
    #[serde(default)]
    pub derniere_utilisation: Option<String>,
}

impl Expert {
    /// Version en service.
    pub fn courante(&self) -> Option<&Version> {
        self.historique.last()
    }

    /// Gain de la version en service sur le modèle de base (peut être négatif).
    pub fn gain(&self) -> f64 {
        self.courante()
            .map(|v| v.score - v.score_base)
            .unwrap_or(0.0)
    }
}

/// Le registre complet.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Registre {
    pub experts: Vec<Expert>,
    /// Second niveau (E4B + ses experts) : par domaine, la dernière comparaison avec le
    /// cœur au même banc. Seulement dans le registre du second niveau.
    #[serde(default)]
    pub delegations: std::collections::BTreeMap<String, Delegation>,
    /// Journal des décisions (« 2026-12-17 03:10 code-python v3 gardé : 0.52 → 0.56 »).
    #[serde(default)]
    pub journal: Vec<String>,
}

/// Comparaison, sur un domaine, du second niveau (E4B + son expert) et du cœur (avec
/// son propre expert s'il en a un), au même banc.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Delegation {
    /// Expert du second niveau.
    pub expert: String,
    /// Score d'E4B + expert.
    pub score_second: f64,
    /// Score du cœur (+ son expert du domaine s'il en a un).
    pub score_coeur: f64,
    /// Exercices ou exemples du banc.
    pub n: usize,
    pub date: String,
}

impl Delegation {
    /// Marge exigée pour déléguer : le second niveau doit battre le cœur d'au moins 2
    /// points (le cœur reste le choix par défaut, il voit tout le contexte et les outils).
    pub const MARGE: f64 = 0.02;

    /// Le second niveau gagne-t-il ?
    pub fn deleguer(&self) -> bool {
        self.n > 0 && self.score_second >= self.score_coeur + Self::MARGE
    }
}

/// Nombre maximal de lignes gardées dans le journal du registre.
const JOURNAL_MAX: usize = 500;

impl Registre {
    /// Fichier du registre dans un dossier d'experts.
    pub fn chemin(dossier: &Path) -> PathBuf {
        dossier.join("registre.json")
    }

    /// Lit le registre (vide s'il n'existe pas encore).
    pub fn charger(dossier: &Path) -> Result<Self> {
        let f = Self::chemin(dossier);
        if !f.is_file() {
            return Ok(Self::default());
        }
        let t =
            std::fs::read_to_string(&f).with_context(|| format!("lecture de {}", f.display()))?;
        serde_json::from_str(&t).with_context(|| format!("registre illisible : {}", f.display()))
    }

    /// Écrit le registre de façon atomique.
    pub fn sauver(&self, dossier: &Path) -> Result<()> {
        std::fs::create_dir_all(dossier)?;
        let f = Self::chemin(dossier);
        let tmp = f.with_extension("json.part");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(&tmp, &f).with_context(|| format!("écriture de {}", f.display()))?;
        Ok(())
    }

    pub fn expert(&self, id: &str) -> Option<&Expert> {
        self.experts.iter().find(|e| e.id == id)
    }

    pub fn expert_mut(&mut self, id: &str) -> Option<&mut Expert> {
        self.experts.iter_mut().find(|e| e.id == id)
    }

    /// Experts utilisables avec ce modèle de base.
    pub fn actifs<'a>(&'a self, base: &'a str) -> impl Iterator<Item = &'a Expert> + 'a {
        self.experts
            .iter()
            .filter(move |e| e.statut == Statut::Actif && e.base == base)
    }

    /// Note une décision dans le journal.
    pub fn noter(&mut self, ligne: impl Into<String>) {
        let l = format!("{} {}", horodatage(), ligne.into());
        tracing::info!("{l}");
        self.journal.push(l);
        if self.journal.len() > JOURNAL_MAX {
            let trop = self.journal.len() - JOURNAL_MAX;
            self.journal.drain(..trop);
        }
    }

    /// Ajoute un nouvel expert (sa première version).
    pub fn creer(&mut self, mut expert: Expert, premiere: Version) -> Result<()> {
        if self.expert(&expert.id).is_some() {
            bail!("l'expert {} existe déjà", expert.id);
        }
        expert.statut = if premiere.score > premiere.score_base {
            Statut::Actif
        } else {
            Statut::EnSommeil
        };
        self.noter(format!(
            "création de {} ({}) : {:.3} contre {:.3} pour le modèle de base → {:?}",
            expert.id, expert.base, premiere.score, premiere.score_base, expert.statut
        ));
        expert.historique = vec![premiere];
        self.experts.push(expert);
        Ok(())
    }

    /// Ajoute une nouvelle version à un expert (déjà jugée meilleure par le banc).
    pub fn nouvelle_version(&mut self, id: &str, v: Version) -> Result<()> {
        let Some(e) = self.expert_mut(id) else {
            bail!("expert inconnu : {id}");
        };
        let avant = e.courante().map(|c| c.score).unwrap_or(0.0);
        e.statut = if v.score > v.score_base {
            Statut::Actif
        } else {
            Statut::EnSommeil
        };
        let ligne = format!(
            "{id} v{} gardé ({}) : {:.3} → {:.3} (modèle de base {:.3}) → {:?}",
            v.numero, v.motif, avant, v.score, v.score_base, e.statut
        );
        e.historique.push(v);
        self.noter(ligne);
        Ok(())
    }

    /// Revient à la version précédente d'un expert.
    pub fn revenir(&mut self, id: &str) -> Result<()> {
        let Some(e) = self.expert_mut(id) else {
            bail!("expert inconnu : {id}");
        };
        if e.historique.len() < 2 {
            bail!("{id} n'a pas de version précédente");
        }
        let v = e.historique.pop().expect("au moins deux versions");
        if e.statut != Statut::Retire {
            e.statut = if e.gain() > 0.0 {
                Statut::Actif
            } else {
                Statut::EnSommeil
            };
        }
        self.noter(format!(
            "{id} : retour de v{} à la version précédente",
            v.numero
        ));
        Ok(())
    }

    /// Retire un expert (il ne sera plus jamais choisi).
    pub fn retirer(&mut self, id: &str, motif: &str) -> Result<()> {
        let Some(e) = self.expert_mut(id) else {
            bail!("expert inconnu : {id}");
        };
        e.statut = Statut::Retire;
        self.noter(format!("{id} retiré : {motif}"));
        Ok(())
    }

    /// Compte une utilisation par l'aiguilleur.
    pub fn compter_utilisation(&mut self, id: &str, jour: &str) {
        if let Some(e) = self.expert_mut(id) {
            e.utilisations += 1;
            e.derniere_utilisation = Some(jour.to_owned());
        }
    }

    /// Prochain numéro de version d'un expert.
    pub fn prochain_numero(&self, id: &str) -> u32 {
        self.expert(id)
            .and_then(|e| e.historique.iter().map(|v| v.numero).max())
            .unwrap_or(0)
            + 1
    }
}

/// Date et heure locales (AAAA-MM-JJ HH:MM).
pub fn horodatage() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M").to_string()
}

/// Date locale (AAAA-MM-JJ).
pub fn aujourdhui() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn version(n: u32, score: f64, base: f64) -> Version {
        Version {
            numero: n,
            adaptateur: PathBuf::from(format!("code-v{n}.gguf")),
            score,
            score_base: base,
            exemples: 10,
            date: "2026-12-16 03:00".into(),
            motif: "essai".into(),
        }
    }

    pub(crate) fn expert(id: &str) -> Expert {
        Expert {
            id: id.into(),
            domaine: id.into(),
            description: String::new(),
            mots_cles: vec![],
            centre: None,
            base: "base.gguf".into(),
            statut: Statut::EnSommeil,
            historique: vec![],
            utilisations: 0,
            derniere_utilisation: None,
        }
    }

    #[test]
    fn cycle_de_vie() {
        let d = std::env::temp_dir().join(format!("embryon-reg-{}", std::process::id()));
        let mut r = Registre::charger(&d).unwrap();
        r.creer(expert("code"), version(1, 0.5, 0.4)).unwrap();
        assert!(r.creer(expert("code"), version(1, 0.5, 0.4)).is_err());
        assert_eq!(r.actifs("base.gguf").count(), 1);
        assert_eq!(r.actifs("autre.gguf").count(), 0);
        assert_eq!(r.prochain_numero("code"), 2);
        r.nouvelle_version("code", version(2, 0.3, 0.4)).unwrap();
        assert_eq!(r.expert("code").unwrap().statut, Statut::EnSommeil);
        r.revenir("code").unwrap();
        assert_eq!(r.expert("code").unwrap().courante().unwrap().numero, 1);
        r.retirer("code", "essai").unwrap();
        assert_eq!(r.actifs("base.gguf").count(), 0);
        r.sauver(&d).unwrap();
        let relu = Registre::charger(&d).unwrap();
        assert_eq!(relu, r);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn delegation_avec_marge() {
        let d = |a: f64, b: f64, n: usize| Delegation {
            expert: "code-python".into(),
            score_second: a,
            score_coeur: b,
            n,
            date: "2026-12-16".into(),
        };
        assert!(d(0.62, 0.58, 40).deleguer());
        assert!(!d(0.59, 0.58, 40).deleguer());
        assert!(!d(0.9, 0.1, 0).deleguer());
        let mut r = Registre::default();
        r.delegations.insert("code-python".into(), d(0.7, 0.5, 10));
        let j = serde_json::to_string(&r).unwrap();
        let r2: Registre = serde_json::from_str(&j).unwrap();
        assert!(r2.delegations["code-python"].deleguer());
        // Ancien registre sans délégations : lu quand même.
        let vieux: Registre = serde_json::from_str(r#"{"experts": []}"#).unwrap();
        assert!(vieux.delegations.is_empty());
    }
}
