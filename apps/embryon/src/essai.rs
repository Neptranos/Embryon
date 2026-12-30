//! `embryon essai` : vérifie la phase 2 de bout en bout, sans toucher au vrai coffre.
//!
//! 1. Mémoire par le sens : bge-m3 retrouve des souvenirs à partir de questions reformulées.
//! 2. Agent complet (celui de la fenêtre) dans un coffre temporaire : création du coffre,
//!    discussion, image, extraction des souvenirs à la fermeture, puis réouverture et rappel.
//! 3. Outils (phase 4) : le modèle appelle un outil au format natif de Gemma 4 et se sert
//!    de sa réponse (texte, et image si le lecteur d'images est là).

use std::io::Write;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use embryon_core::Config;
use embryon_llm::Engine;
use embryon_memory::{KdfParams, Memory, MemoryKind, Vault};
use embryon_runtime::agent::{self, Event, Request};
use embryon_runtime::index::{load_embedder_model, prepare_index};
use embryon_runtime::outils::{ToolBox, ToolOutput};

/// Outils factices de l'essai : un code que le modèle ne peut pas deviner, et un
/// « écran » qui montre l'image d'essai.
#[derive(Default)]
struct OutilsEssai {
    /// Une « création d'image » a été demandée : à lancer carte graphique libérée.
    image_demandee: bool,
    /// Mis à vrai par le travail une fois exécuté (modèle déchargé).
    image_faite: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl ToolBox for OutilsEssai {
    fn specs(&self) -> Vec<embryon_llm::ToolSpec> {
        vec![
            embryon_llm::ToolSpec::new(
                "code_du_jour",
                "Donne le code secret du jour de Jérémie.",
                vec![],
            ),
            embryon_llm::ToolSpec::new(
                "creer_image",
                "Crée une image à partir d'une description et la montre à Jérémie.",
                vec![embryon_llm::ToolParam::required(
                    "description",
                    embryon_llm::ParamType::String,
                    "Description de l'image",
                )],
            ),
            embryon_llm::ToolSpec::new(
                "regarder_ecran",
                "Prend une capture de l'écran de Jérémie et te la montre.",
                vec![],
            ),
        ]
    }

    fn consignes(&self) -> String {
        "Tu as des outils : utilise-les quand une question en a besoin.".into()
    }

    fn call(&mut self, call: &embryon_llm::ToolCall) -> ToolOutput {
        match call.name.as_str() {
            "code_du_jour" => ToolOutput::ok("code", serde_json::json!({"code": "ZEBRE-7314"})),
            "creer_image" => {
                self.image_demandee = true;
                ToolOutput::ok(
                    "image en préparation",
                    serde_json::json!({"resultat": "image en préparation, elle s'affichera après ta réponse"}),
                )
            }
            "regarder_ecran" => ToolOutput::ok(
                "capture",
                serde_json::json!({"statut": "capture de l'écran jointe"}),
            )
            .with_image(IMAGE.to_vec()),
            other => ToolOutput::erreur(format!("outil inconnu : {other}")),
        }
    }

    fn travaux_gpu(&mut self) -> Vec<embryon_runtime::outils::TravailGpu> {
        if !std::mem::take(&mut self.image_demandee) {
            return Vec::new();
        }
        let faite = self.image_faite.clone();
        vec![Box::new(move || {
            println!("  [carte graphique libérée : « dessin » factice]");
            faite.store(true, std::sync::atomic::Ordering::SeqCst);
            None
        })]
    }
}

#[derive(clap::Args)]
pub struct Args {
    /// Utilise le modèle réflexe (Gemma 4 E4B) au lieu du cœur.
    #[arg(long)]
    reflex: bool,
    /// Modèle GGUF à utiliser à la place (remplace celui du réflexe ; sans lecteur d'images).
    #[arg(long)]
    modele: Option<PathBuf>,
    /// Saute l'essai d'image.
    #[arg(long)]
    sans_image: bool,
    /// Délai maximal par réponse, en minutes.
    #[arg(long, default_value_t = 30)]
    minutes: u64,
}

const IMAGE: &[u8] = include_bytes!("../../../data/essai/cercle-rouge-42.png");
const MOT_DE_PASSE: &str = "essai-embryon-2026";

/// Souvenirs et questions reformulées : (souvenir, question qui doit le retrouver).
const PAIRES: &[(&str, &str)] = &[
    (
        "Jérémie a une carte graphique AMD Radeon RX 6900 XT.",
        "Quel matériel graphique est dans mon ordinateur ?",
    ),
    (
        "Le chat de Jérémie s'appelle Pixel.",
        "Comment se nomme mon animal de compagnie ?",
    ),
    (
        "Jérémie boit son café sans sucre.",
        "Comment est-ce que je prends mon expresso ?",
    ),
    (
        "Jérémie habite près de la mer.",
        "Est-ce que je vis à côté de l'océan ?",
    ),
    (
        "Jérémie apprend le japonais.",
        "Quelle langue étrangère est-ce que j'étudie ?",
    ),
];

pub fn run(cfg: &Config, args: Args, verbose: bool) -> Result<()> {
    // Dans le dossier d'Embryon, jamais sur un autre disque ; effacé en sortant.
    let dossier = crate::epreuves::Temporaire::nouveau(cfg, "essai")?;
    let tmp = dossier.0.clone();
    let resultat = (|| {
        let mut verdicts = Vec::new();
        verdicts.push(("mémoire par le sens", essai_memoire(cfg, &tmp, verbose)?));
        verdicts.extend(essai_agent(cfg, &tmp, &args)?);
        Ok::<_, anyhow::Error>(verdicts)
    })();
    drop(dossier);
    let verdicts = resultat?;

    println!("\n=== Bilan de l'essai ===");
    let mut ok = true;
    for (nom, reussi) in &verdicts {
        println!("{} {nom}", if *reussi { "RÉUSSI" } else { "ÉCHEC " });
        ok &= *reussi;
    }
    if !ok {
        bail!("au moins un essai a échoué");
    }
    println!("Tous les essais sont réussis.");
    Ok(())
}

fn essai_memoire(cfg: &Config, tmp: &std::path::Path, verbose: bool) -> Result<bool> {
    println!("== 1) Mémoire par le sens (bge-m3) ==");
    let engine = Engine::new(verbose)?;
    let Some(model) = load_embedder_model(cfg, &engine) else {
        bail!(
            "modèle d'embeddings introuvable : {}",
            cfg.model_path(&cfg.memory.embedding_model).display()
        );
    };
    let mut emb = model.embedder()?;
    let dir = tmp.join("memoire");
    let (vault, _) = Vault::create(&dir, MOT_DE_PASSE, KdfParams::insecure_for_tests())?;
    let mut memory = Memory::open(&vault)?;
    prepare_index(cfg, &mut memory, &mut emb)?;
    let mut ids = Vec::new();
    for (fait, _) in PAIRES {
        let v = emb.embed(fait)?;
        ids.push(memory.add_memory(MemoryKind::Fait, fait, 3, None, Some(&v))?);
    }
    let mut bons = 0;
    for ((fait, question), id) in PAIRES.iter().zip(&ids) {
        let v = emb.embed(question)?;
        let hits = memory.search_by_embedding(&v, 1)?;
        let (trouve, dist) = hits
            .first()
            .map(|(m, d)| (m.id, *d))
            .unwrap_or((-1, f64::NAN));
        let ok = trouve == *id && dist <= cfg.memory.max_distance;
        bons += usize::from(ok);
        println!(
            "  {} « {question} » → {} (distance {dist:.3})",
            if ok { "ok " } else { "RATÉ" },
            if trouve == *id {
                fait
            } else {
                "autre souvenir"
            }
        );
    }
    println!("  {bons}/{} souvenirs retrouvés", PAIRES.len());
    Ok(bons + 1 >= PAIRES.len())
}

struct Agent {
    handle: agent::AgentHandle,
    rx: Receiver<Event>,
    delai: Duration,
    /// Le début de la conversation a été résumé au moins une fois.
    resume: std::cell::Cell<bool>,
}

impl Agent {
    fn start(cfg: &Config, reflex: bool, delai: Duration) -> Self {
        Self::start_with(cfg, reflex, delai, None)
    }

