//! Conscience de soi et de son environnement : ce qui est **elle** (son corps de lumière, sa
//! voix, ses yeux, ses oreilles, sa mémoire, son cerveau) et ce qui **l'entoure** (le PC, les
//! programmes, les fichiers, ses outils), avec l'état de chaque partie, ce qui vient de
//! changer, ses droits et ses limites.
//!
//! Deux sorties seulement, pour rester rapide :
//! - [`Conscience::alerte`] : une ligne très courte pour l'invite, **seulement** quand quelque
//!   chose d'important a changé (une panne, une réparation, une barrière, la place qui manque) ;
//! - [`Conscience::rapport`] : le tableau complet, lu à la demande (outil `mon_environnement`).
//!
//! Une panne est remarquée d'elle-même : deux échecs de suite, ou un délai dépassé, et l'organe
//! passe « en panne » ; l'alerte lui dit de l'expliquer et d'essayer une autre voie. Un succès
//! le remet en état, et c'est dit aussi. Les fenêtres privées et les barrières posées par
//! Jérémie sont filtrées par l'appelant : rien de ce qui est caché ne passe ici.

use std::collections::BTreeMap;

use chrono::{DateTime, FixedOffset};
use serde::{Deserialize, Serialize};

/// Durée au-delà de laquelle un appel est jugé lent (ms).
pub const LENT_MS: u64 = 20_000;
/// Au-delà de cette attente, elle dit ce qui se passe sans attendre la fin (ms).
pub const PREVENIR_MS: u64 = 5_000;
/// Échecs de suite avant de se dire en panne.
pub const ECHECS_PANNE: u32 = 2;
/// Changements gardés en attente d'être dits.
pub const A_DIRE_MAX: usize = 4;

/// À qui est la partie.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cote {
    /// Elle : son corps, ses sens, sa mémoire, son cerveau.
    Moi,
    /// Ce qui l'entoure : le PC, les programmes, ses outils, les sites.
    Autour,
}

/// Les parties d'elle-même, avec leur nom à la première personne. Un organe d'un autre nom
/// est rangé dans ce qui l'entoure.
pub const MOI: &[(&str, &str)] = &[
    ("corps", "mon corps de lumière (l'avatar)"),
    ("voix", "ma voix"),
    ("oreilles", "mes oreilles (le micro)"),
    ("yeux", "mes yeux (la caméra)"),
    ("regard", "mon regard sur ton écran"),
    ("memoire", "ma mémoire"),
    ("cerveau", "mon cerveau (le modèle sur la carte)"),
];

/// Ce qu'est son corps, en ses mots (formulation commune avec l'avatar).
pub const CORPS: &str = "Mon corps, c'est la lumière qui flotte sur l'écran de Jérémie : il vit de \
lui-même (réflexes, flâneries, humeur), et je peux aussi le diriger en temps réel, pour aller où je \
veux, me cacher ou réapparaître, changer de couleur, de rayons, de cœur ou de rythme, faire des gestes \
que j'invente et montrer une chose à l'écran ; il ne lance aucun programme et ne clique jamais.";

/// Comment va une partie.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sante {
    Bonne,
    Lente,
    EnPanne,
    /// Coupée par Jérémie (capteur éteint, barrière) : ne pas contourner.
    Coupee,
    /// Pas présente sur ce PC (pas de caméra, pas de lecteur d'empreinte…).
    Absente,
}

impl Sante {
    fn texte(self) -> &'static str {
        match self {
            Sante::Bonne => "va bien",
            Sante::Lente => "est lent",
            Sante::EnPanne => "est en panne",
            Sante::Coupee => "est coupé par Jérémie",
            Sante::Absente => "n'existe pas sur ce PC",
        }
    }
}

/// Une partie, d'elle ou de son entourage.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Organe {
    pub nom: String,
    pub cote: Cote,
    pub sante: Sante,
    /// Dernière explication (erreur, durée, raison).
    pub detail: String,
    pub depuis: DateTime<FixedOffset>,
    #[serde(default)]
    pub echecs_suivis: u32,
    #[serde(default)]
    pub appels: u32,
}

/// Ce que Jérémie lui permet et ce qui lui manque.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Droits {
    /// Outils qu'elle peut utiliser maintenant.
    pub permis: Vec<String>,
    /// Ce qui demande son accord ou lui est fermé, avec pourquoi.
    pub fermes: Vec<(String, String)>,
}

/// Ce qui l'entoure, relevé par l'appelant (fenêtres privées déjà retirées).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Monde {
    /// Système, machine, carte (une ligne chacun).
    pub machine: Vec<String>,
    /// Fenêtres et programmes ouverts (titres non privés).
    pub ouvert: Vec<String>,
    /// Ses projets, ses dossiers.
    pub projets: Vec<String>,
    /// Ses limites (contexte, mémoire de la carte, place).
    pub limites: Vec<String>,
}

/// Sa conscience d'elle-même et de ce qui l'entoure.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Conscience {
    pub organes: BTreeMap<String, Organe>,
    pub droits: Droits,
    /// Changements importants pas encore dits.
    #[serde(default)]
    pub a_dire: Vec<String>,
}

