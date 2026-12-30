//! `embryon epreuves` : les tests exigeants.
//!
//! ```text
//! embryon epreuves tout               pièges, journée complète, puis examen
//! embryon epreuves examen             mesurer l'intelligence (reprend après une coupure)
//! embryon epreuves duel A.gguf B.gguf départager deux modèles à conditions égales
//! embryon epreuves comparer A B       comparer deux examens déjà passés (A : un fichier
//!                                     .jsonl, ou plusieurs séparés par des virgules)
//! embryon epreuves pieges             essayer de tromper Embryon (sans carte graphique)
//! embryon epreuves journee            une journée complète, en accéléré
//! embryon epreuves endurance          la faire tourner des heures
//! ```
//!
//! Tout est écrit dans `mesures/epreuves` du dossier d'Embryon. Les vraies conversations et
//! le vrai coffre ne sont jamais ouverts.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use embryon_core::{Config, ModelSpec};
use embryon_epreuves::banque::{self, Famille};
use embryon_epreuves::examen::{self, Composition, Conditions, Examen, Modele, Reponse};
use embryon_epreuves::juge::Juge;
use embryon_epreuves::reflexion::Regle;
use embryon_epreuves::serveur::{self, Placement, Reglages, Serveur};
use embryon_epreuves::{pieges, rapport};
use embryon_evolution::aiguilleur::Aiguilleur;
use embryon_evolution::registre::{Expert, Registre};
use embryon_llm::{ChatSession, Engine, ImageInput, LlamaLoraAdapter, SessionOptions, Vision};

use crate::{journee, stamp};

/// Contexte d'une question : la plus longue tient avec sa réflexion et sa réponse.
const CONTEXTE: u32 = 16_384;

#[derive(clap::Args)]
pub struct Args {
    #[command(subcommand)]
    action: Action,
}

#[derive(clap::Subcommand)]
enum Action {
    /// Pièges, journée complète, endurance (si demandée), puis examen.
    Tout(ArgsTout),
    /// Mesure l'intelligence sur des bancs ouverts, jamais appris. Relancer la même
    /// commande reprend où elle s'était arrêtée.
    Examen(ArgsExamen),
    /// Départage deux modèles GGUF : même programme, mêmes questions, mêmes limites.
    Duel(ArgsDuel),
    /// Compare deux examens déjà passés (fichiers .jsonl). Un examen passé en plusieurs fois
    /// se donne en plusieurs fichiers, séparés par des virgules.
    Comparer {
        #[arg(value_parser = fichiers)]
        a: Fichiers,
        #[arg(value_parser = fichiers)]
        b: Fichiers,
    },
    /// Essaie de tromper le bac à sable, le banc de la nuit et le coffre.
    Pieges,
    /// Une journée complète en accéléré : longue conversation, images, voix, apprentissage,
    /// pages piégées, coupure en pleine réponse.
    Journee(journee::Args),
    /// Fait tourner Embryon des heures et cherche ralentissements, fuites et plantages.
    Endurance(journee::ArgsEndurance),
    /// Compare des façons de fermer une réflexion trop longue.
    Reflexion(crate::reflexion::Args),
    /// Ce qu'elle retient d'une journée écrite d'avance, plusieurs fois de suite.
    Lendemain(crate::lendemain::Args),
    /// Processus sacrifié par les pièges.
    #[command(hide = true)]
    EnfantCoffre { dossier: PathBuf },
    /// Processus sacrifié par la journée complète.
    #[command(hide = true)]
    EnfantAgent { dossier: PathBuf },
}

/// Fichiers séparés par des virgules.
#[derive(Clone)]
struct Fichiers(Vec<PathBuf>);

fn fichiers(s: &str) -> Result<Fichiers, std::convert::Infallible> {
    Ok(Fichiers(s.split(',').map(PathBuf::from).collect()))
}

impl Fichiers {
    fn lire(&self) -> Result<Examen> {
        Examen::reunir(
            self.0
                .iter()
                .map(|f| Examen::lire(f))
                .collect::<Result<_>>()?,
        )
    }
}

