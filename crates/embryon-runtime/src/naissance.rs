//! La naissance vue de l'agent : ce qu'elle ajoute à l'invite, et ce qu'Embryon fait d'elle-même
//! quand personne ne parle (crate `embryon-naissance`, docs/NAISSANCE.md).

use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use embryon_llm::{ChatSession, ToolSpec};
use embryon_memory::Memory;
use embryon_naissance::{self as naissance, Acces, Inventaire, Naissance, Nature, Pas, Phase};
use serde_json::Value;

use crate::outils::ToolBox;

/// Silence avant qu'elle se demande ce qu'elle a envie de faire.
const SILENCE: Duration = Duration::from_secs(20);
/// Caractères lus ou écoutés par seconde : le temps qu'il finisse sa réponse à elle.
const RYTHME: u64 = 14;

/// Un coffre né ainsi : la naissance, puis le prénom qu'elle a appris.
pub struct Eveil {
    etat: Naissance,
    inventaire: Inventaire,
    /// Figée avec l'invite : le contexte du modèle ne se relit que si elle change.
    section: Option<String>,
    prochain: Instant,
    silence: Instant,
    /// Fois où elle a parlé d'elle-même depuis son dernier message à lui.
    prises: u32,
    /// Chose qu'elle est partie découvrir.
    en_cours: Option<String>,
}

impl Eveil {
    /// `None` pour un coffre d'avant : rien ne change pour lui.
    pub fn lire(memory: &Memory, tools: Option<&dyn ToolBox>) -> Result<Option<Self>> {
        let Some(etat) = naissance::etat(memory)? else {
            return Ok(None);
        };
        let mut inventaire = Inventaire::default();
        if let Some(t) = tools {
            for c in t.environnement() {
                inventaire.ajouter(&c.nom, c.nature, &c.quoi, c.acces);
            }
            for g in crate::contexte::GROUPES {
                inventaire.ajouter(g.nom, Nature::Outil, g.quoi, Acces::Libre);
            }
        }
        let maintenant = Instant::now();
        Ok(Some(Self {
            section: etat.section(&inventaire),
            etat,
            inventaire,
            prochain: maintenant + SILENCE,
            silence: maintenant,
            prises: 0,
            en_cours: None,
        }))
    }

    /// Où elle en est.
    pub fn phase(&self) -> Phase {
        self.etat.phase
    }

    /// À ajouter à l'invite système.
    pub fn section(&self) -> Option<&str> {
        self.section.as_deref()
    }

    /// Une consigne, avec le prénom tel qu'elle le connaît.
    pub fn consigne(&self, texte: &str) -> String {
        self.etat.consigne(texte)
    }

    /// Les descriptions d'outils, de même.
    pub fn outils(&self, mut specs: Vec<ToolSpec>) -> Vec<ToolSpec> {
        for s in &mut specs {
            s.description = self.consigne(&s.description);
            for p in &mut s.params {
                p.description = self.consigne(&p.description);
            }
        }
        specs
    }

    /// Les phrases écrites par le programme dans la réponse d'un outil, de même. Le reste
    /// (page web, fichier) n'est pas touché.
    pub fn reponse(&self, v: &mut Value) {
        if let Some(o) = v.as_object_mut() {
            for k in ["resultat", "consigne", "note", "erreur"] {
                if let Some(Value::String(s)) = o.get_mut(k) {
                    *s = self.consigne(s);
                }
            }
        }
    }

    /// Il parle ou il écrit. Au premier message, elle naît : rend alors vrai.
    pub fn il_parle(&mut self, memory: &Memory, message: bool) -> Result<bool> {
        self.silence = Instant::now();
        self.prochain = self.silence + SILENCE;
        self.prises = 0;
        self.en_cours = None;
        if !message || self.etat.phase != Phase::ANaitre {
            return Ok(false);
        }
        let nee = naissance::eveiller(memory, naissance::maintenant())?;
        self.relire(memory)?;
        // Pour la prochaine relecture de l'invite ; celle qui est en place reste vraie.
        self.section = self.etat.section(&self.inventaire);
        Ok(nee)
    }

    /// Elle a répondu : le temps de la lire ou de l'écouter, puis un silence.
    pub fn elle_a_parle(&mut self, texte: &str) {
        let lecture = Duration::from_secs(texte.chars().count() as u64 / RYTHME);
        self.prochain = self.prochain.max(Instant::now() + lecture + SILENCE);
    }

    /// Dans combien de temps se demander ce qu'elle veut faire (`None` : pas de naissance).
    pub fn attente(&self) -> Option<Duration> {
        (self.etat.phase == Phase::Decouvre)
            .then(|| self.prochain.saturating_duration_since(Instant::now()))
    }

