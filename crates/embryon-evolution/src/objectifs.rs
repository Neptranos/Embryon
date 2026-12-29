//! Objectifs d'apprentissage : un seul mécanisme pour apprendre **n'importe quel sujet**,
//! d'elle-même ou à la demande, pour n'importe quelle raison.
//!
//! Un objectif dit quoi (le sujet), pourquoi (Jérémie l'a demandé, un projet en a besoin, elle
//! a constaté une lacune, ou simple curiosité), comment elle s'y prend (découvrir, retenir,
//! pratiquer, entraîner un expert) et comment elle saura qu'elle progresse. C'est elle qui
//! choisit la façon d'apprendre ([`lire_plan`]) ; le code ne fait que tenir le carnet, borner
//! et appliquer les règles :
//! - découvrir et retenir n'ont pas besoin d'examen : ce qu'elle a lu reste en mémoire ;
//! - entraîner un expert demande une vérification (tests exécutés, réponses exactes, avis de
//!   Jérémie), mesurée sur un petit examen à elle, tiré à part et jamais appris ;
//! - un objectif demandé par Jérémie n'est jamais abandonné sans le lui dire.
//!
//! Les cas déjà écrits (apprendre un langage, veille, sources libres, initiatives) deviennent
//! des objectifs comme les autres.

use serde::{Deserialize, Serialize};

/// Pourquoi elle apprend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Raison {
    /// Jérémie l'a demandé.
    Demande,
    /// Un projet en cours en a besoin.
    Projet,
    /// Elle a constaté une lacune (échecs, 👎, question restée sans bonne réponse).
    Lacune,
    /// Curiosité, découverte sans but précis.
    Curiosite,
}

impl Raison {
    /// Poids dans le partage du temps.
    pub fn poids(self) -> f64 {
        match self {
            Raison::Demande => 4.0,
            Raison::Projet => 3.0,
            Raison::Lacune => 2.0,
            Raison::Curiosite => 1.0,
        }
    }

    fn lire(s: &str) -> Raison {
        match s.trim().to_lowercase().as_str() {
            "demande" => Raison::Demande,
            "projet" => Raison::Projet,
            "lacune" => Raison::Lacune,
            _ => Raison::Curiosite,
        }
    }
}

/// Façon d'apprendre (elle peut en combiner plusieurs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Voie {
    /// Explorer, lire, se faire une idée : aucune mesure n'est nécessaire.
    Decouvrir,
    /// Fiches sourcées dans la base de savoir, retrouvées au besoin.
    Retenir,
    /// S'exercer sur des exercices vérifiés (sans entraîner).
    Pratiquer,
    /// Entraîner un expert sur ses réussites vérifiées.
    Entrainer,
}

/// Comment elle vérifie ses progrès.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mesure {
    /// Pas de mesure : découverte ou savoir à consulter.
    Aucune,
    /// Programmes exécutés contre des tests.
    Tests,
    /// Réponses exactes (nombre, mot, choix) tirées d'un jeu de données libre.
    Reponses,
    /// Avis de Jérémie (👍/👎, corrections).
    Avis,
}

/// Où en est l'objectif.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Etat {
    /// Elle y travaille.
    Ouvert,
    /// Atteint (ou découverte faite).
    Acquis,
    /// Laissé de côté, avec la raison.
    Abandonne,
}

/// Un point de mesure sur son examen à elle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Point {
    /// AAAA-MM-JJ.
    pub jour: String,
    /// Part de réussite (0 à 1).
    pub score: f64,
    /// Nombre de questions.
    pub n: usize,
}

