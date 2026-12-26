//! Tâches de fond et veilles confiées par Jérémie (« surveille tel sujet chaque jour »,
//! « dis-moi quand une nouvelle version de llama.cpp sort »). Embryon les garde dans
//! son coffre et s'en occupe seule pendant les temps calmes, en lecture seule sur le
//! web ; elle ne le dérange que s'il y a du nouveau.

use chrono::{DateTime, Duration, Local, NaiveDateTime, TimeZone};
use serde::{Deserialize, Serialize};

/// Fréquence d'une tâche.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Frequence {
    /// Une seule fois (dès que possible).
    UneFois,
    /// Toutes les N heures (1 au moins).
    Heures(u32),
    Quotidienne,
    Hebdomadaire,
}

impl Frequence {
    /// Lit « une_fois », « quotidienne », « hebdomadaire », « toutes les 6 heures »…
    pub fn lire(s: &str) -> Option<Self> {
        let t = s.trim().to_lowercase();
        if t.contains("une") && t.contains("fois") || t == "une_fois" || t == "maintenant" {
            return Some(Self::UneFois);
        }
        if t.contains("semaine") || t.starts_with("hebdo") {
            return Some(Self::Hebdomadaire);
        }
        if t.contains("heure") || t.ends_with('h') {
            let n: u32 = t
                .split(|c: char| !c.is_ascii_digit())
                .find_map(|x| x.parse().ok())
                .unwrap_or(1);
            return Some(Self::Heures(n.clamp(1, 168)));
        }
        if t.contains("jour") || t.starts_with("quotid") {
            return Some(Self::Quotidienne);
        }
        None
    }

    fn pas(self) -> Option<Duration> {
        match self {
            Self::UneFois => None,
            Self::Heures(n) => Some(Duration::hours(n.max(1) as i64)),
            Self::Quotidienne => Some(Duration::days(1)),
            Self::Hebdomadaire => Some(Duration::weeks(1)),
        }
    }

    pub fn decrire(self) -> String {
        match self {
            Self::UneFois => "une fois".into(),
            Self::Heures(n) => format!("toutes les {n} h"),
            Self::Quotidienne => "chaque jour".into(),
            Self::Hebdomadaire => "chaque semaine".into(),
        }
    }
}

/// Une tâche confiée.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tache {
    pub id: u32,
    /// Ce que Jérémie a demandé, avec ses mots.
    pub consigne: String,
    pub frequence: Frequence,
    /// Prochaine exécution (heure locale, `AAAA-MM-JJ HH:MM`).
    pub prochaine: String,
    /// Dernier résultat (pour ne signaler que le nouveau).
    #[serde(default)]
    pub dernier_resultat: String,
    #[serde(default)]
    pub derniere_fois: Option<String>,
    pub creee: String,
    /// Échecs de suite (site injoignable…).
    #[serde(default)]
    pub echecs: u32,
}

/// Échecs de suite avant de renoncer.
pub const ECHECS_MAX: u32 = 4;

const FORMAT: &str = "%Y-%m-%d %H:%M";

fn lire_date(s: &str) -> Option<DateTime<Local>> {
    NaiveDateTime::parse_from_str(s, FORMAT)
        .ok()
        .and_then(|n| Local.from_local_datetime(&n).earliest())
}

/// Les tâches (gardées en JSON dans le coffre).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Taches {
    pub liste: Vec<Tache>,
}

impl Taches {
    /// Ajoute une tâche ; rend son numéro.
    pub fn ajouter(
        &mut self,
        consigne: &str,
        frequence: Frequence,
        maintenant: DateTime<Local>,
    ) -> u32 {
        let id = self.liste.iter().map(|t| t.id).max().unwrap_or(0) + 1;
        self.liste.push(Tache {
            id,
            consigne: consigne.trim().to_owned(),
            frequence,
            prochaine: maintenant.format(FORMAT).to_string(),
            dernier_resultat: String::new(),
            derniere_fois: None,
            creee: maintenant.format(FORMAT).to_string(),
            echecs: 0,
        });
        id
    }

    pub fn annuler(&mut self, id: u32) -> bool {
        let n = self.liste.len();
        self.liste.retain(|t| t.id != id);
        self.liste.len() != n
    }

    /// Prochaine tâche à faire maintenant.
    pub fn due(&self, maintenant: DateTime<Local>) -> Option<Tache> {
        self.liste
            .iter()
            .filter(|t| lire_date(&t.prochaine).is_none_or(|d| d <= maintenant))
            .min_by(|a, b| a.prochaine.cmp(&b.prochaine))
            .cloned()
    }

    /// Note le résultat et replanifie (une tâche « une fois » est retirée).
    pub fn faite(&mut self, id: u32, resultat: &str, maintenant: DateTime<Local>) {
        let Some(i) = self.liste.iter().position(|t| t.id == id) else {
            return;
        };
        match self.liste[i].frequence.pas() {
            None => {
                self.liste.remove(i);
            }
            Some(pas) => {
                let t = &mut self.liste[i];
                t.prochaine = (maintenant + pas).format(FORMAT).to_string();
                t.echecs = 0;
                t.derniere_fois = Some(maintenant.format(FORMAT).to_string());
                if !resultat.trim().is_empty() {
                    t.dernier_resultat = resultat.trim().to_owned();
                }
            }
        }
    }