#[derive(clap::Args, Clone)]
struct Choix {
    /// Réflexion permise par question, en tokens (0 = réponse directe).
    #[arg(long)]
    reflexion: Option<usize>,
    /// Qui décide de réfléchir : toujours, mots-cles (la règle d'Embryon) ou jugement (le modèle
    /// lui-même). Moteur d'Embryon seulement.
    #[arg(long, default_value = "toujours")]
    regle: Regle,
    /// Part de hasard : 0 = toujours le mot le plus probable. Défaut : 0 par llama-server, pour
    /// comparer deux modèles ; 1 par le moteur d'Embryon, comme quand elle parle à Jérémie.
    #[arg(long)]
    temperature: Option<f32>,
    /// Questions par famille (0 = toutes).
    #[arg(long, default_value_t = 0)]
    par_famille: usize,
    /// Échantillon réduit : 25 questions par famille.
    #[arg(long)]
    rapide: bool,
    /// Familles, séparées par des virgules : concours, python, rust, classes, raisonnement,
    /// sciences, neufs, francais, outils, images, photos, documents, videos (défaut : toutes).
    /// Les six dernières, sauf francais, demandent llama-server. À part, à nommer pour l'avoir :
    /// quotidien (demandes simples et difficiles, en français).
    #[arg(long, value_delimiter = ',')]
    familles: Vec<String>,
    /// Graine des énigmes neuves : la même pour comparer, une autre pour des questions neuves.
    #[arg(long, default_value_t = 2026)]
    graine: u64,
    /// Durée maximale, en heures ; le reste attend la prochaine fois.
    #[arg(long)]
    heures: Option<f64>,
    /// Demander les raisonnements et les réponses en français, comme Jérémie parle à Embryon
    /// (moteur d'Embryon seulement).
    #[arg(long)]
    francais: bool,
    /// Arrêter une réponse qui se reprend plus de N fois : elle dit où elle bloque (moteur
    /// d'Embryon seulement).
    #[arg(long, value_name = "N")]
    doutes_max: Option<usize>,
}

#[derive(clap::Args)]
struct ArgsTout {
    /// Durée de l'endurance, en heures (0 : sautée).
    #[arg(long, default_value_t = 0.0)]
    endurance: f64,
    #[command(flatten)]
    examen: ArgsExamen,
}

#[derive(clap::Args)]
struct ArgsExamen {
    #[command(flatten)]
    choix: Choix,
    /// Fichier GGUF à la place du cœur. Sans --serveur, il doit parler le format de Gemma 4 ou de Qwen4.
    #[arg(long)]
    modele: Option<PathBuf>,
    /// Passer par llama-server plutôt que par le moteur d'Embryon.
    #[arg(long)]
    serveur: bool,
    /// Avec --serveur : couches dont les experts restent en mémoire vive (sinon, llama.cpp
    /// répartit seul).
    #[arg(long, requires = "serveur")]
    experts_ram: Option<u32>,
    /// Avec --serveur : lecteur d'images du modèle (fichier mmproj), pour les questions en
    /// images.
    #[arg(long, requires = "serveur")]
    images: Option<PathBuf>,
    /// Ne pas activer les experts créés la nuit.
    #[arg(long)]
    sans_experts: bool,
}

#[derive(clap::Args)]
struct ArgsDuel {
    /// Premier modèle (fichier GGUF, dans le dossier des modèles ou chemin complet).
    a: PathBuf,
    /// Second modèle.
    b: PathBuf,
    /// Couches dont les experts restent en mémoire vive, pour A puis B (ex. 4,8). Sinon,
    /// llama.cpp répartit seul.
    #[arg(long, value_delimiter = ',')]
    experts_ram: Vec<u32>,
    /// Lecteurs d'images (fichiers mmproj) de A puis B, séparés par une virgule. Sans eux, les
    /// questions en images sont laissées de côté.
    #[arg(long, value_delimiter = ',')]
    images: Vec<PathBuf>,
    #[command(flatten)]
    choix: Choix,
}