    fn start_with(
        cfg: &Config,
        reflex: bool,
        delai: Duration,
        tools: Option<Box<dyn ToolBox>>,
    ) -> Self {
        let (tx, rx) = channel();
        let handle = agent::spawn_with_tools(cfg.clone(), reflex, tools, move |ev| {
            let _ = tx.send(ev);
        });
        Self {
            handle,
            rx,
            delai,
            resume: Default::default(),
        }
    }

    /// Attend un événement choisi ; affiche la progression, échoue sur une erreur.
    fn attendre<T>(&self, mut choisir: impl FnMut(Event) -> Option<T>) -> Result<T> {
        let fin = Instant::now() + self.delai;
        loop {
            let reste = fin.saturating_duration_since(Instant::now());
            let ev = self
                .rx
                .recv_timeout(reste)
                .context("délai dépassé en attendant l'agent")?;
            match ev {
                Event::Error { message } | Event::Echec { message, .. } => {
                    bail!("erreur de l'agent : {message}")
                }
                Event::Progress { message } | Event::Info { message } => {
                    if message.contains("Je résume le début") {
                        self.resume.set(true);
                    }
                    println!("  … {message}")
                }
                Event::ToolCall { name, args } => println!("\n  [outil] {name} {args}"),
                Event::ToolDone { name, ok, resume } => {
                    println!(
                        "  [outil] {name} → {} {resume}",
                        if ok { "ok" } else { "échec" }
                    )
                }
                Event::Token { text } if text.is_empty() => {
                    println!("\n  (réflexion du modèle effacée, la réponse suit)");
                }
                Event::Token { text } => {
                    // Réponse affichée au fil de l'eau : utile pour diagnostiquer une lenteur.
                    print!("{text}");
                    let _ = std::io::stdout().flush();
                }
                other => {
                    if let Some(t) = choisir(other) {
                        return Ok(t);
                    }
                }
            }
        }
    }

