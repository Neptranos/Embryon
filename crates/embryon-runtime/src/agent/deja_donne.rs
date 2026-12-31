//! Ce que le contexte contient déjà et qu'il est inutile de relire à chaque message : souvenirs
//! donnés plus haut, longue consigne de la voix, date du jour, état d'esprit inchangé. Mesuré sur la
//! carte le 31/12 : 454 → 269 tokens lus par message, sons et souvenirs intacts.
//! `EMBRYON_MOINS_LIRE=0` redonne tout, pour comparer.

use std::collections::HashSet;

use chrono::NaiveDate;
use embryon_memory::MemoryItem;

use crate::contexte;

/// Après la consigne entière : elle est plus haut, dans le même contexte.
const RAPPEL_VOIX: [(&str, &str); 2] = [
    (
        contexte::NOTE_SONS,
        "Toujours à voix haute : appelle d'abord exprimer_son avec un geste inventé pour ce moment, \
         sauf si le silence est plus juste, puis écris ta réponse, courte sauf s'il demande du long.",
    ),
    (
        contexte::NOTE_ORALE,
        "Toujours à voix haute, ta voix lira ta réponse : une à quatre phrases courtes, sauf s'il \
         demande du long.",
    ),
];

fn aujourd_hui() -> NaiveDate {
    chrono::Local::now().date_naive()
}

#[derive(Default)]
pub(super) struct DejaDonne {
    actif: bool,
    souvenirs: HashSet<i64>,
    /// Place des consignes de [`RAPPEL_VOIX`] déjà lues en entier.
    consignes: HashSet<usize>,
    /// Jour dont la date entière est dans le contexte.
    jour: Option<NaiveDate>,
    /// Dernier état d'esprit donné.
    humeur: Option<String>,
    /// Contexte occupé au dernier message : plus petit ensuite, il a été refait.
    occupe: usize,
}

impl DejaDonne {
    pub(super) fn new() -> Self {
        Self::selon(std::env::var("EMBRYON_MOINS_LIRE").map_or(true, |v| v.trim() != "0"))
    }

    fn selon(actif: bool) -> Self {
        Self {
            actif,
            ..Self::default()
        }
    }

    /// Le contexte est refait : tout est à redonner.
    pub(super) fn oublier(&mut self) {
        self.souvenirs.clear();
        self.consignes.clear();
        self.jour = None;
        self.humeur = None;
        self.occupe = 0;
    }

    /// Avant de composer un message, avec le contexte occupé à ce moment-là.
    pub(super) fn voir(&mut self, occupe: usize) {
        if occupe == 0 || occupe < self.occupe {
            self.oublier();
        }
        self.occupe = occupe;
    }

    /// En tête du message : la date entière une fois par jour et par contexte, puis l'heure seule.
    pub(super) fn date(&self) -> String {
        if self.actif && self.jour == Some(aujourd_hui()) {
            format!(
                "(Pour toi : il est {}.)",
                chrono::Local::now().format("%H:%M")
            )
        } else {
            super::note_date()
        }
    }

    /// L'en-tête `lu` pendant qu'il écrivait, s'il vaut encore : une heure seule ne suffit plus dans
    /// un contexte refait. À appeler au moment de l'envoi.
    pub(super) fn dater(&mut self, lu: Option<String>) -> String {
        let entier = self.jour != Some(aujourd_hui());
        let e = lu
            .filter(|e| !entier || e.contains("nous sommes le"))
            .unwrap_or_else(|| self.date());
        self.jour = Some(aujourd_hui());
        e
    }

    /// Son état d'esprit, seulement s'il a changé depuis la dernière fois.
    pub(super) fn humeur(&mut self, ligne: Option<String>) -> Option<String> {
        if self.actif && ligne.is_some() && ligne == self.humeur {
            return None;
        }
        self.humeur.clone_from(&ligne);
        ligne
    }