pub fn run(cfg: &Config, config_path: Option<&Path>, args: Args, verbose: bool) -> Result<()> {
    match args.action {
        Action::Tout(a) => {
            // Chaque partie est rapportée, même si une précédente a trouvé des défauts.
            let mut ko = Vec::new();
            let mut suivre = |nom: &'static str, r: Result<()>| {
                if let Err(e) = r {
                    eprintln!("\n{nom} : {e:#}");
                    ko.push(nom);
                }
            };
            suivre("pièges", lancer_pieges(cfg));
            suivre(
                "journée complète",
                journee::run(cfg, config_path, journee::Args::default()),
            );
            if a.endurance > 0.0 {
                suivre(
                    "endurance",
                    journee::endurance(cfg, journee::ArgsEndurance::pendant(a.endurance)),
                );
            }
            suivre("examen", lancer_examen(cfg, &a.examen, verbose).map(drop));
            if !ko.is_empty() {
                bail!("défauts trouvés : {}", ko.join(", "));
            }
            Ok(())
        }
        Action::Examen(a) => lancer_examen(cfg, &a, verbose).map(drop),
        Action::Duel(a) => duel(cfg, &a),
        Action::Comparer { a, b } => {
            let t = rapport::comparer(&a.lire()?, &b.lire()?);
            enregistrer(cfg, "comparaison", &t)
        }
        Action::Pieges => lancer_pieges(cfg),
        Action::Journee(a) => journee::run(cfg, config_path, a),
        Action::Endurance(a) => journee::endurance(cfg, a),
        Action::EnfantCoffre { dossier } => pieges::enfant_coffre(&dossier),
        Action::Lendemain(a) => crate::lendemain::run(cfg, &a, verbose),
        Action::Reflexion(a) => crate::reflexion::run(cfg, &a, verbose),
        Action::EnfantAgent { dossier } => journee::enfant(&dossier),
    }
}

/// Dossier des résultats.
pub(crate) fn mesures(cfg: &Config) -> Result<PathBuf> {
    let d = cfg.home.join("mesures").join("epreuves");
    std::fs::create_dir_all(&d).with_context(|| format!("création de {}", d.display()))?;
    Ok(d)
}

/// Affiche un rapport et le range à côté des mesures.
pub(crate) fn enregistrer(cfg: &Config, nom: &str, texte: &str) -> Result<()> {
    let f = ecrire(cfg, nom, texte)?;
    println!("\n{texte}\nRapport : {}", f.display());
    Ok(())
}

/// Écrit un rapport sans l'afficher.
pub(crate) fn ecrire(cfg: &Config, nom: &str, texte: &str) -> Result<PathBuf> {
    let f = mesures(cfg)?.join(format!("{nom}_{}.md", stamp()));
    std::fs::write(&f, texte)?;
    Ok(f)
}

/// Dossier de travail effacé à la fin, sur le même disque que les données d'Embryon.
pub(crate) struct Temporaire(pub PathBuf);

impl Temporaire {
    pub fn nouveau(cfg: &Config, nom: &str) -> Result<Self> {
        let d = cfg.home.join("essais").join(format!(
            "{nom}-{}-{}",
            chrono::Local::now().format("%Y%m%d-%H%M%S%3f"),
            std::process::id()
        ));
        std::fs::create_dir_all(&d).with_context(|| format!("création de {}", d.display()))?;
        Ok(Self(d))
    }
}

