//! Compare trois façons de fermer une réflexion trop longue, avec le vrai modèle.
//!
//! Chaque question laisse au modèle trop peu de place pour réfléchir : il est coupé en plein
//! brouillon de code. Une bonne fermeture donne quand même une réponse entière.

use std::time::Instant;

use anyhow::Result;
use embryon_core::Config;
use embryon_llm::{Engine, FinReflexion, SessionOptions};

use crate::epreuves::enregistrer;
use crate::journee::{abimee, bouts};

#[derive(clap::Args, Clone)]
pub struct Args {
    /// Passages sur les six questions, pour chaque façon de fermer.
    #[arg(long, default_value_t = 2)]
    fois: usize,
    /// Modèle réflexe (E4B) au lieu du cœur.
    #[arg(long)]
    reflex: bool,
}

const QUESTIONS: [&str; 6] = [
    "Écris une fonction Python qui fusionne deux listes triées, avec un exemple.",
    "Écris une fonction Python qui trouve le plus court chemin dans un labyrinthe, avec un exemple.",
    "Écris une fonction Python qui évalue une expression avec des parenthèses, avec un exemple.",
    "Écris une fonction Python qui trie une liste par tas, sans module, avec un exemple.",
    "Écris une fonction Python qui résout un sudoku, avec un exemple.",
    "Écris une fonction Python qui découpe un texte en lignes de 80 lettres au plus, avec un exemple.",
];
/// Budgets de réflexion : la coupure tombe à des endroits différents du brouillon.
const BUDGETS: [usize; 3] = [192, 320, 512];
const MAX: usize = 2560;

#[derive(Default)]
struct Compte {
    coupees: usize,
    abimees: usize,
    secondes: f64,
}

pub fn run(cfg: &Config, a: &Args, verbose: bool) -> Result<()> {
    let spec = if a.reflex { &cfg.reflex } else { &cfg.core };
    let engine = Engine::new(verbose)?;
    let model = engine.load(
        &cfg.model_path(&spec.file),
        &embryon_runtime::options_chargement(spec),
    )?;
    let opts = SessionOptions {
        n_ctx: 8192,
        ..SessionOptions::default()
    };
    let mut s = model.chat(&opts, "", 1.0)?;
    let fins = [
        FinReflexion::Nette,
        FinReflexion::Ligne,
        FinReflexion::Phrase,
    ];
    let mut comptes: [Compte; 3] = Default::default();
    let mut details = String::new();
    for n in 0..a.fois * QUESTIONS.len() {
        let (q, budget) = (QUESTIONS[n % QUESTIONS.len()], BUDGETS[(n + n / 6) % 3]);
        for (fin, c) in fins.iter().zip(&mut comptes) {
            s.preparer(
                "Tu es Embryon, l'IA personnelle de Jérémie. Tu réponds en français.",
                &[],
                Vec::new(),
                budget,
            );
            s.fermer_reflexion(*fin);
            let (debut, avant) = (Instant::now(), crate::pauses::total());
            let (texte, stats) = s.ask(q, MAX, |_| {})?;
            let duree = debut.elapsed().as_secs_f64() - (crate::pauses::total() - avant);
            // Réflexion finie d'elle-même : rien n'a été fermé de force.
            if stats.pensees < budget {
                eprintln!("  {fin:?} : réflexion finie seule");
                continue;
            }
            let defaut = if stats.tronquee {
                Some("elle n'en finit pas")
            } else {
                abimee(q, &texte)
            };
            c.coupees += 1;
            c.secondes += duree;
            c.abimees += usize::from(defaut.is_some());
            eprintln!("  {fin:?}, {duree:.0} s : {}", defaut.unwrap_or("entière"));
            if let Some(d) = defaut {
                details.push_str(&format!(
                    "- {fin:?}, budget {budget} : {d}. « {q} » : `{}`\n",
                    bouts(&texte).replace('`', "'")
                ));
            }
        }
    }
    let mut t = String::from(
        "# Fermer une réflexion trop longue\n\n| Fermeture | Réflexions coupées | Réponses abîmées \
         | Durée moyenne |\n|---|---|---|---|\n",
    );
    for (fin, c) in fins.iter().zip(&comptes) {
        t.push_str(&format!(
            "| {fin:?} | {} | {} | {:.0} s |\n",
            c.coupees,
            c.abimees,
            c.secondes / c.coupees.max(1) as f64
        ));
    }
    if !details.is_empty() {
        t.push_str(&format!("\n## Réponses abîmées\n\n{details}"));
    }
    enregistrer(cfg, "reflexion", &t)
}
