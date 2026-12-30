//! Une note courte par échange, au lieu d'un gros résumé (`memory.notes_par_echange`, à l'essai ;
//! idée de Jérémie).
//!
//! La note est écrite dans un moment calme, juste après la réponse, dans le contexte déjà lu, qui
//! revient ensuite où il en était. Quand le contexte est plein, les notes remplacent les plus vieux
//! échanges : rien à résumer à ce moment-là, et une note n'est jamais résumée de nouveau. Les
//! échanges entiers restent dans le coffre, les notes aussi.

use std::collections::BTreeMap;

use anyhow::Result;
use embryon_memory::Memory;

use crate::contexte::{couper, Fil};

const CLE: &str = "notes_echanges";
/// Longueur d'une note, en tokens.
pub const NOTE_MAX: usize = 160;
/// Un échange plus court se garde tel quel : la note ne ferait pas gagner de place.
const COURT: usize = 80;
/// Notes à écrire d'un coup, contexte plein. Au-delà (vieille discussion rouverte), un résumé
/// fait moins attendre.
pub const RATTRAPAGE: usize = 6;

/// Demande la note du dernier échange.
pub const CONSIGNE: &str = "[Note pour toi seule, pas un message de Jérémie. Pour continuer plus \
tard sans relire, écris ce que ce dernier échange (son message et ta réponse) apporte : faits, \
dates, chiffres, noms, chemins, décisions, demandes en cours. Valeurs exactes, rien d'inventé. Si \
une valeur en corrige une autre : la nouvelle, puis « (avant : … ) ». Style télégraphique, 60 mots \
au plus, sur une ligne. Rien à retenir : écris seulement RIEN.]";

/// Ce qu'elle écrit quand un échange n'apporte rien.
const RIEN: &str = "RIEN";

const ENTETE: &str = "Notes prises après chaque échange, de la plus ancienne à la plus récente. \
Une valeur corrigée plus bas remplace celle du dessus.";

/// Les notes de la discussion en cours, par échange.
#[derive(Debug, Default)]
pub struct Notes(BTreeMap<u64, String>);