impl Drop for Temporaire {
    fn drop(&mut self) {
        // Sous Windows, un fichier peut rester pris un instant après la fermeture.
        for _ in 0..10 {
            if std::fs::remove_dir_all(&self.0).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        eprintln!("dossier d'essai à effacer : {}", self.0.display());
    }
}

fn ouvrir_juge(cfg: &Config, tmp: &Path) -> Result<Juge> {
    Juge::ouvrir(&cfg.home.join("outils").join("python-wasi"), tmp)
        .context("bac à sable (installé par EPREUVES.cmd)")
}

fn lancer_pieges(cfg: &Config) -> Result<()> {
    let tmp = Temporaire::nouveau(cfg, "pieges")?;
    let juge = ouvrir_juge(cfg, &tmp.0.join("juge"))?;
    let enfant = |d: &Path| {
        let mut c = std::process::Command::new(std::env::current_exe()?);
        c.args(["epreuves", "enfant-coffre"]).arg(d);
        Ok(c)
    };
    let v = pieges::tous(&juge, &tmp.0, &enfant, &mut |m| eprintln!("… {m}"))?;
    enregistrer(cfg, "pieges", &pieges::rediger(&v))?;
    let ko = v.iter().filter(|c| !c.reussi).count();
    if ko > 0 {
        bail!("{ko} pièges ont trompé Embryon");
    }
    Ok(())
}

impl Choix {
    /// `possible` : ce que le moteur sait passer, sinon la raison. Une famille impossible est
    /// notée parmi les absences, ou refusée si elle a été demandée.
    fn composition(
        &self,
        possible: &dyn Fn(Famille) -> Result<(), &'static str>,
        absences: &mut Vec<String>,
    ) -> Result<Composition> {
        let mut familles = self.familles.clone();
        if familles.is_empty() {
            for f in Famille::TOUTES.into_iter().filter(|f| !f.a_part()) {
                match possible(f) {
                    Ok(()) => familles.push(f.id().to_owned()),
                    Err(r) => absences.push(format!("{} : {r}", f.nom())),
                }
            }
        }
        if let Some(f) = familles.iter().find(|f| Famille::depuis_id(f).is_none()) {
            bail!("famille inconnue : {f}");
        }
        for f in familles.iter().filter_map(|f| Famille::depuis_id(f)) {
            if let Err(r) = possible(f) {
                bail!("{} : {r}", f.nom());
            }
        }
        Ok(Composition {
            par_famille: if self.rapide { 25 } else { self.par_famille },
            graine: self.graine,
            par_genre: 1,
            familles,
        })
    }

    fn limite(&self, part: f64) -> Option<Instant> {
        self.heures
            .map(|h| Instant::now() + Duration::from_secs_f64((h * part).max(0.0) * 3600.0))
    }
}

/// Tout ce qu'il faut pour poser les questions.
struct Salle {
    juge: Juge,
    dossier: PathBuf,
    epreuves: Vec<banque::Epreuve>,
    composition: Composition,
    absences: Vec<String>,
    _tmp: Temporaire,
}

impl Salle {
    fn ouvrir(
        cfg: &Config,
        choix: &Choix,
        possible: &dyn Fn(Famille) -> Result<(), &'static str>,
    ) -> Result<Self> {
        let tmp = Temporaire::nouveau(cfg, "examen")?;
        let juge = ouvrir_juge(cfg, &tmp.0)?;
        let dossier = banque::dossier(&cfg.evolution.exercices_dir);
        let mut absences = Vec::new();
        let composition = choix.composition(possible, &mut absences)?;
        eprintln!("… préparation des questions");
        let epreuves = examen::composer(&juge, &dossier, &composition, &mut absences)?;
        for a in &absences {
            eprintln!("  non mesuré : {a}");
        }
        if epreuves.is_empty() {
            bail!(
                "aucune épreuve dans {} : lance EPREUVES.cmd",
                dossier.display()
            );
        }
        Ok(Self {
            juge,
            dossier,
            epreuves,
            composition,
            absences,
            _tmp: tmp,
        })
    }

    /// Journal d'un examen semblable et inachevé, sinon un nouveau.
    fn journal(&self, cfg: &Config, m: &dyn Modele) -> Result<PathBuf> {
        let d = mesures(cfg)?;
        for f in examen::precedents(&d).into_iter().rev() {
            let Ok(e) = Examen::lire(&f) else { continue };
            if e.entete.modele == m.nom()
                && e.entete.conditions == m.conditions()
                && e.entete.composition == self.composition
                && e.resultats.len() < self.epreuves.len()
            {
                eprintln!(
                    "… reprise : {} questions déjà faites sur {}",
                    e.resultats.len(),
                    self.epreuves.len()
                );
                return Ok(f);
            }
        }
        // Deux modèles d'un duel peuvent commencer dans la même seconde.
        let nom = stamp();
        Ok((1..)
            .map(|i| match i {
                1 => d.join(format!("examen_{nom}.jsonl")),
                i => d.join(format!("examen_{nom}_{i}.jsonl")),
            })
            .find(|f| !f.exists())
            .unwrap_or_default())
    }

