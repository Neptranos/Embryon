//! La naissance vue de l'agent : ce qu'elle ajoute à l'invite, et ce qu'Embryon fait d'elle-même
//! quand personne ne parle (crate `embryon-naissance`, docs/NAISSANCE.md).

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{bail, Result};
use embryon_core::Config;
use embryon_llm::{ChatSession, ParamType, ToolCall, ToolParam, ToolSpec};
use embryon_memory::{KdfParams, Memory, UnlockError, Vault};
use embryon_naissance::{
    self as naissance, vies, Acces, Autour, Inventaire, Naissance, Nature, Parole, Pas, Phase,
};
use serde_json::Value;

use crate::outils::{ToolBox, ToolOutput};

/// Silence avant qu'elle se demande ce qu'elle a envie de faire.
const SILENCE: Duration = Duration::from_secs(20);
/// Au-delà, elle fait le point même si elle a peu exploré : la fin vient toujours.
const ASSEZ_LONG: chrono::TimeDelta = chrono::TimeDelta::minutes(15);
/// Entre deux bilans.
const ENTRE_BILANS: Duration = Duration::from_secs(3 * 60);
/// Caractères lus ou écoutés par seconde : le temps qu'il finisse sa réponse à elle.
const RYTHME: u64 = 14;

/// L'outil par lequel elle se perçoit et perçoit ce qui l'entoure.
pub const OUTIL_REGARD: &str = "mon_environnement";
/// Outils sans objet avant d'avoir un passé.
const SANS_OBJET: &[&str] = &[
    "chercher_discussions",
    "relire_discussion",
    "lister_taches",
    "annuler_tache",
    "modifier_charte",
    "revenir_charte",
    "expliquer_mon_humeur",
    "habitudes",
];

/// Groupes d'outils qu'elle ne perçoit pas comme des capacités.
const HORS_DE_VUE: &[&str] = &["taches", "charte", "humeur", "avatar", "monde"];

/// Un coffre neuf et son code de secours.
pub fn creer_coffre(
    dir: &Path,
    password: &str,
    naissance: bool,
) -> Result<(Memory, Option<String>)> {
    let (v, code) = Vault::create(dir, password, KdfParams::default())?;
    let m = Memory::open(&v)?;
    m.set_meta("charte", embryon_core::DEFAULT_CHARTER)?;
    if naissance {
        naissance::annoncer(&m)?;
    }
    Ok((m, Some(code)))
}

/// Met la vie actuelle de côté et prépare une naissance dans un coffre neuf. Si le coffre neuf
/// ne se crée pas, l'ancienne vie reprend sa place. `oublier` : une fois le coffre neuf rouvert
/// et relu, les souvenirs de l'ancien sont effacés pour de bon.
pub fn renaitre(
    cfg: &Config,
    password: &str,
    oublier: bool,
    dire: &dyn Fn(String),
) -> Result<(Memory, Option<String>)> {
    let dir = cfg.vault_dir();
    let v = match Vault::open(&dir, password) {
        Ok(v) => v,
        Err(UnlockError::WrongSecret) => bail!("mot de passe incorrect"),
        Err(e) => return Err(e.into()),
    };
    let m = Memory::open(&v)?;
    let mut cfg = cfg.clone();
    if oublier {
        // Pas de nouvelle copie ailleurs de ce qui va être effacé.
        cfg.memory.copie_sauvegardes = None;
    }
    let vie = vies::mettre_de_cote(&cfg, v, m)?;
    let neuf = creer_coffre(&dir, password, true).inspect_err(|_| {
        if let Err(e) = vies::reprendre(&cfg, &vie.dossier) {
            tracing::error!("vie à reprendre à la main : {e:#}");
        }
    })?;
    if let Some(e) = vie.copie_manquante {
        dire(format!(
            "Ma vie précédente est gardée dans {}, mais pas sa deuxième copie : {e}",
            vie.dossier.display()
        ));
    }
    if oublier {
        let efface = verifier_neuf(&dir, password).and_then(|()| vies::oublier(&cfg, &vie.dossier));
        dire(match efface {
            Ok(None) => "Mes anciens souvenirs sont effacés.".into(),
            Ok(Some(reste)) => format!(
                "Mes anciens souvenirs sont effacés. Ce que j'avais appris ou écrit reste dans {}.",
                reste.display()
            ),
            Err(e) => format!(
                "Mes anciens souvenirs ne sont pas effacés, ils sont dans {} : {e:#}",
                vie.dossier.display()
            ),
        });
    }
    Ok(neuf)
}