/// Un objectif d'apprentissage.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Objectif {
    /// Identifiant stable (tiré du sujet).
    pub id: String,
    /// Le sujet, en clair.
    pub sujet: String,
    /// Pourquoi.
    pub raison: Raison,
    /// Le détail du pourquoi (« il en a parlé hier », « pour son projet de serre »…).
    pub contexte: String,
    /// Comment elle s'y prend (vide tant qu'elle n'a pas fait son plan).
    #[serde(default)]
    pub voies: Vec<Voie>,
    /// Comment elle mesure.
    #[serde(default = "aucune")]
    pub mesure: Mesure,
    /// Mots à chercher sur le web (sans détail personnel).
    #[serde(default)]
    pub recherche: String,
    /// Recette de données qui lui sert d'exercices (voir [`crate::donnees`]).
    #[serde(default)]
    pub recette: Option<String>,
    /// Domaine de l'expert, s'il y en a un (libre : n'importe quel sujet).
    #[serde(default)]
    pub domaine: String,
    /// État.
    pub etat: Etat,
    /// Mesures sur son examen à elle.
    #[serde(default)]
    pub points: Vec<Point>,
    /// Ce qu'elle a fait, décidé, et pourquoi (plus récent en dernier).
    #[serde(default)]
    pub journal: Vec<String>,
    /// Créé le (AAAA-MM-JJ).
    pub cree: String,
}

fn aucune() -> Mesure {
    Mesure::Aucune
}

/// Identifiant d'un sujet : minuscules sans accents, mots joints par des tirets.
pub fn identifiant(sujet: &str) -> String {
    let plie: String = sujet
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c if c.is_alphanumeric() => c,
            _ => ' ',
        })
        .collect();
    plie.split_whitespace()
        .take(8)
        .collect::<Vec<_>>()
        .join("-")
}

/// Les objectifs (clé coffre `objectifs`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Objectifs {
    /// Tous, ouverts ou non.
    pub liste: Vec<Objectif>,
}

/// Plan écrit par Embryon pour un objectif.
#[derive(Debug, Default, Deserialize)]
struct PlanBrut {
    #[serde(default)]
    voies: Vec<String>,
    #[serde(default)]
    mesure: String,
    #[serde(default)]
    recherche: String,
    #[serde(default)]
    recette: Option<String>,
    #[serde(default)]
    pourquoi: String,
}

/// Lit le plan qu'Embryon a écrit (JSON) et l'applique à l'objectif. Règle : entraîner un
/// expert sans moyen de vérifier n'est pas permis ; elle pratique ou retient alors à la place.
pub fn lire_plan(o: &mut Objectif, reponse: &str) -> bool {
    let Some(j) = crate::objet_json(reponse) else {
        return false;
    };
    let Ok(p) = serde_json::from_str::<PlanBrut>(j) else {
        return false;
    };
    let mut voies: Vec<Voie> = p
        .voies
        .iter()
        .filter_map(|v| match v.trim().to_lowercase().as_str() {
            "decouvrir" | "découvrir" => Some(Voie::Decouvrir),
            "retenir" => Some(Voie::Retenir),
            "pratiquer" => Some(Voie::Pratiquer),
            "entrainer" | "entraîner" => Some(Voie::Entrainer),
            _ => None,
        })
        .collect();
    voies.dedup();
    if voies.is_empty() {
        voies.push(Voie::Decouvrir);
    }
    let mesure = match p.mesure.trim().to_lowercase().as_str() {
        "tests" => Mesure::Tests,
        "reponses" | "réponses" => Mesure::Reponses,
        "avis" => Mesure::Avis,
        _ => Mesure::Aucune,
    };
    let mut note = format!("plan : {} ; {}", noms(&voies), p.pourquoi.trim());
    if mesure == Mesure::Aucune && voies.contains(&Voie::Entrainer) {
        voies.retain(|v| *v != Voie::Entrainer);
        if !voies.contains(&Voie::Retenir) {
            voies.push(Voie::Retenir);
        }
        note.push_str(" (pas d'expert sans moyen de vérifier : retenu en mémoire à la place)");
    }
    o.voies = voies;
    o.mesure = mesure;
    o.recherche = p.recherche.trim().chars().take(160).collect();
    o.recette = p
        .recette
        .filter(|r| !r.trim().is_empty())
        .map(|r| identifiant(&r));
    if o.voies.contains(&Voie::Entrainer) && o.domaine.is_empty() {
        o.domaine = o.id.clone();
    }
    o.journal.push(note);
    true
}