    /// Sépare les souvenirs à donner de ceux que le contexte contient déjà.
    pub(super) fn trier(&mut self, trouves: Vec<MemoryItem>) -> (Vec<MemoryItem>, Vec<MemoryItem>) {
        if !self.actif {
            return (trouves, Vec::new());
        }
        trouves
            .into_iter()
            .partition(|m| self.souvenirs.insert(m.id))
    }

    /// La consigne de la voix, en court si elle a déjà été lue en entier.
    pub(super) fn consigne(&mut self, notes: &str) -> String {
        let mut s = notes.to_owned();
        if self.actif {
            for (i, (longue, courte)) in RAPPEL_VOIX.iter().enumerate() {
                if s.contains(longue) && !self.consignes.insert(i) {
                    s = s.replace(longue, courte);
                }
            }
        }
        s
    }
}

/// Les souvenirs utiles qui sont plus haut : quelques mots de chacun suffisent à les retrouver.
pub(super) fn renvoi(omis: &[MemoryItem]) -> String {
    let debuts: Vec<String> = omis
        .iter()
        .map(|m| {
            let mots: Vec<&str> = m.content.split_whitespace().take(6).collect();
            format!("« {}… »", mots.join(" "))
        })
        .collect();
    format!(
        "\n\n(Pour toi : ces souvenirs donnés plus haut peuvent servir aussi : {})",
        debuts.join(", ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn souvenir(id: i64) -> MemoryItem {
        MemoryItem {
            id,
            kind: embryon_memory::MemoryKind::Fait,
            content: "L'utilisateur boit du thé vert le matin et du café le soir".into(),
            importance: 3,
            created_at: "2026-12-31T00:00:00+01:00".into(),
            jusqua: None,
        }
    }

    #[test]
    fn donne_une_fois_par_contexte() {
        let mut d = DejaDonne::selon(true);
        d.voir(1000);
        assert_eq!(d.trier(vec![souvenir(1)]).0.len(), 1);
        assert_eq!(d.consigne(contexte::NOTE_SONS), contexte::NOTE_SONS);
        d.voir(1400);
        let (neufs, omis) = d.trier(vec![souvenir(1), souvenir(2)]);
        assert_eq!((neufs[0].id, omis[0].id), (2, 1));
        assert!(renvoi(&omis).contains("« L'utilisateur boit du thé vert le… »"));
        let courte = d.consigne(&format!("{}\nAutre note.", contexte::NOTE_SONS));
        assert!(courte.len() < contexte::NOTE_SONS.len() * 2 / 3);
        assert!(courte.contains("exprimer_son") && courte.ends_with("Autre note."));
        assert!(d.date().contains("nous sommes le"));
        let lu = d.dater(None);
        assert!(lu.contains("nous sommes le"));
        assert!(!d.dater(None).contains("nous sommes le"));
        let calme = || Some("calme".to_owned());
        assert_eq!((d.humeur(calme()), d.humeur(calme())), (calme(), None));
        assert!(d.humeur(Some("curieuse".into())).is_some() && d.humeur(calme()).is_some());
        let courte = d.date();
        // Contexte refait, donc plus court : tout est redonné.
        d.voir(900);
        assert!(d.humeur(calme()).is_some());
        assert!(d.dater(Some(courte)).contains("nous sommes le"));
        assert!(d.trier(vec![souvenir(1)]).1.is_empty());
        assert_eq!(d.consigne(contexte::NOTE_SONS), contexte::NOTE_SONS);
    }

    #[test]
    fn eteint_rien_ne_change() {
        let mut d = DejaDonne::selon(false);
        for _ in 0..2 {
            assert_eq!(d.trier(vec![souvenir(1)]).0.len(), 1);
            assert_eq!(d.consigne(contexte::NOTE_ORALE), contexte::NOTE_ORALE);
        }
    }

    /// Avec un vrai modèle : trois messages dits à voix haute, puis une question dont la réponse est
    /// dans un souvenir donné au premier. Compte les sons, les réponses justes et les tokens lus,
    /// sans puis avec la mesure. `EMBRYON_ESSAI_MODELE`, `EMBRYON_ESSAI_FOIS`, `EMBRYON_ESSAI_COUCHES`.
    #[test]
    #[ignore = "demande un vrai modèle"]
    fn sons_et_souvenirs_avec_moins_a_lire() -> anyhow::Result<()> {
        use embryon_llm::{Engine, LoadOptions, ParamType, SessionOptions, ToolParam, ToolSpec};
        let nombre = |v: &str, sinon| {
            std::env::var(v)
                .ok()
                .and_then(|n| n.parse().ok())
                .unwrap_or(sinon)
        };
        let engine = Engine::new(false)?;
        let modele = engine.load(
            std::env::var("EMBRYON_ESSAI_MODELE")?.as_ref(),
            &LoadOptions {
                n_gpu_layers: nombre("EMBRYON_ESSAI_COUCHES", 0),
                ..LoadOptions::default()
            },
        )?;
        let fait = |id, content: &str| MemoryItem {
            content: content.into(),
            ..souvenir(id)
        };
        let faits = [
            fait(1, "L'utilisateur habite près du port."),
            fait(
                2,
                "L'utilisateur a une chatte grise qui s'appelle Noisette.",
            ),
            fait(3, "L'utilisateur est allergique aux noix."),
            fait(4, "L'utilisateur travaille comme jardinier dans un parc."),
        ];
        let questions = [
            ("Comment s'appelle ma chatte, déjà ?", "noisette"),
            ("À quoi est-ce que je suis allergique ?", "noix"),
            ("C'est quoi mon métier ?", "jardin"),
        ];
        let son = ToolSpec::new(
            "exprimer_son",
            "Joue un son sans mots que tu inventes, pour t'exprimer.",
            vec![ToolParam::required(
                "geste",
                ParamType::String,
                "le son, décrit en quelques mots",
            )],
        );
        for actif in [false, true] {
            let (mut sons, mut tours, mut justes, mut total, mut lus) = (0, 0, 0, 0, 0);
            for (question, attendu) in questions {
                for _ in 0..nombre("EMBRYON_ESSAI_FOIS", 3) {
                    let mut s = modele.chat(
                        &SessionOptions {
                            n_ctx: 4096,
                            ..SessionOptions::default()
                        },
                        "Tu es Embryon, une intelligence artificielle. Tu parles français, au féminin, en \
                         tutoyant.",
                        1.0,
                    )?;
                    s.preparer(
                        "Tu es Embryon, une intelligence artificielle. Tu parles français, au féminin, en \
                         tutoyant.",
                        std::slice::from_ref(&son),
                        Vec::new(),
                        0,
                    );
                    s.set_direct(true);
                    let mut d = DejaDonne::selon(actif);
                    for dit in [
                        "Coucou, tu es là ?",
                        "Il fait froid ce matin.",
                        "Je bois un thé.",
                        question,
                    ] {
                        d.voir(s.ctx_used());
                        let (neufs, omis) = d.trier(faits.to_vec());
                        let mut p = crate::souvenirs::with_context(dit, &neufs, &[], "Jérémie");
                        if !omis.is_empty() {
                            p.push_str(&renvoi(&omis));
                        }
                        p.push_str(&format!("\n\n{}", d.consigne(contexte::NOTE_SONS)));
                        lus += s.compter(&p);
                        let (mut r, _) = s.ask(&p, 120, |_| {})?;
                        tours += 1;
                        if let Some(a) = s.take_tool_call() {
                            sons += 1;
                            let fait = serde_json::json!({ "statut": "joué (#a1b2c3)",
                                "consigne": contexte::apres_le_son(dit) });
                            r = s.tool_response(&a.name, &fait, None, 80, |_| {})?.0;
                        }
                        if dit == question {
                            total += 1;
                            let juste = r.to_lowercase().contains(attendu);
                            justes += u32::from(juste);
                            println!(
                                "{} {question} → {}",
                                if juste { "  " } else { "X " },
                                r.replace('\n', " ")
                            );
                        }
                    }
                }
            }
            println!("moins à lire {actif} : {sons} sons sur {tours}, {justes} justes sur {total}, {} tokens par message", lus / tours);
        }
        Ok(())
    }
}