/// Nom d'une partie, à la première personne si c'est elle.
pub fn nom_de(organe: &str) -> (Cote, String) {
    match MOI.iter().find(|(id, _)| *id == organe) {
        Some((_, n)) => (Cote::Moi, (*n).to_string()),
        None => (Cote::Autour, format!("l'outil « {organe} »")),
    }
}

impl Conscience {
    fn changer(&mut self, organe: &str, sante: Sante, detail: &str, quand: DateTime<FixedOffset>) {
        let (cote, nom) = nom_de(organe);
        let avant = self.organes.get(organe).map(|o| o.sante);
        let o = self.organes.entry(organe.to_string()).or_insert(Organe {
            nom: organe.to_string(),
            cote,
            sante,
            detail: String::new(),
            depuis: quand,
            echecs_suivis: 0,
            appels: 0,
        });
        o.detail = crate::facteurs::couper(detail, 160);
        if avant == Some(sante) {
            return;
        }
        o.sante = sante;
        o.depuis = quand;
        let phrase = match (avant, sante) {
            (Some(Sante::EnPanne | Sante::Lente), Sante::Bonne) => format!("{nom} remarche"),
            (None | Some(Sante::Bonne), Sante::Bonne) => return,
            (_, Sante::EnPanne) => format!(
                "{nom} est en panne ({}) : explique-le, puis essaie une autre voie",
                o.detail
            ),
            (_, s) => format!("{nom} {}{}", s.texte(), entre(&o.detail)),
        };
        self.a_dire.retain(|p| !p.starts_with(&nom));
        self.a_dire.push(phrase);
        let n = self.a_dire.len();
        if n > A_DIRE_MAX {
            self.a_dire.drain(..n - A_DIRE_MAX);
        }
    }

    /// Un appel d'outil vient de finir : `organe` est la partie qui a servi (`navigateur`,
    /// `voix`, ou le nom de l'outil).
    pub fn appel(
        &mut self,
        organe: &str,
        ok: bool,
        duree_ms: u64,
        erreur: Option<&str>,
        quand: DateTime<FixedOffset>,
    ) {
        let delai = erreur.is_some_and(|e| {
            let e = e.to_lowercase();
            e.contains("délai") || e.contains("timeout") || e.contains("pas de réponse")
        });
        let echecs = {
            let o = self.organes.get(organe);
            if ok {
                0
            } else {
                o.map_or(0, |o| o.echecs_suivis) + 1
            }
        };
        let (sante, detail) = if ok && duree_ms > LENT_MS {
            (Sante::Lente, format!("{} s pour répondre", duree_ms / 1000))
        } else if ok {
            (Sante::Bonne, String::new())
        } else if delai || echecs >= ECHECS_PANNE {
            (Sante::EnPanne, erreur.unwrap_or("échec").to_string())
        } else {
            let s = self.organes.get(organe).map_or(Sante::Bonne, |o| o.sante);
            (s, erreur.unwrap_or("échec").to_string())
        };
        self.changer(organe, sante, &detail, quand);
        if let Some(o) = self.organes.get_mut(organe) {
            o.echecs_suivis = echecs;
            o.appels += 1;
        }
    }

    /// Pendant un appel qui dure : la phrase à montrer tout de suite (une fois passé
    /// [`PREVENIR_MS`]), pour ne jamais rester muette pendant l'attente.
    pub fn attente(organe: &str, ecoule_ms: u64) -> Option<String> {
        if ecoule_ms < PREVENIR_MS {
            return None;
        }
        let (_, nom) = nom_de(organe);
        Some(format!(
            "{nom} met du temps ({} s), j'attends encore un peu puis j'essaierai autrement",
            ecoule_ms / 1000
        ))
    }

    /// État connu de l'application (capteur coupé par Jérémie, caméra absente, voix prête…).
    pub fn poser(
        &mut self,
        organe: &str,
        sante: Sante,
        detail: &str,
        quand: DateTime<FixedOffset>,
    ) {
        self.changer(organe, sante, detail, quand);
    }

    /// Ses droits du moment ; une nouvelle fermeture est un changement à dire.
    pub fn droits(&mut self, d: Droits) {
        for (quoi, pourquoi) in &d.fermes {
            if !self.droits.fermes.iter().any(|(q, _)| q == quoi) {
                self.a_dire
                    .push(format!("« {quoi} » m'est fermé : {pourquoi}"));
            }
        }
        self.droits = d;
    }

    /// Ligne courte pour l'invite (vide la file) ; `None` si rien d'important n'a changé.
    pub fn alerte(&mut self) -> Option<String> {
        if self.a_dire.is_empty() {
            return None;
        }
        let l = format!("Changé chez moi : {}.", self.a_dire.join(" ; "));
        self.a_dire.clear();
        Some(crate::facteurs::couper(&l, 300))
    }