    fn demander(&self, text: &str, image: Option<Vec<u8>>) -> Result<String> {
        println!("  > {text}");
        let debut = Instant::now();
        self.handle.send(Request::Send {
            text: text.into(),
            image,
            id: 0,
            contexte: None,
        });
        let r = self.attendre(|ev| match ev {
            Event::Answer {
                text,
                gen_tps,
                memories_used,
                ..
            } => Some((text, gen_tps, memories_used)),
            _ => None,
        })?;
        println!(
            "\n  < ({:.1} tokens/s, {} souvenir(s) rappelé(s), {:.0} s)",
            r.1,
            r.2,
            debut.elapsed().as_secs_f64()
        );
        Ok(r.0)
    }

    fn fermer(self) -> Result<Vec<String>> {
        self.handle.send(Request::Quit);
        let retenus = self.attendre(|ev| match ev {
            Event::Closed { retained } => Some(retained),
            _ => None,
        })?;
        // Laisse le fil de l'agent libérer llama.cpp avant une nouvelle ouverture.
        std::thread::sleep(Duration::from_secs(3));
        Ok(retenus)
    }
}

fn contient(texte: &str, mots: &[&str]) -> bool {
    let t = texte.to_lowercase();
    mots.iter().any(|m| t.contains(m))
}

fn essai_agent(
    cfg: &Config,
    tmp: &std::path::Path,
    args: &Args,
) -> Result<Vec<(&'static str, bool)>> {
    let mut cfg = cfg.clone();
    cfg.home = tmp.join("agent");
    let reflex = args.reflex || args.modele.is_some();
    if let Some(m) = &args.modele {
        cfg.reflex.file = m.clone();
        cfg.reflex.mmproj = None;
    }
    let delai = Duration::from_secs(args.minutes * 60);
    let mut verdicts = Vec::new();

    println!("\n== 2) Agent complet : première conversation ==");
    let a = Agent::start(&cfg, reflex, delai);
    a.attendre(|ev| matches!(ev, Event::Status { .. }).then_some(()))?;
    a.handle.send(Request::Create {
        naissance: false,
        password: MOT_DE_PASSE.into(),
    });
    a.attendre(|ev| matches!(ev, Event::Unlocked { .. }).then_some(()))?;
    let vision = a.attendre(|ev| match ev {
        Event::Ready { vision, model, .. } => {
            println!("  modèle : {model}");
            Some(vision)
        }
        _ => None,
    })?;
    a.demander(
        "Retiens bien ceci : mon oiseau préféré est le colibri, et mon chat s'appelle Pixel.",
        None,
    )?;
    if args.sans_image || !vision {
        println!("  (essai d'image sauté)");
    } else {
        let r = a.demander(
            "Décris cette image en une phrase : quelle forme, quelle couleur, quel nombre ?",
            Some(IMAGE.to_vec()),
        )?;
        verdicts.push((
            "lecture d'image",
            contient(&r, &["rouge", "red"]) && r.contains("42"),
        ));
    }
    println!("  fermeture : relecture de la conversation…");
    let retenus = a.fermer()?;
    for s in &retenus {
        println!("  retenu : {s}");
    }
    verdicts.push((
        "extraction des souvenirs à la fermeture",
        retenus.iter().any(|s| contient(s, &["colibri", "pixel"])),
    ));

    println!("\n== 3) Agent complet : réouverture et rappel ==");
    let a = Agent::start(&cfg, reflex, delai);
    a.attendre(|ev| match ev {
        Event::Status { vault_exists } => Some(vault_exists),
        _ => None,
    })?
    .then_some(())
    .context("le coffre créé n'a pas été retrouvé")?;
    a.handle.send(Request::Unlock {
        password: MOT_DE_PASSE.into(),
    });
    a.attendre(|ev| matches!(ev, Event::Unlocked { .. }).then_some(()))?;
    a.attendre(|ev| matches!(ev, Event::Ready { .. }).then_some(()))?;
    let r = a.demander(
        "Quel est mon oiseau préféré ? Réponds en quelques mots.",
        None,
    )?;
    verdicts.push((
        "rappel d'un souvenir d'une conversation à l'autre",
        contient(&r, &["colibri"]),
    ));
    a.fermer()?;

    println!("\n== 4) Outils (format natif de Gemma 4) ==");
    let outils = OutilsEssai::default();
    let image_faite = outils.image_faite.clone();
    let a = Agent::start_with(&cfg, reflex, delai, Some(Box::new(outils)));
    a.attendre(|ev| matches!(ev, Event::Status { .. }).then_some(()))?;
    a.handle.send(Request::Unlock {
        password: MOT_DE_PASSE.into(),
    });
    a.attendre(|ev| matches!(ev, Event::Unlocked { .. }).then_some(()))?;
    a.attendre(|ev| matches!(ev, Event::Ready { .. }).then_some(()))?;
    let r = a.demander(
        "Quel est mon code secret du jour ? Utilise ton outil, puis donne-moi le code.",
        None,
    )?;
    verdicts.push(("appel d'outil et usage de sa réponse", r.contains("7314")));
    let _ = a.demander(
        "Crée-moi une image d'un phare au coucher du soleil avec ton outil.",
        None,
    )?;
    // Le modèle a été déchargé puis rechargé avec la conversation restaurée.
    let r = a.demander(
        "Sans utiliser d'outil : quel était mon code secret du jour, donné plus tôt ?",
        None,
    )?;
    verdicts.push((
        "pause de la carte graphique (image) puis reprise de la conversation",
        image_faite.load(std::sync::atomic::Ordering::SeqCst) && r.contains("7314"),
    ));
    if args.sans_image || !vision {
        println!("  (outil avec image sauté)");
    } else {
        let r = a.demander(
            "Regarde mon écran : quel nombre y vois-tu, et de quelle couleur est le cercle ?",
            None,
        )?;
        verdicts.push((
            "outil qui renvoie une image (capture d'écran)",
            contient(&r, &["rouge", "red"]) && r.contains("42"),
        ));
    }
    a.fermer()?;

    println!("\n== 5) Longue conversation : résumé, puis suite ==");
    // Petit contexte : quelques longs messages suffisent à le remplir.
    cfg.core.n_ctx = 4096;
    cfg.reflex.n_ctx = 4096;
    cfg.home = tmp.join("longue");
    let a = Agent::start(&cfg, reflex, delai);
    a.attendre(|ev| matches!(ev, Event::Status { .. }).then_some(()))?;
    a.handle.send(Request::Create {
        naissance: false,
        password: MOT_DE_PASSE.into(),
    });
    a.attendre(|ev| matches!(ev, Event::Ready { .. }).then_some(()))?;
    a.demander(
        "On prépare mon projet Tournesol : la réunion est le 14 mars à Lyon et le budget est de \
         5821 euros. Réponds en une phrase.",
        None,
    )?;
    let remplissage =
        "Le jardin est calme ce matin, le vent passe dans les arbres et rien ne presse. ";
    for i in 1..=5 {
        a.demander(
            &format!(
                "Texte n° {i}, sans importance :\n{}\nRéponds seulement : lu.",
                remplissage.repeat(35)
            ),
            None,
        )?;
    }
    let r = a.demander(
        "Rappelle-moi le budget et la ville de la réunion de mon projet Tournesol.",
        None,
    )?;
    let chiffres: String = r.chars().filter(char::is_ascii_digit).collect();
    verdicts.push((
        "longue conversation : début résumé sans perdre l'essentiel",
        a.resume.get() && chiffres.contains("5821") && contient(&r, &["lyon"]),
    ));
    a.fermer()?;
    Ok(verdicts)
}