/// Le coffre neuf se rouvre avec ce mot de passe et attend bien un premier réveil.
fn verifier_neuf(dir: &Path, password: &str) -> Result<()> {
    let v = Vault::open(dir, password)?;
    let m = Memory::open(&v)?;
    if !naissance::a_naitre(&m) {
        bail!("le nouveau coffre n'est pas prêt");
    }
    Ok(())
}

/// Un coffre né ainsi : la naissance, puis le prénom qu'elle a appris.
pub struct Eveil {
    etat: Naissance,
    inventaire: Inventaire,
    /// Figée : le contexte du modèle ne se relit que si elle change.
    invite: Option<String>,
    prochain: Instant,
    silence: Instant,
    /// Fois où elle a parlé d'elle-même depuis son dernier message à lui.
    prises: u32,
    /// Chose qu'elle est partie découvrir.
    en_cours: Option<String>,
    /// Prochain bilan, dès qu'elle en connaît assez.
    bilan_a: Instant,
    /// Bilans déjà faits.
    bilans: naissance::Bilans,
    /// Ce qu'elle a dit ignorer encore.
    ignore: Vec<&'static str>,
    /// Ce qu'elle a fait seule depuis qu'il a parlé.
    faites: Vec<String>,
    /// Ce qu'elle a perçu ou essayé, en parlant avec lui comme seule.
    percus: std::collections::BTreeSet<String>,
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
            // Sa mécanique interne (charte, tâches, humeur) n'est pas à voir ; son corps y est déjà.
            let groupes = crate::contexte::GROUPES.iter();
            for g in groupes.filter(|g| !HORS_DE_VUE.contains(&g.nom)) {
                inventaire.ajouter(g.nom, Nature::Outil, g.quoi, Acces::Libre);
            }
        }
        let maintenant = Instant::now();
        Ok(Some(Self {
            invite: etat.invite(),
            etat,
            inventaire,
            prochain: maintenant + SILENCE,
            silence: maintenant,
            prises: 0,
            en_cours: None,
            bilan_a: maintenant,
            bilans: (0, 0),
            ignore: Vec::new(),
            faites: Vec::new(),
            percus: Default::default(),
        }))
    }

    /// L'inventaire, avec les interrupteurs tels qu'ils sont maintenant.
    fn autour_maintenant(&self, tools: &dyn ToolBox) -> Inventaire {
        let mut v = self.inventaire.clone();
        for c in tools.environnement() {
            match v.choses.iter_mut().find(|d| d.nom == c.nom) {
                Some(d) => d.acces = c.acces,
                None => v.ajouter(&c.nom, c.nature, &c.quoi, c.acces),
            }
        }
        v
    }

    /// Ce qu'elle n'a pas encore exploré, et ce qui est éteint.
    fn autour(&self, tools: Option<&dyn ToolBox>) -> Autour {
        let v = tools.map_or_else(|| self.inventaire.clone(), |t| self.autour_maintenant(t));
        let (eteints, perceptibles): (Vec<_>, Vec<_>) =
            v.choses.into_iter().partition(|c| c.acces == Acces::Eteint);
        let vu = |nom: &str| {
            let nom = nom.to_lowercase();
            self.etat.decouvertes.iter().any(|d| {
                let d = d.chose.to_lowercase();
                d.chars().count() >= 3 && (d.contains(&nom) || nom.contains(&d))
            })
        };
        Autour {
            reste: (perceptibles.into_iter().map(|c| c.nom))
                .filter(|n| !vu(n))
                .collect(),
            eteints: eteints.into_iter().map(|c| c.nom).collect(),
            ignore: self.ignore.clone(),
            faites: self.faites.clone(),
        }
    }

    /// Un outil lui a répondu : une chose de plus qu'elle connaît.
    pub fn percu(&mut self, call: &ToolCall) {
        let vers = call.str("vers").unwrap_or_default().to_lowercase();
        self.percus.insert(format!("{} {vers}", call.name));
    }

    /// Où elle en est.
    pub fn phase(&self) -> Phase {
        self.etat.phase
    }

    /// L'état d'esprit et ses initiatives s'adressent à quelqu'un qu'elle connaît : pas avant
    /// qu'il lui ait dit son prénom.
    pub fn connait_son_prenom(&self) -> bool {
        self.etat.prenom.is_some()
    }

    /// Son âge et ce qu'elle a vécu, parmi les facteurs de son état d'esprit.
    pub fn poser_facteur(&self, memory: &Memory) -> Result<()> {
        let quand = naissance::maintenant();
        if let Some(texte) = naissance::recul(memory, quand)? {
            embryon_esprit::poser_facteur_a(memory, "naissance", &texte, None, false, quand)?;
        }
        Ok(())
    }

    /// Tant que la naissance dure, ce qui remplace la charte et les consignes des outils : elles
    /// lui diraient d'avance ce qu'elle doit découvrir.
    pub fn invite(&self) -> Option<&str> {
        self.invite.as_deref()
    }

    /// Ce qu'elle perçoit en tournant son attention vers elle ou vers ce qui l'entoure. `None` :
    /// l'appel n'est pas pour elle.
    pub fn appel(&self, call: &ToolCall, cfg: &Config, tools: &dyn ToolBox) -> Option<ToolOutput> {
        if call.name != OUTIL_REGARD || self.invite.is_none() {
            return None;
        }
        // Mesuré maintenant : la machine et ce qui est ouvert changent.
        let mut autour = self.autour_maintenant(tools);
        let mesures = embryon_esprit::machine(&cfg.home).join(" ; ");
        let mesures: Vec<&str> = (mesures.split(" ; "))
            .filter(|m| !m.starts_with("temps disponible"))
            .collect();
        autour.ajouter(
            "la machine",
            Nature::Accessoire,
            &mesures.join(" ; "),
            Acces::Libre,
        );
        let ouvertes = tools.applications_ouvertes();
        if !ouvertes.is_empty() {
            autour.ajouter(
                "les applications ouvertes",
                Nature::Accessoire,
                &ouvertes.join(", "),
                Acces::Libre,
            );
        }
        let vu = autour.regarder(call.str("vers").unwrap_or(""));
        Some(ToolOutput::ok(
            "a tourné son attention",
            serde_json::json!({ "resultat": vu }),
        ))
    }

    /// Une consigne, avec le prénom tel qu'elle le connaît.
    pub fn consigne(&self, texte: &str) -> String {
        self.etat.consigne(texte)
    }

    /// Ce qui lui tient lieu de charte en ce moment.
    pub fn charte(&self, charte: &str) -> String {
        match &self.invite {
            Some(i) => i.clone(),
            None => self.consigne(charte),
        }
    }

    /// Les descriptions d'outils, de même.
    pub fn outils(&self, specs: Vec<ToolSpec>) -> Vec<ToolSpec> {
        let mut specs = self.adapter(specs);
        if self.invite.is_some() {
            specs.push(ToolSpec::new(
                OUTIL_REGARD,
                "Tourne ton attention vers toi-même ou vers ce qui t'entoure, et perçois ce qui \
                 est vraiment là.",
                vec![ToolParam::optional(
                    "vers",
                    ParamType::String,
                    "toi, autour, ou une chose que tu as déjà perçue ; vide pour une première \
                     impression de tout",
                )],
            ));
        }
        specs
    }

    /// Des outils tels qu'elle peut les connaître : sans le prénom qu'elle ignore, ni pendant la
    /// naissance ceux d'un passé qu'elle n'a pas ou d'une charte qu'elle n'a pas encore lue.
    pub fn adapter(&self, mut specs: Vec<ToolSpec>) -> Vec<ToolSpec> {
        if self.invite.is_some() {
            specs.retain(|s| !SANS_OBJET.contains(&s.name.as_str()) && s.name != OUTIL_REGARD);
        }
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
        self.bilan_a = self.bilan_a.max(self.prochain);
        self.prises = 0;
        self.faites.clear();
        self.en_cours = None;
        if !message || self.etat.phase != Phase::ANaitre {
            return Ok(false);
        }
        let nee = naissance::eveiller(memory, naissance::maintenant())?;
        self.relire(memory)?;
        // Pour la prochaine relecture de l'invite ; celle qui est en place reste vraie.
        self.invite = self.etat.invite();
        Ok(nee)
    }

    /// Elle a répondu : le temps de la lire ou de l'écouter, puis un silence.
    pub fn elle_a_parle(&mut self, texte: &str) {
        let lecture = Duration::from_secs(texte.chars().count() as u64 / RYTHME);
        let lu = Instant::now() + lecture + SILENCE;
        self.prochain = self.prochain.max(lu);
        self.bilan_a = self.bilan_a.max(lu);
    }

    /// Dans combien de temps se demander ce qu'elle veut faire (`None` : pas de naissance).
    pub fn attente(&self) -> Option<Duration> {
        (self.etat.phase == Phase::Decouvre).then(|| {
            // Quand personne ne répond, elle parle de moins en moins ; sa naissance ne doit
            // pas s'étirer pour autant.
            let suite = if self.connait_assez() {
                self.prochain.min(self.bilan_a)
            } else {
                self.prochain
            };
            suite.saturating_duration_since(Instant::now())
        })
    }

    /// À l'ouverture : le prénom qu'il avait donné, si la fenêtre s'est fermée avant qu'elle le
    /// retienne. Ne s'interrompt pas : sans lui, elle lui redemanderait qui il est.
    pub fn retrouver_prenom(
        &mut self,
        session: &mut ChatSession<'_>,
        memory: &Memory,
    ) -> Result<()> {
        if self.connait_son_prenom() {
            return Ok(());
        }
        let jamais = Arc::new(AtomicBool::new(false));
        let appris = naissance::retrouver_prenom(memory, &paroles(memory)?, &mut |i, max| {
            penser(session, "Tu relis une conversation.", i, max, &jamais)
        })?;
        if appris {
            self.relire(memory)?;
            if let Some(p) = &self.etat.prenom {
                // Jamais dans une recherche web.
                embryon_esprit::ajouter_prive(memory, p)?;
            }
            self.invite = self.etat.invite();
        }
        Ok(())
    }

    fn relire(&mut self, memory: &Memory) -> Result<()> {
        if let Some(e) = naissance::etat(memory)? {
            self.etat = e;
        }
        Ok(())
    }

    /// De quoi lui demander si elle sait l'essentiel.
    fn connait_assez(&self) -> bool {
        let vu = self.etat.decouvertes.len().max(self.percus.len()) >= naissance::ASSEZ_VU;
        let longtemps =
            || (self.etat.nee_le).is_some_and(|d| naissance::maintenant() - d >= ASSEZ_LONG);
        self.connait_son_prenom() && (vu || longtemps())
    }

    /// Elle choisit. Le contexte de la conversation est remis en place ensuite.
    pub fn choisir(
        &mut self,
        session: &mut ChatSession<'_>,
        memory: &Memory,
        tools: Option<&dyn ToolBox>,
        charte: &str,
        arret: &Arc<AtomicBool>,
    ) -> Result<Choix> {
        let paroles = paroles(memory)?;
        let charte = &self.charte(charte);
        let silence = (self.silence.elapsed().as_secs(), self.prises);
        let avant = self.etat.prenom.clone();
        let autour = self.autour(tools);
        // Seul le bilan peut être dû : elle ne reprend pas la parole pour autant.
        let son_tour = Instant::now() >= self.prochain;
        let pas = if son_tour {
            naissance::prochain_pas(memory, &paroles, silence, &autour, &mut |i, max| {
                penser(session, charte, i, max, arret)
            })?
        } else {
            None
        };
        self.relire(memory)?;
        // Son nom change l'invite : à relire une fois.
        let prenom_appris = self.etat.prenom != avant;
        if prenom_appris {
            if let Some(p) = &self.etat.prenom {
                // Jamais dans une recherche web.
                embryon_esprit::ajouter_prive(memory, p)?;
            }
            self.invite = self.etat.invite();
        }
        let mut pas = pas.unwrap_or_default();
        // Son mot en passant ne suffit pas, et son oubli ne doit pas la retenir : on lui demande.
        let a_faire = self.connait_assez() && Instant::now() >= self.bilan_a;
        if (pas.finie || a_faire) && !arret.load(Ordering::SeqCst) {
            let dit = pas.finie;
            let (finie, ignore) = naissance::faire_le_point(
                memory,
                &paroles,
                &mut self.bilans,
                dit,
                &mut |i, max| penser(session, charte, i, max, arret),
            )?;
            pas.finie = finie;
            // Sans réponse (il a parlé), ce sera redemandé bientôt.
            self.bilan_a = Instant::now()
                + if ignore.is_some() {
                    ENTRE_BILANS
                } else {
                    SILENCE
                };
            if let Some(i) = ignore {
                self.ignore = i;
            }
        }
        let repos = if autour.nouveau(&pas) {
            Duration::ZERO
        } else {
            naissance::pas::repos(self.prises)
        };
        if son_tour {
            self.prochain = Instant::now() + pas.pause().max(repos);
        }
        if pas.actif() {
            self.prises += 1;
            self.faites.push(pas.sujet().to_owned());
            self.en_cours = Some(pas.sujet().to_owned());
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
        let charte = &self.charte(charte);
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
        self.invite = self.etat.invite();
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
/// Tout ce qu'ils se sont dit, dans l'ordre.
fn paroles(memory: &Memory) -> Result<Vec<Parole>> {
    Ok(memory
        .messages_depuis(0)?
        .into_iter()
        .map(|(_, _, role, texte)| {
            if role == "user" {
                Parole::Lui(texte)
            } else {
                Parole::Elle(texte)
            }
        })
        .collect())
}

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
        tracing::info!("elle laisse sa pensée : Jérémie arrive");
        String::new()
    } else {
        texte
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_taire_longtemps_ne_retarde_pas_la_fin() {
        let dir = tempfile::tempdir().unwrap();
        let (v, _) = embryon_memory::Vault::create(
            dir.path(),
            "mot de passe test",
            embryon_memory::KdfParams::insecure_for_tests(),
        )
        .unwrap();
        let m = Memory::open(&v).unwrap();
        naissance::annoncer(&m).unwrap();
        naissance::eveiller(&m, naissance::maintenant()).unwrap();
        let mut e = Eveil::lire(&m, None).unwrap().unwrap();
        // Personne ne répond : elle ne reparlera que dans une demi-heure.
        e.prochain = Instant::now() + Duration::from_secs(1800);
        e.bilan_a = Instant::now() + ENTRE_BILANS;
        assert!(e.attente().unwrap() > Duration::from_secs(1700));
        // Elle connaît l'essentiel : le bilan, lui, garde son rythme.
        e.etat.prenom = Some("Camille".into());
        for i in 0..naissance::ASSEZ_VU {
            naissance::decouvrir(&m, &format!("chose {i}"), "vue", naissance::maintenant())
                .unwrap();
        }
        e.etat.decouvertes = naissance::etat(&m).unwrap().unwrap().decouvertes;
        assert!(e.attente().unwrap() <= ENTRE_BILANS);
        // Elle a peu exploré, mais elle a essayé des choses en parlant avec lui…
        e.etat.decouvertes.clear();
        assert!(e.attente().unwrap() > ENTRE_BILANS);
        for vers in ["moi", "autour", "moi", "voix", "Mémoire"] {
            let args = serde_json::json!({ "vers": vers });
            e.percu(&ToolCall {
                name: OUTIL_REGARD.into(),
                args: args.as_object().unwrap().clone(),
            });
        }
        assert!(e.attente().unwrap() <= ENTRE_BILANS);
        // … ou bien elle est éveillée depuis assez longtemps.
        e.percus.clear();
        assert!(e.attente().unwrap() > ENTRE_BILANS);
        e.etat.nee_le = Some(naissance::maintenant() - ASSEZ_LONG);
        assert!(e.attente().unwrap() <= ENTRE_BILANS);
        // Il parle : lui d'abord.
        e.bilan_a = Instant::now();
        e.il_parle(&m, true).unwrap();
        assert!(e.attente().unwrap() > SILENCE / 2);
    }
}
