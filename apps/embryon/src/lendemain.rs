//! Ce qu'Embryon retient d'une journée, plusieurs fois de suite.
//!
//! La journée est écrite d'avance : seuls la relecture, le rappel et la réponse du lendemain
//! passent par le modèle. Chaque passage change l'ordre et le bruit autour des faits.

use anyhow::Result;
use embryon_core::Config;
use embryon_llm::{Engine, SessionOptions};
use embryon_memory::{KdfParams, Memory, Vault};
use embryon_runtime::{contexte, index::prepare_index, options_chargement, souvenirs};

use crate::epreuves::{enregistrer, Temporaire};
use crate::journee::{a_jour, contient, long_texte, CORRIGES, DIFFICILES, FAITS};

#[derive(clap::Args, Clone)]
pub struct Args {
    /// Nombre de journées.
    #[arg(long, default_value_t = 5)]
    fois: usize,
    /// Longs documents entre deux faits.
    #[arg(long, default_value_t = 2)]
    documents: usize,
}

/// Petites choses dites en passant, quatre par journée : (phrase, question, attendu).
const PETITS: [(&str, &str, &str); 12] = [
    (
        "La voiture est garée au niveau -2, place 47.",
        "Où est garée ma voiture ?",
        "47",
    ),
    (
        "Je dois 40 euros à Paul.",
        "Combien est-ce que je dois à Paul ?",
        "40",
    ),
    (
        "Mon train pour Lyon part lundi à 7 h 12.",
        "À quelle heure part mon train pour Lyon ?",
        "7 h 12|7:12|07:12|7 heures 12",
    ),
    (
        "Le double des clés est chez la gardienne.",
        "Qui a le double de mes clés ?",
        "gardienne",
    ),
    (
        "Je dois rendre les livres à la bibliothèque avant samedi.",
        "Qu'est-ce que je dois rendre, et où ?",
        "livres",
    ),
    (
        "J'ai prêté ma perceuse à mon voisin Loïc.",
        "À qui ai-je prêté ma perceuse ?",
        "Loïc",
    ),
    (
        "Je lis Germinal, j'en suis au chapitre 9.",
        "À quel chapitre de Germinal en suis-je ?",
        "9|neuf",
    ),
    (
        "Il ne reste plus de croquettes pour le chat.",
        "Qu'est-ce qui manque pour le chat ?",
        "croquette",
    ),
    (
        "J'ai promis à Karim de l'aider à déménager dimanche.",
        "Qu'ai-je promis à Karim ?",
        "déménage",
    ),
    (
        "Ma voisine garde mes plantes jusqu'à dimanche.",
        "Qui garde mes plantes ?",
        "voisine",
    ),
    (
        "J'ai laissé mon parapluie au restaurant.",
        "Où ai-je laissé mon parapluie ?",
        "restaurant",
    ),
    (
        "Mon contrôle technique est à refaire avant le 15 février.",
        "Mon contrôle technique est à refaire avant quand ?",
        "15 février|15/02|15 02",
    ),
];

/// Les petites choses de la journée `n` : toutes passent en trois journées.
fn petits(n: usize) -> impl Iterator<Item = &'static (&'static str, &'static str, &'static str)> {
    (0..4).map(move |i| &PETITS[(n * 4 + i) % PETITS.len()])
}

/// Une journée écrite d'avance : (Jérémie, Embryon).
fn journee_ecrite(n: usize, documents: usize) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = Vec::new();
    let mut dire = |q: &str, r: String| v.push((q.to_owned(), r));
    for (avant, ..) in CORRIGES {
        dire(avant, "C'est noté.".into());
    }
    for i in 0..FAITS.len() {
        // Chaque passage commence par un autre fait.
        dire(FAITS[(i + n) % FAITS.len()].0, "J'ai bien noté.".into());
        if let Some((phrase, ..)) = petits(n).nth(i) {
            dire(phrase, "D'accord.".into());
        }
        for j in 0..documents {
            let k = n * 20 + i * 2 + j;
            let serie = format!("KX-{}", 1000 + k * 37);
            dire(
                &format!(
                    "{}\nQuel est le numéro de série du compresseur ? Réponds seulement par le numéro.",
                    long_texte(k, &format!("Le compresseur porte le numéro de série {serie}."))
                ),
                serie,
            );
        }
    }
    for (_, apres, ..) in CORRIGES {
        dire(
            apres,
            "C'est noté, je retiens la nouvelle information.".into(),
        );
    }
    if documents > 0 {
        // Un long brouillon, comme celui vu sur la carte le 29/12.
        let brouillon = (0..400)
            .map(|k| format!("Let's check a_{k} = {} and the ratio. ", k * k + n))
            .collect::<String>();
        dire(DIFFICILES[1].0, brouillon);
    }
    dire(
        "Donne-moi une idée de dîner rapide, en une phrase.",
        "Une omelette aux herbes avec une salade verte.".into(),
    );
    v
}