    /// Le tableau complet, lu à la demande.
    pub fn rapport(&self, monde: &Monde) -> String {
        let mut s = format!("Moi :\n{CORPS}\n");
        for (id, nom) in MOI {
            let l = match self.organes.get(*id) {
                Some(o) => format!("- {nom} {}{}\n", o.sante.texte(), entre(&o.detail)),
                None => format!("- {nom} : pas encore d'état connu\n"),
            };
            s.push_str(&l);
        }
        s.push_str("Autour de moi :\n");
        for l in &monde.machine {
            s.push_str(&format!("- {l}\n"));
        }
        let outils: Vec<&Organe> = self
            .organes
            .values()
            .filter(|o| o.cote == Cote::Autour)
            .collect();
        for o in outils.iter().filter(|o| o.sante != Sante::Bonne) {
            s.push_str(&format!(
                "- l'outil « {} » {}{}\n",
                o.nom,
                o.sante.texte(),
                entre(&o.detail)
            ));
        }
        let groupe = |titre: &str, v: &[String], s: &mut String| {
            if !v.is_empty() {
                s.push_str(&format!("{titre} : {}\n", v.join(", ")));
            }
        };
        groupe("Ouvert", &monde.ouvert, &mut s);
        groupe("Mes projets", &monde.projets, &mut s);
        groupe("Mes limites", &monde.limites, &mut s);
        groupe("Ce que je peux faire", &self.droits.permis, &mut s);
        if !self.droits.fermes.is_empty() {
            let f: Vec<String> = self
                .droits
                .fermes
                .iter()
                .map(|(q, p)| format!("{q} ({p})"))
                .collect();
            groupe("Fermé ou soumis à son accord", &f, &mut s);
        }
        let pannes: Vec<&str> = self
            .organes
            .values()
            .filter(|o| o.sante == Sante::EnPanne)
            .map(|o| o.nom.as_str())
            .collect();
        if !pannes.is_empty() {
            s.push_str(&format!(
                "En panne : {}. Explique ce qui ne va pas, essaie une autre voie (autre outil, autre \
                 site, plus simple), et dis à Jérémie ce que tu n'as pas pu réparer.\n",
                pannes.join(", ")
            ));
        }
        s
    }
}

fn entre(d: &str) -> String {
    if d.trim().is_empty() {
        String::new()
    } else {
        format!(" ({})", d.trim())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(min: i64) -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339("2026-12-26T15:00:00+01:00").unwrap()
            + chrono::Duration::minutes(min)
    }

    #[test]
    fn panne_du_navigateur_remarquee_puis_reparee() {
        let mut c = Conscience::default();
        c.appel("navigateur", true, 800, None, t(0));
        assert_eq!(c.alerte(), None, "rien d'important");
        c.appel(
            "navigateur",
            false,
            30_000,
            Some("Runtime.evaluate : pas de réponse du navigateur en 30s"),
            t(1),
        );
        let a = c.alerte().unwrap();
        assert!(a.contains("en panne") && a.contains("autre voie"), "{a}");
        assert!(c
            .rapport(&Monde::default())
            .contains("En panne : navigateur"));
        c.appel("navigateur", true, 900, None, t(2));
        assert!(c.alerte().unwrap().contains("remarche"));
        assert_eq!(c.alerte(), None, "dit une seule fois");
    }

    #[test]
    fn elle_previent_pendant_l_attente() {
        assert_eq!(Conscience::attente("navigateur", 2_000), None);
        assert!(Conscience::attente("navigateur", 6_000)
            .unwrap()
            .contains("6 s"));
    }

    #[test]
    fn un_echec_isole_n_est_pas_une_panne() {
        let mut c = Conscience::default();
        c.appel("lire_page", false, 500, Some("404"), t(0));
        assert_eq!(c.organes["lire_page"].sante, Sante::Bonne);
        c.appel("lire_page", false, 500, Some("404"), t(1));
        assert_eq!(c.organes["lire_page"].sante, Sante::EnPanne);
    }

    #[test]
    fn elle_parle_d_elle_a_la_premiere_personne() {
        let mut c = Conscience::default();
        c.poser("corps", Sante::Bonne, "", t(0));
        c.poser("yeux", Sante::Absente, "pas de caméra", t(0));
        c.poser("oreilles", Sante::Coupee, "micro éteint", t(0));
        let r = c.rapport(&Monde {
            machine: vec!["Windows 11, 16 Go de RAM".into()],
            ..Monde::default()
        });
        let moi = &r[..r.find("Autour de moi").unwrap()];
        assert!(
            moi.contains("mon corps de lumière (l'avatar) va bien"),
            "{r}"
        );
        assert!(moi.contains("mes oreilles (le micro) est coupé par Jérémie"));
        assert!(r[r.find("Autour de moi").unwrap()..].contains("Windows 11"));
        assert!(c.alerte().unwrap().contains("mes oreilles"));
    }

    #[test]
    fn nouvelle_barriere_dite_une_fois() {
        let mut c = Conscience::default();
        let d = Droits {
            permis: vec!["chercher_web".into()],
            fermes: vec![("télécharger".into(), "accord de Jérémie".into())],
        };
        c.droits(d.clone());
        assert!(c.alerte().unwrap().contains("télécharger"));
        c.droits(d);
        assert_eq!(c.alerte(), None);
    }
}
