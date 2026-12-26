//! Registre des sources libres : Embryon choisit elle-même où puiser son savoir.
//!
//! Partout où il existe des contenus libres (livres, manuels, essais, poèmes, images, vidéos,
//! code), elle peut proposer un site après avoir lu sa licence. Le registre garde, pour chaque
//! site, la licence lue, la décision (retenu ou refusé) et **pourquoi**. Les licences « pas
//! d'usage commercial » (NC) et « pas de modification » (ND) sont écartées par défaut, réglage
//! `[evolution] licences_nc` / `licences_nd`.
//!
//! Ce qui vient de ces sources est du savoir à consulter (base de savoir, licence citée),
//! jamais des données d'entraînement : seul ce qui se vérifie entraîne ses experts.

use serde::{Deserialize, Serialize};

use crate::veille::SOURCES_LIBRES;

/// Famille de licence reconnue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Licence {
    /// Domaine public ou CC0.
    DomainePublic,
    /// CC BY (attribution).
    CcBy,
    /// CC BY-SA (partage à l'identique).
    CcBySa,
    /// Licence de logiciel libre (MIT, Apache, GPL, BSD, MPL…) ou de documentation libre (GFDL).
    OpenSource,
    /// Données ouvertes (ODbL, Licence Ouverte / Etalab, OGL…).
    DonneesOuvertes,
    /// Pas d'usage commercial.
    NonCommerciale,
    /// Pas de modification.
    SansModification,
    /// Rien de reconnu : tous droits réservés ou inconnu.
    Inconnue,
}

/// Reconnaît la licence d'après le texte d'une page (pied de page, mentions, fichier LICENSE).
/// La plus restrictive l'emporte : « CC BY-NC-SA » est non commerciale, et un site
/// « domaine public, ajouts sous CC BY-SA » se cite en CC BY-SA.
pub fn lire_licence(texte: &str) -> Licence {
    let t = texte.to_lowercase().replace(['‑', '–', '—', '_'], "-");
    let a = |m: &str| t.contains(m);
    if a("by-nc") || a("noncommercial") || a("non commercial") || a("pas d'utilisation commerciale")
    {
        return Licence::NonCommerciale;
    }
    if a("by-nd") || a("noderivatives") || a("no derivatives") || a("pas de modification") {
        return Licence::SansModification;
    }
    if a("by-sa") || a("sharealike") || a("partage dans les mêmes conditions") {
        return Licence::CcBySa;
    }
    if a("cc by") || a("cc-by") || a("creativecommons.org/licenses/by/") || a("attribution 4.0") {
        return Licence::CcBy;
    }
    if a("cc0") || a("public domain") || a("domaine public") || a("publicdomain") {
        return Licence::DomainePublic;
    }
    if a("odbl") || a("licence ouverte") || a("etalab") || a("open government licence") {
        return Licence::DonneesOuvertes;
    }
    const LIBRES: [&str; 9] = [
        "mit license",
        "licence mit",
        "apache license",
        "apache-2.0",
        "gnu general public",
        "gpl-3",
        "bsd license",
        "mozilla public license",
        "gnu free documentation",
    ];
    if LIBRES.iter().any(|l| t.contains(l)) {
        return Licence::OpenSource;
    }
    Licence::Inconnue
}

/// Ce que permettent les réglages.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Reglage {
    /// Accepter les licences non commerciales (NC).
    pub nc: bool,
    /// Accepter les licences sans modification (ND).
    pub nd: bool,
}

impl Licence {
    /// Acceptable avec ces réglages ? Sinon, la raison.
    pub fn acceptable(self, r: Reglage) -> Result<(), &'static str> {
        match self {
            Licence::NonCommerciale if !r.nc => {
                Err("licence non commerciale (NC), écartée par le réglage licences_nc")
            }
            Licence::SansModification if !r.nd => {
                Err("licence sans modification (ND), écartée par le réglage licences_nd")
            }
            Licence::Inconnue => Err("aucune licence libre trouvée : tous droits réservés"),
            _ => Ok(()),
        }
    }

    /// En clair.
    pub fn texte(self) -> &'static str {
        match self {
            Licence::DomainePublic => "domaine public / CC0",
            Licence::CcBy => "CC BY",
            Licence::CcBySa => "CC BY-SA",
            Licence::OpenSource => "licence libre",
            Licence::DonneesOuvertes => "données ouvertes",
            Licence::NonCommerciale => "non commerciale (NC)",
            Licence::SansModification => "sans modification (ND)",
            Licence::Inconnue => "inconnue",
        }
    }
}