    /// Note un échec : nouvel essai après 15 min, puis 1 h, puis 4 h. Au quatrième, rend
    /// vrai : la tâche « une fois » est abandonnée, les autres attendent leur prochain tour.
    pub fn echouee(&mut self, id: u32, maintenant: DateTime<Local>) -> bool {
        let Some(i) = self.liste.iter().position(|t| t.id == id) else {
            return false;
        };
        let t = &mut self.liste[i];
        t.echecs += 1;
        if t.echecs < ECHECS_MAX {
            let attente = Duration::minutes(15 * 4i64.pow(t.echecs - 1));
            t.prochaine = (maintenant + attente).format(FORMAT).to_string();
            return false;
        }
        match t.frequence.pas() {
            None => {
                self.liste.remove(i);
            }
            Some(pas) => {
                t.echecs = 0;
                t.prochaine = (maintenant + pas).format(FORMAT).to_string();
            }
        }
        true
    }

    /// Liste lisible.
    pub fn decrire(&self) -> String {
        if self.liste.is_empty() {
            return "aucune tâche en cours".into();
        }
        self.liste
            .iter()
            .map(|t| {
                format!(
                    "n° {} : {} ({}, prochaine fois : {})",
                    t.id,
                    t.consigne,
                    t.frequence.decrire(),
                    t.prochaine
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// Réponse qui signifie « rien de nouveau ».
pub const RIEN: &str = "RIEN DE NOUVEAU";

/// Consigne d'exécution d'une tâche.
pub fn consigne(t: &Tache) -> String {
    let mut c = format!(
        "Tâche confiée par Jérémie ({}) : {}\n",
        t.frequence.decrire(),
        t.consigne
    );
    if !t.dernier_resultat.is_empty() {
        c.push_str(&format!(
            "\nCe que tu lui avais rapporté la dernière fois ({}) :\n{}\n",
            t.derniere_fois.as_deref().unwrap_or("?"),
            t.dernier_resultat
        ));
    }
    c.push_str(&format!(
        "\nFais-la avec tes outils de lecture. Puis réponds par un court compte rendu pour Jérémie \
         (ce qui est nouveau ou ce qu'il a demandé, avec les adresses des sources). S'il n'y a rien \
         de nouveau depuis la dernière fois, réponds seulement « {RIEN} »."
    ));
    c
}

/// Le compte rendu à transmettre (`None` = rien de nouveau).
pub fn compte_rendu(reponse: &str) -> Option<String> {
    let r = reponse.trim();
    if r.is_empty() || r.to_uppercase().starts_with(RIEN) {
        return None;
    }
    Some(r.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(s: &str) -> DateTime<Local> {
        lire_date(s).unwrap()
    }

    #[test]
    fn frequences() {
        assert_eq!(Frequence::lire("chaque jour"), Some(Frequence::Quotidienne));
        assert_eq!(Frequence::lire("quotidienne"), Some(Frequence::Quotidienne));
        assert_eq!(
            Frequence::lire("toutes les 6 heures"),
            Some(Frequence::Heures(6))
        );
        assert_eq!(
            Frequence::lire("hebdomadaire"),
            Some(Frequence::Hebdomadaire)
        );
        assert_eq!(Frequence::lire("une fois"), Some(Frequence::UneFois));
        assert_eq!(Frequence::lire("parfois"), None);
    }

    #[test]
    fn echecs_espaces_puis_abandon() {
        let mut t = Taches::default();
        let une = t.ajouter("x", Frequence::UneFois, a("2026-12-16 10:00"));
        let jour = t.ajouter("y", Frequence::Quotidienne, a("2026-12-16 10:00"));
        for prochaine in ["10:15", "11:00", "14:00"] {
            assert!(!t.echouee(une, a("2026-12-16 10:00")));
            assert!(t.liste[0].prochaine.ends_with(prochaine));
        }
        assert!(t.echouee(une, a("2026-12-16 10:00")));
        assert_eq!(t.liste.len(), 1);
        for _ in 0..3 {
            assert!(!t.echouee(jour, a("2026-12-16 10:00")));
        }
        assert!(t.echouee(jour, a("2026-12-16 10:00")));
        assert_eq!(t.liste[0].prochaine, "2026-12-17 10:00");
    }

    #[test]
    fn cycle() {
        let mut t = Taches::default();
        let id = t.ajouter(
            "Surveille les sorties de llama.cpp",
            Frequence::Quotidienne,
            a("2026-12-16 10:00"),
        );
        let une = t.ajouter(
            "Cherche le prix d'un ampli",
            Frequence::UneFois,
            a("2026-12-16 10:05"),
        );
        assert_eq!(t.due(a("2026-12-16 10:10")).unwrap().id, id);
        t.faite(id, "b4500 sortie", a("2026-12-16 10:10"));
        assert_eq!(t.liste[0].prochaine, "2026-12-17 10:10");
        assert_eq!(t.due(a("2026-12-16 10:11")).unwrap().id, une);
        t.faite(une, "x", a("2026-12-16 10:12"));
        assert_eq!(t.liste.len(), 1);
        assert!(t.due(a("2026-12-16 23:00")).is_none());
        assert!(consigne(t.due(a("2026-12-17 11:00")).as_ref().unwrap()).contains("b4500"));
        // Rien de nouveau : le dernier résultat reste.
        t.faite(id, "", a("2026-12-17 11:00"));
        assert_eq!(t.liste[0].dernier_resultat, "b4500 sortie");
        assert!(t.annuler(id) && !t.annuler(id));
        assert_eq!(compte_rendu("Rien de nouveau."), None);
        assert!(compte_rendu("Nouvelle version b4600 : https://…").is_some());
    }
}