    fn passer(&self, cfg: &Config, m: &mut dyn Modele, limite: Option<Instant>) -> Result<Examen> {
        let f = self.journal(cfg, m)?;
        let rapport = f.with_extension("md");
        // Récrit après chaque question : un arrêt forcé laisse un rapport à jour.
        let tenir = || -> Result<(Examen, String)> {
            let mut e = Examen::lire(&f)?;
            // Les réponses d'avant ce compte, ou données par llama-server.
            for r in e.resultats.iter_mut().filter(|r| r.hesitations == 0) {
                r.hesitations = embryon_llm::doutes(&r.reponse);
            }
            let mut absences = self.absences.clone();
            if e.resultats.len() < self.epreuves.len() {
                absences.push(format!(
                    "{} questions pas encore posées : relance la même commande pour continuer",
                    self.epreuves.len() - e.resultats.len()
                ));
            }
            let t = rapport::rediger(&e, &absences);
            std::fs::write(&rapport, format!("{t}{}", rapport::questions(&e)))?;
            Ok((e, t))
        };
        eprintln!("=== Examen de {} ===", m.nom());
        let e = examen::passer(
            m,
            &self.juge,
            &self.dossier,
            &self.epreuves,
            &self.composition,
            &f,
            limite,
            &mut |faites, total, _, reste| match tenir() {
                Ok((e, _)) if faites % 5 == 0 || faites == total => {
                    let n = |v| e.resultats.iter().filter(|r| r.reussi == v).count();
                    let attente = match n(None) {
                        0 => String::new(),
                        k => format!(", {k} énigmes notées plus tard"),
                    };
                    eprintln!(
                        "  {faites} / {total} : {} justes, {} ratées{attente} ; encore {:.0} min environ",
                        n(Some(true)),
                        n(Some(false)),
                        reste / 60.0
                    );
                }
                Ok(_) => {}
                Err(x) => eprintln!("  rapport non écrit : {x:#}"),
            },
        )?;
        let (_, t) = tenir()?;
        println!(
            "\n{t}\nRapport, question par question : {}\nRéponses : {}",
            rapport.display(),
            f.display()
        );
        Ok(e)
    }
}

fn lancer_examen(cfg: &Config, a: &ArgsExamen, verbose: bool) -> Result<Examen> {
    if a.serveur && a.choix.regle != Regle::Toujours {
        bail!(
            "--regle {} demande le moteur d'Embryon",
            a.choix.regle.nom()
        );
    }
    // Le lecteur d'images du cœur ne va pas avec un autre modèle.
    let lecteur = match a.modele {
        None => cfg.core.mmproj.as_ref().map(|m| cfg.model_path(m)),
        Some(_) => None,
    }
    .filter(|m| m.is_file());
    let salle = Salle::ouvrir(cfg, &a.choix, &|f| match f {
        f if f.visuelle() && a.serveur && a.images.is_none() => Err(SANS_IMAGES),
        f if f.visuelle() && !a.serveur && lecteur.is_none() => {
            Err("aucun lecteur d'images dans la configuration")
        }
        Famille::Outils if !a.serveur => Err("demande --serveur"),
        _ => Ok(()),
    })?;
    let spec = ModelSpec {
        file: a.modele.clone().unwrap_or_else(|| cfg.core.file.clone()),
        ..cfg.core.clone()
    };
    let reflexion = a.choix.reflexion.unwrap_or(spec.reflexion as usize);
    if a.serveur {
        let mut s = servir(
            cfg,
            &spec.file,
            a.experts_ram
                .map_or(Placement::Auto, Placement::ExpertsEnRam),
            a.images.as_deref(),
            reflexion,
            a.choix.temperature.unwrap_or(0.0),
        )?;
        return salle.passer(cfg, &mut s, a.choix.limite(1.0));
    }
    let temperature = a.choix.temperature.unwrap_or(1.0);
    let engine = Engine::new(verbose)?;
    let chemin = cfg.model_path(&spec.file);
    let mut model = engine.load(&chemin, &embryon_runtime::options_chargement(&spec))?;
    let nom = chemin
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let mut experts = Vec::new();
    if !a.sans_experts {
        let registre = Registre::charger(&cfg.dossier_experts(&chemin)).unwrap_or_default();
        for e in registre.actifs(&nom) {
            let Some(v) = e.courante() else { continue };
            // Un expert personnel est scellé par le coffre, qui reste fermé ici.
            match embryon_runtime::scelles::charger_lora(&mut model, None, &v.adaptateur) {
                Ok(l) => experts.push((e.clone(), l)),
                Err(x) => eprintln!("  expert {} non mesuré : {x:#}", e.id),
            }
        }
    }
    let mut session = model.chat(
        &SessionOptions {
            n_ctx: CONTEXTE,
            ..SessionOptions::default()
        },
        "",
        temperature,
    )?;
    session.arreter_les_doutes(a.choix.doutes_max);
    // Chargé seulement si des questions s'en servent : il prend de la mémoire.
    let vision = match lecteur {
        Some(f) if salle.epreuves.iter().any(|e| !e.images.is_empty()) => Some(model.vision(&f)?),
        _ => None,
    };
    let mut m = Local {
        session,
        vision,
        temperature,
        experts,
        actif: None,
        fichier: nom,
        reflexion,
        regle: a.choix.regle,
        francais: a.choix.francais,
        doutes_max: a.choix.doutes_max,
    };
    salle.passer(cfg, &mut m, a.choix.limite(1.0))
}

/// Le moteur d'Embryon, avec l'expert que son aiguilleur choisirait.
struct Local<'m> {
    session: ChatSession<'m>,
    vision: Option<Vision>,
    temperature: f32,
    experts: Vec<(Expert, LlamaLoraAdapter)>,
    actif: Option<usize>,
    fichier: String,
    reflexion: usize,
    regle: Regle,
    francais: bool,
    doutes_max: Option<usize>,
}