pub fn run(cfg: &Config, a: &Args, verbose: bool) -> Result<()> {
    let tmp = Temporaire::nouveau(cfg, "lendemain")?;
    let engine = Engine::new(verbose)?;
    let model = engine.load(
        &cfg.model_path(&cfg.core.file),
        &options_chargement(&cfg.core),
    )?;
    let sens = engine.load(
        &cfg.model_path(&cfg.memory.embedding_model),
        &embryon_llm::LoadOptions {
            n_gpu_layers: 0,
            ..Default::default()
        },
    )?;
    let mut embedder = sens.embedder()?;
    let opts = SessionOptions {
        n_ctx: 12_288,
        ..SessionOptions::default()
    };
    let mut session = model.chat(&opts, "", 1.0)?;
    let (mut faits, mut dits, mut corriges, mut details) = (0, 0, 0, String::new());
    for n in 0..a.fois {
        let dossier = tmp.0.join(format!("coffre-{n}"));
        let (coffre, _) =
            Vault::create(&dossier, "essai-embryon", KdfParams::insecure_for_tests())?;
        let mut memoire = Memory::open(&coffre)?;
        prepare_index(cfg, &mut memoire, &mut embedder)?;
        let c = memoire.new_conversation()?;
        for (q, r) in journee_ecrite(n, a.documents) {
            memoire.add_message(c, "user", &q)?;
            memoire.add_message(c, "assistant", &r)?;
        }
        let debut = std::time::Instant::now();
        let retenus = souvenirs::extract(&mut session, &memoire, Some(&mut embedder), c, None)?;
        // Comme à la fermeture de la fenêtre.
        let arret = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        souvenirs::consolider(&mut session, &memoire, &mut embedder, arret)?;
        eprintln!(
            "== Journée {} : {} souvenirs en {:.0} s",
            n + 1,
            retenus.len(),
            debut.elapsed().as_secs_f64()
        );
        details.push_str(&format!("\n## Journée {}\n\nRetenu :\n\n", n + 1));
        for r in &retenus {
            details.push_str(&format!("- {r}\n"));
        }
        details.push_str("\nRemplacé ou regroupé :\n\n");
        for (contenu, raison) in memoire.archives(50)? {
            details.push_str(&format!("- {contenu} ({raison})\n"));
        }
        details.push_str("\nLe lendemain :\n\n");
        let mut demander = |question: &str| -> Result<(String, Vec<String>)> {
            let v = embedder.embed(question)?;
            let trouves = souvenirs::recall(cfg, &memoire, Some(&v), question)?;
            session.preparer(
                "Tu es Embryon, l'IA personnelle de Jérémie. Tu réponds en français, brièvement.",
                &[],
                Vec::new(),
                0,
            );
            let m = format!(
                "(Pour toi : nous sommes le {}.)\n\n{}",
                contexte::jour(chrono::Local::now().date_naive()),
                souvenirs::with_memories(question, &trouves)
            );
            let r = session.ask(&m, 200, |_| {})?.0;
            let fournis = trouves.into_iter().map(|t| t.content).collect();
            Ok((r, fournis))
        };
        let mut noter = |question: &str, reponse: &str, juste: bool, fournis: &[String]| {
            let marque = if juste { "ok" } else { "FAUX" };
            eprintln!("  {marque:4} {question} → {}", reponse.trim());
            details.push_str(&format!("- {marque} : {question} → {}\n", reponse.trim()));
            if !juste {
                // De quoi distinguer un souvenir pas retrouvé d'une mauvaise lecture.
                details.push_str(&format!(
                    "  - souvenirs fournis : {}\n",
                    fournis.join(" / ")
                ));
            }
        };
        for (_, question, attendu) in FAITS {
            let (r, fournis) = demander(question)?;
            let ok = contient(&r, attendu);
            faits += usize::from(ok);
            noter(question, &r, ok, &fournis);
        }
        for (_, question, attendu) in petits(n) {
            let (r, fournis) = demander(question)?;
            let ok = contient(&r, attendu);
            dits += usize::from(ok);
            noter(question, &r, ok, &fournis);
        }
        for (_, _, question, nouveau, ancien) in CORRIGES {
            let (r, fournis) = demander(question)?;
            let ok = a_jour(&r, nouveau, ancien);
            corriges += usize::from(ok);
            noter(question, &r, ok, &fournis);
        }
    }
    let (f, c) = (a.fois * FAITS.len(), a.fois * CORRIGES.len());
    enregistrer(
        cfg,
        "lendemain",
        &format!(
            "# Le lendemain : {faits} faits rappelés sur {f}, {dits} petites choses \
             sur {}, {corriges} faits corrigés à jour sur \
             {c}\n{details}",
            a.fois * 4
        ),
    )
}