/// Reconnaît un échange d'un lancement à l'autre (FNV-1a).
pub fn cle((q, r): &(String, String)) -> u64 {
    let octets = q.bytes().chain([0]).chain(r.bytes());
    octets.fold(0xcbf2_9ce4_8422_2325, |h, o| {
        (h ^ u64::from(o)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn court((q, r): &(String, String), compter: &dyn Fn(&str) -> usize) -> bool {
    compter(q) + compter(r) <= COURT
}

fn tel_quel((q, r): &(String, String)) -> String {
    format!("Jérémie : {} / Embryon : {}", ligne(q), ligne(r))
}

fn ligne(t: &str) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Notes {
    /// Relit les notes du coffre. Illisibles, elles seront refaites.
    pub fn lire(m: &Memory) -> Self {
        let v = m.meta(CLE).ok().flatten();
        Self(
            v.and_then(|v| serde_json::from_str(&v).ok())
                .unwrap_or_default(),
        )
    }

    /// Cet échange attend-il encore sa note ?
    pub fn manque(&self, tour: &(String, String), compter: &dyn Fn(&str) -> usize) -> bool {
        !self.0.contains_key(&cle(tour)) && !court(tour, compter)
    }

    /// Range la note d'un échange, et oublie celles des autres discussions.
    pub fn ranger(&mut self, tour: &(String, String), note: &str, fil: &Fil) {
        let mut note = ligne(note);
        // Un petit modèle recopie parfois la consigne au lieu d'écrire RIEN (Gemma E2B).
        if note.contains("Note pour toi seule") {
            note.clear();
        }
        let vide = note.trim_end_matches('.').eq_ignore_ascii_case(RIEN);
        self.0
            .insert(cle(tour), if vide { RIEN.to_owned() } else { note });
        let en_cours: Vec<u64> = fil.tours.iter().map(cle).collect();
        self.0.retain(|k, _| en_cours.contains(k));
    }

    /// Garde les notes dans le coffre, avec la conversation.
    pub fn garder(&self, m: &Memory) -> Result<()> {
        m.set_meta(CLE, &serde_json::to_string(&self.0)?)
    }

    /// Remplace les `n` plus anciens échanges du fil par leurs notes, à la suite des précédentes.
    /// Au-delà de `max` tokens, les plus vieilles s'en vont.
    pub fn remplacer(&self, fil: &mut Fil, n: usize, max: usize, compter: &dyn Fn(&str) -> usize) {
        let mut lignes: Vec<String> = (fil.resume.lines())
            .filter(|l| *l != ENTETE && !l.trim().is_empty())
            .map(str::to_owned)
            .collect();
        for t in fil.tours.drain(..n) {
            let note = match self.0.get(&cle(&t)) {
                Some(n) if n == RIEN => couper(&ligne(&t.0), COURT / 2, compter),
                Some(n) if !n.is_empty() => n.clone(),
                // Note vide ou jamais écrite : au moins le début et la fin de l'échange.
                _ => couper(&tel_quel(&t), NOTE_MAX, compter),
            };
            lignes.push(format!("- {}", ligne(&note)));
        }
        let mut total: usize = lignes.iter().map(|l| compter(l) + 1).sum();
        let mut trop = 0;
        while total > max && trop + 1 < lignes.len() {
            total -= compter(&lignes[trop]) + 1;
            trop += 1;
        }
        fil.resume = format!("{ENTETE}\n{}", lignes[trop..].join("\n"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mots(t: &str) -> usize {
        t.split_whitespace().count()
    }

    fn long(debut: &str) -> (String, String) {
        (format!("{debut} {}", "blabla ".repeat(100)), "Oui.".into())
    }

    #[test]
    fn les_notes_s_ajoutent_sans_etre_reecrites() {
        let mut notes = Notes::default();
        let mut fil = Fil {
            resume: String::new(),
            tours: vec![
                long("Le rendez-vous est le 14 mars."),
                ("Merci".into(), "De rien".into()),
                long("En fait, le 27 mars."),
                long("Et la suite ?"),
            ],
        };
        assert!(
            !notes.manque(&fil.tours[1], &mots),
            "court : gardé tel quel"
        );
        for (i, n) in [
            (0, "RDV le 14 mars"),
            (2, "RDV le 27 mars\n(avant : 14 mars)"),
            (3, "RIEN."),
        ] {
            let t = fil.tours[i].clone();
            assert!(notes.manque(&t, &mots));
            notes.ranger(&t, n, &fil);
            assert!(!notes.manque(&t, &mots));
        }
        notes.remplacer(&mut fil, 2, 500, &mots);
        assert_eq!(fil.tours.len(), 2);
        let avant = fil.resume.clone();
        notes.remplacer(&mut fil, 1, 500, &mots);
        assert!(fil.resume.starts_with(&avant), "rien n'est réécrit");
        let l: Vec<_> = fil.resume.lines().skip(1).collect();
        assert_eq!(
            l,
            [
                "- RDV le 14 mars",
                "- Jérémie : Merci / Embryon : De rien",
                "- RDV le 27 mars (avant : 14 mars)"
            ]
        );
        // Consigne recopiée : l'échange lui-même en tient lieu.
        let t = long("Le code du portail est 4271.");
        let mut autre = Fil {
            resume: String::new(),
            tours: vec![t.clone()],
        };
        let mut n2 = Notes::default();
        n2.ranger(&t, CONSIGNE, &autre);
        n2.remplacer(&mut autre, 1, 500, &mots);
        assert!(autre.resume.contains("4271") && !autre.resume.contains("RIEN"));
        // Plus de place : les plus vieilles partent, la dernière reste.
        notes.remplacer(&mut fil, 1, 1, &mots);
        assert_eq!(fil.resume.lines().count(), 2);
        assert!(fil.resume.contains("Et la suite ?"));
    }

    #[test]
    fn une_autre_discussion_oublie_les_notes_d_avant() {
        let mut notes = Notes::default();
        let (a, b) = (long("a"), long("b"));
        let fil = |t: &(String, String)| Fil {
            resume: String::new(),
            tours: vec![t.clone()],
        };
        notes.ranger(&a, "note a", &fil(&a));
        notes.ranger(&b, "note b", &fil(&b));
        assert!(notes.manque(&a, &mots) && !notes.manque(&b, &mots));
    }
}