/// Consigne ajoutée par `--francais`.
const EN_FRANCAIS: &str = " Rédige tout en français : ton raisonnement, tes vérifications et les \
                           commentaires du code. Garde telle quelle la forme demandée pour la \
                           réponse finale.";

impl Modele for Local<'_> {
    fn nom(&self) -> String {
        let mut n = self.fichier.clone();
        for (e, _) in &self.experts {
            let v = e.courante().map_or(0, |v| v.numero);
            n.push_str(&format!(" + {} v{v}", e.id));
        }
        n
    }

    fn conditions(&self) -> Conditions {
        Conditions {
            moteur: "moteur d'Embryon".into(),
            reflexion: self.reflexion,
            regle: self.regle,
            contexte: CONTEXTE,
            temperature: self.temperature,
            francais: self.francais,
            doutes_max: self.doutes_max,
        }
    }

    /// Autant qu'à Jérémie : une limite plus basse mesurerait la limite.
    fn limite(&self, _: &banque::Epreuve) -> usize {
        embryon_runtime::agent::REPONSE_MAX
    }

    fn repondre(&mut self, e: &banque::Epreuve) -> Result<Reponse> {
        let (famille, consigne) = (e.famille, e.consigne.as_str());
        let voulu = Aiguilleur::default()
            .choisir(self.experts.iter().map(|(e, _)| e), consigne, None)
            .and_then(|c| self.experts.iter().position(|(e, _)| e.id == c.expert));
        if voulu != self.actif {
            if let Some(i) = self.actif.take() {
                self.session.clear_lora(&mut self.experts[i].1)?;
            }
            if let Some(i) = voulu {
                self.session.set_lora(&mut self.experts[i].1, 1.0)?;
            }
            self.actif = voulu;
        }
        let mut systeme = famille.systeme().to_owned();
        if self.francais {
            systeme.push_str(EN_FRANCAIS);
        }
        // Le jugement coûte du temps : il compte dans la durée de la réponse.
        let (debut, avant) = (Instant::now(), crate::pauses::total());
        // Comme avec Jérémie : la même invite, puis la réflexion choisie pour ce message.
        self.session
            .preparer(&systeme, &[], Vec::new(), self.reflexion);
        let permise = if self.regle == Regle::Toujours {
            self.reflexion
        } else {
            let spec = embryon_core::config::ModelSpec {
                reflexion: self.reflexion as u32,
                reflexion_jugee: self.regle == Regle::Jugement,
                reflexion_secondes: 0,
                ..Default::default()
            };
            let stop = std::sync::atomic::AtomicBool::new(false);
            embryon_runtime::reflexion::choisir(
                &mut self.session,
                &spec,
                consigne,
                consigne,
                false,
                0.0,
                &stop,
            )?
        };
        self.session.set_direct(permise == 0);
        self.session.plafonner_reflexion(permise);
        let max = self.limite(e);
        let (texte, s) = if e.images.is_empty() {
            self.session.ask(consigne, max, |_| {})?
        } else {
            let vision = self.vision.as_mut().context(SANS_IMAGES)?;
            let octets = e.octets()?;
            let images: Vec<ImageInput<'_>> = octets.iter().map(|o| ImageInput::Bytes(o)).collect();
            // Embryon reçoit les images d'abord, puis le texte.
            let message = format!("{}{consigne}", e.legendes());
            self.session
                .ask_with_images(vision, &images, &message, max, |_| {})?
        };
        // La carte est mise en pause en suspendant ce programme.
        let pause = crate::pauses::total() - avant;
        Ok(Reponse {
            hesitations: embryon_llm::doutes(&texte),
            doute: s.doute,
            texte,
            jetons: s.gen_tokens,
            pensees: s.pensees,
            permise,
            duree: debut.elapsed().as_secs_f64(),
            lecture: s.prompt_tokens as f64 / s.prompt_tps.max(1e-9),
            pause,
            coupee: s.tronquee,
        })
    }
}