fn noms(v: &[Voie]) -> String {
    v.iter()
        .map(|v| match v {
            Voie::Decouvrir => "découvrir",
            Voie::Retenir => "retenir",
            Voie::Pratiquer => "pratiquer",
            Voie::Entrainer => "entraîner un expert",
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Invite pour qu'Embryon fasse le plan d'un objectif.
pub fn invite_plan(o: &Objectif, recettes: &[String]) -> String {
    format!(
        "Tu es Embryon. Tu veux apprendre : « {} » (raison : {:?}, {}).\n\
Choisis librement comment : découvrir (explorer sans but précis, rien à mesurer), retenir \
(fiches sourcées à consulter), pratiquer (exercices vérifiés), entraîner (un expert, seulement \
si tu peux vérifier tes réponses). Choisis comment tu sauras que tu progresses : tests \
(programmes exécutés), reponses (réponses exactes d'un jeu de données libre), avis (de Jérémie) \
ou aucune. Recettes de données déjà connues : {}.\n\
Réponds seulement par un objet JSON : {{\"voies\":[\"…\"], \"mesure\":\"…\", \"recherche\":\"mots \
à chercher, sans détail personnel\", \"recette\":\"identifiant ou vide\", \"pourquoi\":\"une phrase\"}}",
        o.sujet,
        o.raison,
        o.contexte,
        if recettes.is_empty() { "aucune".into() } else { recettes.join(", ") }
    )
}

/// Pente minimale (gain de score) pour juger qu'elle progresse.
pub const GAIN_MIN: f64 = 0.05;
/// Score à partir duquel l'objectif est atteint.
pub const ACQUIS: f64 = 0.85;

impl Objectifs {
    /// Ajoute un objectif (ou ravive celui du même sujet). Renvoie son identifiant.
    pub fn proposer(&mut self, sujet: &str, raison: Raison, contexte: &str, jour: &str) -> String {
        let id = identifiant(sujet);
        if let Some(o) = self.liste.iter_mut().find(|o| o.id == id) {
            // Une raison plus forte l'emporte ; un objectif fermé est rouvert si on le redemande.
            if raison < o.raison {
                o.raison = raison;
            }
            if o.etat != Etat::Ouvert && raison <= Raison::Lacune {
                o.etat = Etat::Ouvert;
                o.journal
                    .push(format!("{jour} : rouvert ({raison:?} : {contexte})"));
            }
            return id;
        }
        self.liste.push(Objectif {
            id: id.clone(),
            sujet: sujet.trim().chars().take(120).collect(),
            raison,
            contexte: contexte.trim().chars().take(300).collect(),
            voies: Vec::new(),
            mesure: Mesure::Aucune,
            recherche: String::new(),
            recette: None,
            domaine: String::new(),
            etat: Etat::Ouvert,
            points: Vec::new(),
            journal: vec![format!("{jour} : proposé ({raison:?})")],
            cree: jour.to_string(),
        });
        id
    }

    /// Lit une raison écrite par le modèle.
    pub fn raison(s: &str) -> Raison {
        Raison::lire(s)
    }

    /// L'objectif `id`.
    pub fn objectif(&mut self, id: &str) -> Option<&mut Objectif> {
        self.liste.iter_mut().find(|o| o.id == id)
    }

    /// Ouverts, du plus prioritaire au moins prioritaire (raison, puis ancienneté).
    pub fn ouverts(&self) -> Vec<&Objectif> {
        let mut v: Vec<&Objectif> = self
            .liste
            .iter()
            .filter(|o| o.etat == Etat::Ouvert)
            .collect();
        v.sort_by(|a, b| a.raison.cmp(&b.raison).then(a.cree.cmp(&b.cree)));
        v
    }

    /// Partage `minutes` entre les objectifs ouverts selon leur raison (au moins 5 min chacun,
    /// les moins prioritaires sautés s'il n'y a pas assez de temps).
    pub fn repartir(&self, minutes: u32) -> Vec<(String, u32)> {
        let ouverts = self.ouverts();
        let mut pris = Vec::new();
        let mut reste = ouverts.as_slice();
        while !reste.is_empty() {
            let total: f64 = reste.iter().map(|o| o.raison.poids()).sum();
            let parts: Vec<u32> = reste
                .iter()
                .map(|o| (minutes as f64 * o.raison.poids() / total).floor() as u32)
                .collect();
            if parts.iter().all(|p| *p >= 5) {
                pris = reste
                    .iter()
                    .zip(parts)
                    .map(|(o, p)| (o.id.clone(), p))
                    .collect();
                break;
            }
            reste = &reste[..reste.len() - 1];
        }
        pris
    }

    /// Note une mesure sur son examen à elle, puis décide : atteint, on continue, ou abandon
    /// (trois mesures sans progrès). Un objectif demandé par Jérémie n'est jamais abandonné
    /// d'office : il reste ouvert et la décision lui est signalée. Renvoie la phrase à lui dire,
    /// s'il y en a une.
    pub fn mesurer(&mut self, id: &str, jour: &str, score: f64, n: usize) -> Option<String> {
        let o = self.objectif(id)?;
        o.points.push(Point {
            jour: jour.into(),
            score: score.clamp(0.0, 1.0),
            n,
        });
        let k = o.points.len();
        if score >= ACQUIS && n >= 10 {
            o.etat = Etat::Acquis;
            o.journal.push(format!(
                "{jour} : atteint ({:.0} % sur {n} questions)",
                score * 100.0
            ));
            return Some(format!(
                "J'ai atteint mon objectif « {} » ({:.0} %).",
                o.sujet,
                score * 100.0
            ));
        }
        if k >= 3 {
            let debut = o.points[k - 3].score;
            if score - debut < GAIN_MIN {
                if o.raison == Raison::Demande {
                    o.journal
                        .push(format!("{jour} : plus de progrès, je le lui signale"));
                    return Some(format!(
                        "Je ne progresse plus sur « {} » ({:.0} %) : veux-tu que je change de méthode ou que j'arrête ?",
                        o.sujet,
                        score * 100.0
                    ));
                }
                o.etat = Etat::Abandonne;
                o.journal.push(format!(
                    "{jour} : abandonné, pas de progrès sur trois mesures ({:.0} % → {:.0} %)",
                    debut * 100.0,
                    score * 100.0
                ));
            }
        }
        None
    }

    /// Ferme une découverte (aucune mesure) : ce qu'elle a lu reste dans sa mémoire.
    pub fn decouvert(&mut self, id: &str, jour: &str, resume: &str) {
        if let Some(o) = self.objectif(id) {
            o.etat = Etat::Acquis;
            o.journal
                .push(format!("{jour} : découvert — {}", resume.trim()));
        }
    }

    /// Résumé pour l'invite (ses objectifs ouverts et où elle en est).
    pub fn resume(&self) -> String {
        let mut s = String::new();
        for o in self.ouverts() {
            let dernier = o
                .points
                .last()
                .map(|p| format!(", {:.0} %", p.score * 100.0))
                .unwrap_or_default();
            s.push_str(&format!(
                "- {} ({:?}{dernier}) : {}\n",
                o.sujet, o.raison, o.contexte
            ));
        }
        s
    }
}

/// Garde-fou : un objectif ne doit jamais viser les questions d'examen.
pub fn vise_l_examen(texte: &str) -> bool {
    let t = texte.to_lowercase();
    ["humaneval", "mbpp", "examen d'embryon", "exercices/examen"]
        .iter()
        .any(|m| t.contains(m))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_choisi_par_elle() {
        let mut o = Objectifs::default();
        let id = o.proposer(
            "Les serres bioclimatiques",
            Raison::Projet,
            "son projet de jardin",
            "2026-12-26",
        );
        assert_eq!(id, "les-serres-bioclimatiques");
        let ob = o.objectif(&id).unwrap();
        assert!(lire_plan(
            ob,
            r#"{"voies":["decouvrir","retenir","entrainer"],"mesure":"aucune","recherche":"serre bioclimatique principes","pourquoi":"savoir à consulter"}"#
        ));
        assert_eq!(
            ob.voies,
            vec![Voie::Decouvrir, Voie::Retenir],
            "pas d'expert sans vérification"
        );
        assert!(ob.journal.last().unwrap().contains("pas d'expert"));
        let id2 = o.proposer(
            "Arithmétique mentale",
            Raison::Lacune,
            "erreurs de calcul",
            "2026-12-26",
        );
        let ob = o.objectif(&id2).unwrap();
        assert!(lire_plan(
            ob,
            r#"{"voies":["pratiquer","entraîner"],"mesure":"réponses","recette":"GSM8K","pourquoi":"vérifiable"}"#
        ));
        assert_eq!(ob.mesure, Mesure::Reponses);
        assert_eq!(ob.domaine, "arithmetique-mentale");
        assert_eq!(ob.recette.as_deref(), Some("gsm8k"));
    }

    #[test]
    fn garder_ou_abandonner() {
        let mut o = Objectifs::default();
        let a = o.proposer("Géométrie", Raison::Curiosite, "", "2026-12-20");
        let b = o.proposer(
            "Rust async",
            Raison::Demande,
            "il l'a demandé",
            "2026-12-21",
        );
        for (j, s) in [("21", 0.40), ("22", 0.42), ("23", 0.43)] {
            o.mesurer(&a, &format!("2026-12-{j}"), s, 20);
        }
        assert_eq!(o.objectif(&a).unwrap().etat, Etat::Abandonne);
        let mut dit = None;
        for (j, s) in [("21", 0.5), ("22", 0.5), ("23", 0.52)] {
            dit = o.mesurer(&b, &format!("2026-12-{j}"), s, 20);
        }
        assert_eq!(
            o.objectif(&b).unwrap().etat,
            Etat::Ouvert,
            "sa demande n'est jamais abandonnée seule"
        );
        assert!(dit.unwrap().contains("veux-tu"));
        assert!(o
            .mesurer(&b, "2026-12-24", 0.9, 20)
            .unwrap()
            .contains("atteint"));
        // Redemandé : rouvert.
        o.proposer(
            "géométrie",
            Raison::Demande,
            "il en a reparlé",
            "2026-12-25",
        );
        assert_eq!(o.objectif(&a).unwrap().etat, Etat::Ouvert);
        assert_eq!(o.objectif(&a).unwrap().raison, Raison::Demande);
    }

    #[test]
    fn partage_du_temps() {
        let mut o = Objectifs::default();
        o.proposer("a", Raison::Curiosite, "", "2026-12-20");
        o.proposer("b", Raison::Demande, "", "2026-12-21");
        o.proposer("c", Raison::Lacune, "", "2026-12-22");
        let p = o.repartir(70);
        assert_eq!(p[0].0, "b");
        assert_eq!(p.iter().map(|x| x.1).sum::<u32>(), 70);
        let p = o.repartir(12);
        assert_eq!(p.len(), 1, "peu de temps : seulement le plus prioritaire");
        assert_eq!(p[0], ("b".into(), 12));
        o.decouvert("a", "2026-12-26", "lu trois pages");
        assert_eq!(o.ouverts().len(), 2);
    }

    #[test]
    fn jamais_l_examen() {
        assert!(vise_l_examen("s'entraîner sur HumanEval"));
        assert!(!vise_l_examen("la photosynthèse"));
    }
}