/// Une source du registre.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Source {
    /// Domaine (`wikisource.org`).
    pub site: String,
    /// Licence lue.
    pub licence: Licence,
    /// Mention exacte à citer avec chaque contenu.
    pub mention: String,
    /// Retenue ?
    pub retenue: bool,
    /// Pourquoi elle l'a retenue ou refusée.
    pub pourquoi: String,
    /// Date de la décision (AAAA-MM-JJ).
    pub quand: String,
}

/// Le registre (clé coffre `sources_libres`), en plus des sources de départ [`SOURCES_LIBRES`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Registre {
    /// Sources examinées par Embryon.
    pub sources: Vec<Source>,
}

/// Domaine d'une adresse, sans `www.`, port ni identifiants.
pub fn domaine(url: &str) -> String {
    let h = url
        .split("://")
        .nth(1)
        .unwrap_or(url)
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .to_lowercase();
    let h = h.rsplit_once('@').map(|(_, h)| h).unwrap_or(&h);
    let h = h.split(':').next().unwrap_or("");
    h.trim_start_matches("www.").to_string()
}

fn couvre(site: &str, hote: &str) -> bool {
    hote == site || hote.ends_with(&format!(".{site}"))
}

impl Registre {
    /// Examine un site d'après le texte de sa page de licence, et note la décision et pourquoi.
    /// `raison` : pourquoi elle s'y intéresse (ce qu'elle y cherche). Renvoie la source notée.
    pub fn examiner(
        &mut self,
        url: &str,
        texte_licence: &str,
        raison: &str,
        reglage: Reglage,
        jour: &str,
    ) -> &Source {
        let site = domaine(url);
        let licence = lire_licence(texte_licence);
        let (retenue, pourquoi) = match licence.acceptable(reglage) {
            Ok(()) => (
                true,
                format!(
                    "{} ; licence {} lue sur {url}",
                    raison.trim(),
                    licence.texte()
                ),
            ),
            Err(e) => (
                false,
                format!(
                    "refusée : {e} (lu sur {url}) ; cherchée pour : {}",
                    raison.trim()
                ),
            ),
        };
        let mention = format!("{} — {}", site, licence.texte());
        let s = Source {
            site: site.clone(),
            licence,
            mention,
            retenue,
            pourquoi,
            quand: jour.to_string(),
        };
        match self.sources.iter().position(|x| x.site == site) {
            Some(i) => {
                self.sources[i] = s;
                &self.sources[i]
            }
            None => {
                self.sources.push(s);
                self.sources.last().expect("vient d'être ajoutée")
            }
        }
    }

    /// Licence à citer si l'adresse vient d'une source libre retenue (départ ou registre).
    /// Une source refusée par Embryon l'emporte sur la liste de départ.
    pub fn licence_de(&self, url: &str, reglage: Reglage) -> Option<String> {
        let hote = domaine(url);
        if let Some(s) = self.sources.iter().find(|s| couvre(&s.site, &hote)) {
            return (s.retenue && s.licence.acceptable(reglage).is_ok())
                .then(|| s.licence.texte().to_string());
        }
        SOURCES_LIBRES
            .iter()
            .find(|(d, _)| couvre(d, &hote))
            .map(|(_, l)| l.to_string())
    }

    /// Résumé pour le modèle (pour choisir où chercher, ou dire pourquoi).
    pub fn resume(&self) -> String {
        let mut s = String::new();
        for x in &self.sources {
            s.push_str(&format!(
                "- {} : {} ({})\n",
                x.site,
                if x.retenue { "retenue" } else { "refusée" },
                x.pourquoi
            ));
        }
        s
    }
}