/// Mémoire vive toujours laissée à Windows.
pub(crate) const RAM_MIN: u64 = 1536 << 20;

/// Pourquoi les questions en images manquent.
const SANS_IMAGES: &str = "lecteur d'images non donné (--images)";

fn servir(
    cfg: &Config,
    modele: &Path,
    placement: Placement,
    images: Option<&Path>,
    reflexion: usize,
    temperature: f32,
) -> Result<Serveur> {
    let programme = cfg
        .home
        .join("outils")
        .join("llama-server")
        .join(serveur::PROGRAMME);
    if !programme.is_file() {
        bail!(
            "llama-server absent ({}) : lance EPREUVES.cmd duel",
            programme.display()
        );
    }
    let chemin = cfg.model_path(modele);
    eprintln!("… chargement de {}", chemin.display());
    Serveur::demarrer(
        &programme,
        &chemin,
        Reglages {
            contexte: CONTEXTE,
            reflexion,
            temperature,
            placement,
            images: images.map(|f| cfg.model_path(f)),
            ram_min: RAM_MIN,
            chargement: Duration::from_secs(15 * 60),
        },
        &mesures(cfg)?.join("llama-server.log"),
    )
}

fn duel(cfg: &Config, a: &ArgsDuel) -> Result<()> {
    if a.choix.regle != Regle::Toujours {
        bail!(
            "--regle {} demande le moteur d'Embryon",
            a.choix.regle.nom()
        );
    }
    if !matches!(a.experts_ram.len(), 0 | 2) {
        bail!("--experts-ram attend deux nombres, pour A puis B (ex. 4,8)");
    }
    if !matches!(a.images.len(), 0 | 2) {
        bail!("--images attend deux fichiers mmproj, pour A puis B, séparés par une virgule");
    }
    let salle = Salle::ouvrir(cfg, &a.choix, &|f| {
        if f.visuelle() && a.images.is_empty() {
            Err(SANS_IMAGES)
        } else {
            Ok(())
        }
    })?;
    let reflexion = a.choix.reflexion.unwrap_or(cfg.core.reflexion as usize);
    // Les deux fichiers sont vérifiés avant des heures de calcul.
    for m in [&a.a, &a.b].into_iter().chain(&a.images) {
        let f = cfg.model_path(m);
        if !f.is_file() {
            bail!("modèle introuvable : {}", f.display());
        }
    }
    let mut examens = Vec::new();
    for (i, m) in [&a.a, &a.b].into_iter().enumerate() {
        let placement = a
            .experts_ram
            .get(i)
            .map_or(Placement::Auto, |n| Placement::ExpertsEnRam(*n));
        let mut s = servir(
            cfg,
            m,
            placement,
            a.images.get(i).map(PathBuf::as_path),
            reflexion,
            a.choix.temperature.unwrap_or(0.0),
        )?;
        examens.push(salle.passer(cfg, &mut s, a.choix.limite(0.5))?);
    }
    enregistrer(cfg, "duel", &rapport::comparer(&examens[0], &examens[1]))
}