    fn relire(&mut self, memory: &Memory) -> Result<()> {
        if let Some(e) = naissance::etat(memory)? {
            self.etat = e;
        }
        Ok(())
    }

    /// Elle choisit. Le contexte de la conversation est remis en place ensuite.
    pub fn choisir(
        &mut self,
        session: &mut ChatSession<'_>,
        memory: &Memory,
        charte: &str,
        arret: &Arc<AtomicBool>,
    ) -> Result<Choix> {
        let dit: Vec<String> = memory
            .messages_depuis(0)?
            .into_iter()
            .filter(|(_, _, role, _)| role == "user")
            .map(|(_, _, _, texte)| texte)
            .collect();
        let silence = (self.silence.elapsed().as_secs(), self.prises);
        let avant = self.etat.prenom.clone();
        let pas = naissance::prochain_pas(
            memory,
            &self.inventaire,
            &dit,
            silence,
            &mut |invite, max| penser(session, charte, invite, max, arret),
        )?;
        self.relire(memory)?;
        // Son nom change l'invite : à relire une fois.
        let prenom_appris = self.etat.prenom != avant;
        if prenom_appris {
            self.section = self.etat.section(&self.inventaire);
        }
        let pas = pas.unwrap_or_default();
        self.prochain = Instant::now() + pas.pause();
        if pas.actif() {
            self.prises += 1;
            self.en_cours = Some(if pas.chose.is_empty() {
                pas.envie.clone()
            } else {
                pas.chose.clone()
            });
        }
        Ok(Choix { pas, prenom_appris })
    }

    /// Ce qu'elle a dit en suivant son envie : c'est ce qu'elle retient de la chose.
    pub fn retenir(&mut self, memory: &Memory, texte: &str) -> Result<()> {
        if let Some(chose) = self.en_cours.take() {
            naissance::decouvrir(memory, &chose, texte, naissance::maintenant())?;
            self.relire(memory)?;
        }
        self.elle_a_parle(texte);
        Ok(())
    }

    /// Elle écrit son premier souvenir. Vrai si c'est fait : la naissance est finie.
    pub fn raconter(
        &mut self,
        session: &mut ChatSession<'_>,
        memory: &Memory,
        embedder: Option<&mut embryon_llm::Embedder<'_>>,
        charte: &str,
        arret: &Arc<AtomicBool>,
    ) -> Result<bool> {
        if self.etat.phase != Phase::Decouvre {
            return Ok(false);
        }
        let messages = memory.messages_depuis(0)?;
        let nom = self.etat.nom().to_owned();
        let lignes: Vec<String> = messages
            .iter()
            .map(|(_, _, role, texte)| {
                let qui = if role == "user" { &nom } else { "Embryon" };
                format!("{qui} : {}", naissance::pas::couper(texte, 400))
            })
            .collect();
        // Trop long : le début (le réveil) et la fin, sans le milieu.
        let place = session.n_ctx() / 3;
        let mut garde = lignes.len();
        let texte = loop {
            let t = if garde >= lignes.len() {
                lignes.join("\n")
            } else {
                let debut = garde / 2;
                let fin = lignes.len() - (garde - debut);
                format!(
                    "{}\n[…]\n{}",
                    lignes[..debut].join("\n"),
                    lignes[fin..].join("\n")
                )
            };
            if garde <= 2 || session.compter(&t) <= place {
                break t;
            }
            garde = garde * 3 / 4;
        };
        let id = naissance::raconter(
            memory,
            &texte,
            &mut |invite, max| penser(session, charte, invite, max, arret),
            naissance::maintenant(),
        )?;
        self.relire(memory)?;
        self.section = self.etat.section(&self.inventaire);
        let Some(id) = id else { return Ok(false) };
        if let Some(e) = embedder {
            let souvenir = memory
                .memories_without_embedding()?
                .into_iter()
                .find(|s| s.id == id);
            if let Some(s) = souvenir {
                memory.set_memory_embedding(id, &e.embed(&s.content)?)?;
            }
        }
        Ok(true)
    }
}

/// Ce qu'elle a choisi, et si elle vient d'apprendre son prénom.
pub struct Choix {
    /// Son envie.
    pub pas: Pas,
    /// L'invite système doit être relue.
    pub prenom_appris: bool,
}

/// Une question posée au modèle hors de la conversation. Interrompue : réponse vide.
fn penser(
    session: &mut ChatSession<'_>,
    charte: &str,
    invite: &str,
    max: usize,
    arret: &Arc<AtomicBool>,
) -> Result<String> {
    let (texte, stats) = session.a_part(charte, &[], 0.8, Some(Arc::clone(arret)), |s| {
        s.ask(invite, max, |_| {})
    })?;
    Ok(if stats.interrompue {
        String::new()
    } else {
        texte
    })
}