/// Fiche d'un média (image, vidéo, son) : jamais le fichier lui-même, seulement un lien, sa
/// description et sa licence, pour ménager le disque.
pub fn fiche_media(
    genre: &str,
    titre: &str,
    adresse: &str,
    description: &str,
    licence: &str,
    auteur: &str,
) -> String {
    let mut s = format!("{genre} : {titre}\nAdresse : {adresse}\nLicence : {licence}");
    if !auteur.trim().is_empty() {
        s.push_str(&format!(" — auteur : {}", auteur.trim()));
    }
    s.push_str("\n\n");
    s.push_str(description.trim());
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn licences() {
        assert_eq!(
            lire_licence("Texte sous licence CC BY-SA 4.0"),
            Licence::CcBySa
        );
        assert_eq!(lire_licence("CC BY-NC-SA 4.0"), Licence::NonCommerciale);
        assert_eq!(
            lire_licence("Creative Commons Attribution-NoDerivatives"),
            Licence::SansModification
        );
        assert_eq!(
            lire_licence("This work is in the Public Domain."),
            Licence::DomainePublic
        );
        assert_eq!(
            lire_licence("Released under CC0 1.0"),
            Licence::DomainePublic
        );
        assert_eq!(
            lire_licence("Licensed under the Apache License, Version 2.0"),
            Licence::OpenSource
        );
        assert_eq!(
            lire_licence("Licence Ouverte / Open Licence (Etalab)"),
            Licence::DonneesOuvertes
        );
        assert_eq!(
            lire_licence("© 2026 Tous droits réservés"),
            Licence::Inconnue
        );
        assert_eq!(
            lire_licence("https://creativecommons.org/licenses/by/4.0/"),
            Licence::CcBy
        );
    }

    #[test]
    fn registre_et_pourquoi() {
        let mut r = Registre::default();
        let def = Reglage::default();
        let s = r.examiner(
            "https://fr.wikisource.org/wiki/Wikisource:Droit_d%27auteur",
            "Les textes sont dans le domaine public ; les ajouts sous CC BY-SA.",
            "poèmes et romans français anciens",
            def,
            "2026-12-26",
        );
        assert!(s.retenue);
        assert_eq!(s.site, "fr.wikisource.org");
        assert!(s.pourquoi.contains("poèmes"));
        let s = r.examiner(
            "https://exemple-cours.fr/licence",
            "CC BY-NC 4.0",
            "cours de maths",
            def,
            "2026-12-26",
        );
        assert!(!s.retenue);
        assert!(s.pourquoi.contains("non commerciale"));
        assert_eq!(r.licence_de("https://exemple-cours.fr/cours/1", def), None);
        // Avec le réglage changé, toujours refusée tant qu'elle n'est pas réexaminée.
        assert_eq!(
            r.licence_de(
                "https://exemple-cours.fr/x",
                Reglage {
                    nc: true,
                    nd: false
                }
            ),
            None
        );
        let s = r.examiner(
            "https://exemple-cours.fr/licence",
            "CC BY-NC 4.0",
            "cours de maths",
            Reglage {
                nc: true,
                nd: false,
            },
            "2026-12-27",
        );
        assert!(s.retenue);
        assert_eq!(r.sources.len(), 2);
        assert_eq!(
            r.licence_de("https://fr.wikisource.org/wiki/X", def)
                .as_deref(),
            Some("CC BY-SA")
        );
        // Liste de départ toujours là.
        assert_eq!(
            r.licence_de("https://fr.wikipedia.org/wiki/A", def)
                .as_deref(),
            Some("CC BY-SA 4.0")
        );
        // Refus d'Embryon prioritaire sur la liste de départ.
        r.examiner(
            "https://arxiv.org/licenses",
            "© all rights reserved",
            "articles",
            def,
            "2026-12-27",
        );
        assert_eq!(r.licence_de("https://arxiv.org/abs/1", def), None);
        assert!(r.resume().contains("refusée"));
    }

    #[test]
    fn media_en_lien() {
        let f = fiche_media(
            "Image",
            "Pont du Gard",
            "https://commons.wikimedia.org/wiki/File:X.jpg",
            "Vue du pont au couchant.",
            "CC BY-SA 4.0",
            "Dupont",
        );
        assert!(f.contains("Licence : CC BY-SA 4.0 — auteur : Dupont"));
        assert!(f.ends_with("Vue du pont au couchant."));
    }
}
