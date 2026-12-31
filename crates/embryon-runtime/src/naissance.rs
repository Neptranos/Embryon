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
/// Silence qui suffit pour faire le point ou finir : cela ne s'entend pas, et s'il reparle, le
/// bilan s'arrête.
const CALME: Duration = Duration::from_secs(10);
/// Éveillée depuis ce temps, elle fait le point au prochain calme, quoi qu'elle ignore encore ;
/// si elle sait l'essentiel, sa naissance finit. Jérémie la veut en cinq minutes environ.
const ASSEZ_LONG: Duration = Duration::from_secs(4 * 60);
/// Éveillée depuis ce temps, sa naissance finit au premier calme, sans bilan. Le chemin
/// ordinaire (`ASSEZ_LONG`, puis quatre bilans au plus) finit avant.
const LIMITE: Duration = Duration::from_secs(12 * 60);
/// Passé la limite, une conversation sans aucune pause la retient encore ce temps, pas plus :
/// le filet qui ne dépend de rien d'autre.
const SURSIS: Duration = Duration::from_secs(8 * 60);
/// Entre deux essais de finir, si le coffre refuse d'écrire.
const REESSAI: Duration = Duration::from_secs(60);
/// Entre deux bilans.
const ENTRE_BILANS: Duration = Duration::from_secs(60);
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
    /// Personne ne parle plus à partir d'ici, si rien ne se dit d'ici là.
    calme_a: Instant,
    /// Son bilan a suffi, mais il a reparlé avant qu'elle écrive son premier souvenir.
    prete: bool,
    /// Bilans déjà faits.
    bilans: naissance::Bilans,
    /// Temps éveillé déjà compté jusqu'ici ; `None` : rien à compter.
    compte: Option<Instant>,
    /// Dernier essai de finir à la limite.
    fin_essayee: Option<Instant>,
    /// Prénom retenu dès sa phrase : l'invite en place ne le contient pas encore.
    invite_a_relire: bool,
    /// Paroles déjà relues pour y trouver son prénom.
    paroles_relues: usize,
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
            compte: (etat.phase == Phase::Decouvre).then_some(maintenant),
            fin_essayee: None,
            invite_a_relire: false,
            paroles_relues: 0,
            bilans: etat.bilans,
            etat,
            inventaire,
            prochain: maintenant + SILENCE,
            silence: maintenant,
            prises: 0,
            en_cours: None,
            bilan_a: maintenant,
            calme_a: maintenant,
            prete: false,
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

    /// Temps passé éveillée pendant sa naissance, d'une ouverture à l'autre.
    fn eveillee(&self) -> Duration {
        Duration::from_secs(self.etat.eveillee_s)
            + self.compte.map_or(Duration::ZERO, |c| c.elapsed())
    }

    /// Garde ce temps dans le coffre.
    fn compter(&mut self, memory: &Memory) -> Result<()> {
        if self.etat.phase != Phase::Decouvre {
            return Ok(());
        }
        let secondes = self.compte.map_or(0, |c| c.elapsed().as_secs());
        if secondes > 0 {
            naissance::compter_eveil(memory, secondes)?;
            self.etat.eveillee_s += secondes;
        }
        if secondes > 0 || self.compte.is_none() {
            self.compte = Some(Instant::now());
        }
        Ok(())
    }

    /// Dans combien de temps sa naissance doit finir quoi qu'il manque.
    fn avant_la_limite(&self) -> Duration {
        let eveillee = self.eveillee();
        // Une conversation en cours n'est pas coupée, mais pas sans fin.
        let limite = (LIMITE.saturating_sub(eveillee))
            .max(self.calme_a.saturating_duration_since(Instant::now()))
            .min((LIMITE + SURSIS).saturating_sub(eveillee));
        let reessai =
            (self.fin_essayee).map_or(Duration::ZERO, |f| REESSAI.saturating_sub(f.elapsed()));
        limite.max(reessai)
    }

    /// Sa naissance doit finir maintenant. `attend` : un message attend sa réponse, il passe
    /// d'abord, mais pas sans fin.
    pub fn doit_finir(&self, attend: bool) -> bool {
        self.etat.phase == Phase::Decouvre
            && self.avant_la_limite().is_zero()
            && (!attend || self.eveillee() >= LIMITE + SURSIS)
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
            None => {
                let mut c = self.consigne(charte);
                if let Some(p) = &self.etat.prenom {
                    c.push_str(&format!("\n\nLa personne qui te parle s'appelle {p}."));
                }
                c
            }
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
        self.calme_a = self.silence + CALME;
        self.bilan_a = self.bilan_a.max(self.calme_a);
        self.prises = 0;
        self.faites.clear();
        self.en_cours = None;
        self.compter(memory)?;
        if !message || self.etat.phase != Phase::ANaitre {
            return Ok(false);
        }
        let nee = naissance::eveiller(memory, naissance::maintenant())?;
        self.relire(memory)?;
        self.compte = Some(Instant::now());
        // Pour la prochaine relecture de l'invite ; celle qui est en place reste vraie.
        self.invite = self.etat.invite();
        Ok(nee)
    }

    /// Ce qu'il vient de dire : s'il se présente, son prénom est gardé avant même la réponse.
    pub fn il_dit(&mut self, memory: &Memory, texte: &str) -> Result<()> {
        if !self.connait_son_prenom() && naissance::il_dit(memory, texte)? {
            self.prenom_connu(memory)?;
            // La conversation le contient déjà ; l'invite sera relue au prochain calme.
            self.invite_a_relire = true;
        }
        Ok(())
    }

    fn prenom_connu(&mut self, memory: &Memory) -> Result<()> {
        self.relire(memory)?;
        if let Some(p) = &self.etat.prenom {
            // Jamais dans une recherche web.
            embryon_esprit::ajouter_prive(memory, p)?;
        }
        self.invite = self.etat.invite();
        Ok(())
    }

    /// Elle a répondu : le temps de la lire ou de l'écouter, puis un silence.
    pub fn elle_a_parle(&mut self, texte: &str) {
        let lecture = Duration::from_secs(texte.chars().count() as u64 / RYTHME);
        let lu = Instant::now() + lecture;
        self.prochain = self.prochain.max(lu + SILENCE);
        self.calme_a = self.calme_a.max(lu + CALME);
        self.bilan_a = self.bilan_a.max(self.calme_a);
    }

    /// Dans combien de temps se demander ce qu'elle veut faire (`None` : pas de naissance).
    pub fn attente(&self) -> Option<Duration> {
        (self.etat.phase == Phase::Decouvre).then(|| {
            // Quand personne ne répond, elle parle de moins en moins ; sa naissance ne doit
            // pas s'étirer pour autant.
            let maintenant = Instant::now();
            let vu = if self.connait_assez() {
                Duration::ZERO
            } else {
                ASSEZ_LONG.saturating_sub(self.eveillee())
            };
            let bilan = (self.bilan_a.saturating_duration_since(maintenant)).max(vu);
            (self.prochain.saturating_duration_since(maintenant))
                .min(bilan)
                .min(self.avant_la_limite())
        })
    }

    /// À l'ouverture : le prénom qu'il avait donné, si la fenêtre s'est fermée avant qu'elle le
    /// retienne. Ne s'interrompt pas : sans lui, elle lui redemanderait qui il est.
    pub fn retrouver_prenom(
        &mut self,
        session: &mut ChatSession<'_>,
        memory: &Memory,
    ) -> Result<()> {
        self.chercher_prenom(session, memory, &Arc::new(AtomicBool::new(false)))?;
        Ok(())
    }

    /// Relit ce qu'il a dit de nouveau, tant qu'elle ignore son prénom : sa réponse a pu être
    /// coupée avant qu'elle le retienne. Vrai si elle vient de l'apprendre.
    pub fn chercher_prenom(
        &mut self,
        session: &mut ChatSession<'_>,
        memory: &Memory,
        arret: &Arc<AtomicBool>,
    ) -> Result<bool> {
        if std::mem::take(&mut self.invite_a_relire) {
            return Ok(true);
        }
        if self.connait_son_prenom() || self.etat.phase == Phase::ANaitre {
            return Ok(false);
        }
        let paroles = paroles(memory)?;
        let dites = (paroles.iter())
            .filter(|p| matches!(p, Parole::Lui(_)))
            .count();
        if dites <= self.paroles_relues {
            return Ok(false);
        }
        let appris = naissance::retrouver_prenom(memory, &paroles, &mut |i, max| {
            penser_a(session, "Tu relis une conversation.", i, max, arret, 0.0)
        })?;
        if !arret.load(Ordering::SeqCst) {
            self.paroles_relues = dites;
        }
        if appris {
            self.prenom_connu(memory)?;
        }
        Ok(appris)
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
        self.connait_son_prenom() && vu || self.eveillee() >= ASSEZ_LONG
    }

    /// Le modèle n'a pas pu répondre : lui laisser un moment.
    pub fn patienter(&mut self) {
        self.prochain = Instant::now() + REESSAI;
        self.bilan_a = self.prochain;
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
        self.compter(memory)?;
        let prenom_trouve = self.chercher_prenom(session, memory, arret)?;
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
        let mut pas = pas.unwrap_or_default();
        // Son mot en passant ne suffit pas, et son oubli ne doit pas la retenir : on lui demande.
        let a_faire = self.connait_assez() && Instant::now() >= self.bilan_a;
        if self.prete && a_faire {
            pas.finie = true;
        } else if (pas.finie || a_faire) && !arret.load(Ordering::SeqCst) {
            let dit = pas.finie;
            let assez_long = self.eveillee() >= ASSEZ_LONG;
            let (finie, ignore) = naissance::faire_le_point(
                memory,
                &paroles,
                &mut self.bilans,
                dit,
                assez_long,
                &mut |i, max| penser(session, charte, i, max, arret),
            )?;
            pas.finie = finie;
            self.prete = finie;
            // Sans réponse (il a parlé), ce sera redemandé bientôt.
            self.bilan_a = Instant::now()
                + if ignore.is_some() && !finie {
                    ENTRE_BILANS
                } else {
                    CALME
                };
            if let Some(mut i) = ignore {
                self.relire(memory)?;
                if !self.connait_son_prenom() {
                    i.push("comment s'appelle la personne qui est là");
                }
                self.ignore = i;
            }
        }
        // Son nom change l'invite : à relire une fois.
        self.relire(memory)?;
        let change = self.etat.prenom != avant;
        if change {
            self.prenom_connu(memory)?;
        }
        let prenom_appris = prenom_trouve || change;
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

    /// Son premier souvenir, avec les seuls faits du coffre.
    fn recit_simple(&self) -> String {
        let mut s = match &self.etat.prenom {
            Some(p) => format!("Je me suis éveillée, et {p} était là."),
            None => "Je me suis éveillée, et quelqu'un était là.".to_owned(),
        };
        for d in self.etat.decouvertes.iter().take(6) {
            s.push_str(&format!(" J'ai découvert {}.", d.chose));
        }
        s
    }

    /// Elle écrit son premier souvenir. Vrai si c'est fait : la naissance est finie.
    /// Sans `arret` : la limite est passée ; rien ne l'interrompt, et si le modèle ne répond
    /// pas, ce souvenir est fait de ce qu'elle a vécu.
    pub fn raconter(
        &mut self,
        session: &mut ChatSession<'_>,
        memory: &Memory,
        embedder: Option<&mut embryon_llm::Embedder<'_>>,
        charte: &str,
        arret: Option<&Arc<AtomicBool>>,
    ) -> Result<bool> {
        if self.etat.phase != Phase::Decouvre {
            return Ok(false);
        }
        let sans_attendre = arret.is_none();
        if sans_attendre {
            self.fin_essayee = Some(Instant::now());
            tracing::info!("naissance : limite atteinte, elle finit maintenant");
        }
        let jamais = Arc::new(AtomicBool::new(false));
        let arret = arret.unwrap_or(&jamais);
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
            &mut |invite, max| match penser(session, charte, invite, max, arret) {
                Ok(t) if !sans_attendre || !t.trim().is_empty() => Ok(t),
                Err(e) if !sans_attendre => Err(e),
                r => {
                    tracing::warn!("premier souvenir sans le modèle : {:?}", r.err());
                    Ok(self.recit_simple())
                }
            },
            naissance::maintenant(),
        )?;
        self.relire(memory)?;
        self.invite = self.etat.invite();
        let Some(id) = id else { return Ok(false) };
        if let Some(e) = embedder {
            // Le récit, et ce qu'elle a compris, gardé juste après.
            let neufs = memory.memories_without_embedding()?;
            for s in neufs.iter().filter(|s| s.id >= id) {
                memory.set_memory_embedding(s.id, &e.embed(&s.content)?)?;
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

/// Une question posée au modèle hors de la conversation. Interrompue : réponse vide.
fn penser(
    session: &mut ChatSession<'_>,
    charte: &str,
    invite: &str,
    max: usize,
    arret: &Arc<AtomicBool>,
) -> Result<String> {
    penser_a(session, charte, invite, max, arret, 0.8)
}

/// De même ; `temperature` nulle pour relever un fait, sans hasard.
fn penser_a(
    session: &mut ChatSession<'_>,
    charte: &str,
    invite: &str,
    max: usize,
    arret: &Arc<AtomicBool>,
    temperature: f32,
) -> Result<String> {
    let (texte, stats) =
        session.a_part(charte, &[], temperature, Some(Arc::clone(arret)), |s| {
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
        // Au plus tard, le premier point.
        let point = ASSEZ_LONG - Duration::from_secs(5)..=ASSEZ_LONG;
        assert!(point.contains(&e.attente().unwrap()));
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
        e.etat.eveillee_s = ASSEZ_LONG.as_secs();
        assert!(e.attente().unwrap() <= ENTRE_BILANS);
        // Il parle : lui d'abord.
        e.bilan_a = Instant::now();
        e.il_parle(&m, true).unwrap();
        assert!(e.attente().unwrap() > CALME / 2);
    }

    /// Chaque chose qui peut manquer, seule : la fin arrive quand même.
    #[test]
    fn la_naissance_finit_quoi_qu_il_manque() {
        let dir = tempfile::tempdir().unwrap();
        let (v, _) = embryon_memory::Vault::create(
            dir.path(),
            "mot de passe test",
            embryon_memory::KdfParams::insecure_for_tests(),
        )
        .unwrap();
        let m = Memory::open(&v).unwrap();
        naissance::annoncer(&m).unwrap();
        let mut e = Eveil::lire(&m, None).unwrap().unwrap();
        assert!(!e.doit_finir(false), "elle dort : rien ne court");
        assert!(e.il_parle(&m, true).unwrap());

        // Prénom jamais donné, silence total : le point vient à l'heure pile.
        e.prochain = Instant::now() + Duration::from_secs(3600);
        e.bilan_a = Instant::now();
        e.etat.eveillee_s = ASSEZ_LONG.as_secs() - 60;
        assert!(!e.connait_assez());
        let a = e.attente().unwrap();
        assert!(
            a <= Duration::from_secs(60) && a > Duration::from_secs(50),
            "{a:?}"
        );
        e.etat.eveillee_s = ASSEZ_LONG.as_secs();
        assert!(e.connait_assez() && e.attente().unwrap().is_zero());

        // Son bilan a suffi, puis il reparle : au prochain calme, elle finit sans le refaire.
        e.prete = true;
        e.il_parle(&m, true).unwrap();
        assert!(e.prete && !e.attente().unwrap().is_zero());

        // Conversation sans aucun silence : la limite attend une pause, mais pas sans fin.
        naissance::compter_eveil(&m, LIMITE.as_secs()).unwrap();
        e.relire(&m).unwrap();
        e.il_parle(&m, true).unwrap();
        assert!(!e.doit_finir(false) && !e.attente().unwrap().is_zero());
        e.elle_a_parle(&"mot ".repeat(100));
        assert!(e.attente().unwrap() > CALME, "le temps de la lire");
        e.calme_a = Instant::now();
        assert!(e.doit_finir(false) && e.attente().unwrap().is_zero());
        assert!(!e.doit_finir(true), "son message d'abord");
        e.il_parle(&m, true).unwrap();
        naissance::compter_eveil(&m, SURSIS.as_secs()).unwrap();
        e.relire(&m).unwrap();
        assert!(e.doit_finir(true), "mais pas sans fin");

        // Fenêtre fermée puis rouverte : le temps vécu et les bilans sont gardés.
        let e2 = Eveil::lire(&m, None).unwrap().unwrap();
        assert!(e2.doit_finir(true));

        // Un essai manqué ne tourne pas en boucle.
        e.fin_essayee = Some(Instant::now());
        assert!(!e.doit_finir(true) && !e.attente().unwrap().is_zero());
    }
}
