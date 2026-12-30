//! Conversation vocale en direct avec Embryon.

use std::collections::HashSet;
use std::sync::mpsc::{channel, Sender};

use anyhow::{bail, Result};
use clap::Args as ClapArgs;
use embryon_core::Config;
use embryon_runtime::agent::{self, Event, Request};
use embryon_voice::{VoiceConfig, VoiceEvent, VoicePrint, VoiceSession};

use crate::coffre;

#[derive(ClapArgs)]
pub struct Args {
    /// Utiliser le modèle réflexe (Gemma 4 E4B, plus rapide) au lieu du cœur.
    #[arg(long)]
    reflex: bool,
    /// Ne pas proposer l'enregistrement de l'empreinte vocale.
    #[arg(long)]
    sans_empreinte: bool,
}

enum Msg {
    Voice(VoiceEvent),
    Agent(Event),
    Quit,
}

fn ctrl_c(tx: Sender<Msg>) {
    let _ = ctrlc::set_handler(move || {
        let _ = tx.send(Msg::Quit);
    });
}

fn print_voice_event(e: &VoiceEvent) {
    match e {
        VoiceEvent::Ready {
            input,
            output,
            voiceprint,
        } => {
            println!("Micro : {input}\nSortie : {output}");
            if *voiceprint {
                println!("Empreinte vocale active : seule ta voix est écoutée.");
            } else {
                println!(
                    "Pas d'empreinte vocale : toutes les voix sont écoutées. \
                     Lance « embryon-voix enroler »."
                );
            }
            println!("\nDis « Réveille-toi Embryon ». Ctrl+C pour quitter.\n");
        }
        VoiceEvent::Awake => println!("[réveillée]"),
        VoiceEvent::Asleep => println!("[en veille]"),
        VoiceEvent::Interrupted => println!("[interrompue]"),
        VoiceEvent::StrangerIgnored { score } => match score {
            Some(s) => println!("[voix inconnue ignorée, ressemblance {s:.2}]"),
            None => println!("[voix inconnue ignorée]"),
        },
        VoiceEvent::Unfinished(t) => println!("[pas fini : {t}]"),
        VoiceEvent::Overheard(t) => println!("[en veille, entendu : {t}]"),
        VoiceEvent::Error(e) => eprintln!("[erreur voix : {e}]"),
        VoiceEvent::Silent(true) => println!("[le micro ne capte aucun son]"),
        VoiceEvent::Silent(false) => println!("[le micro capte de nouveau]"),
        VoiceEvent::Request(_)
        | VoiceEvent::Prosody(_)
        | VoiceEvent::Speaking
        | VoiceEvent::SpokenDone
        | VoiceEvent::Enrolling { .. }
        | VoiceEvent::Enrolled(_)
        | VoiceEvent::PlusieursVoix => {}
    }
}

/// Essai sans modèle de langage : réveil, écoute, réponse fixe.
pub fn ecouter(mut v: VoiceConfig) -> Result<()> {
    v.expression = "parole".into();
    let (tx, rx) = channel();
    ctrl_c(tx.clone());
    let t = tx.clone();
    let session = VoiceSession::start(v, None, move |e| {
        let _ = t.send(Msg::Voice(e));
    })?;
    while let Ok(m) = rx.recv() {
        match m {
            Msg::Voice(e) => {
                print_voice_event(&e);
                if let VoiceEvent::Request(r) = e {
                    println!("Toi : {r}");
                    session.speak(&format!("Tu as dit : {r}"));
                }
            }
            Msg::Quit => break,
            Msg::Agent(_) => {}
        }
    }
    Ok(())
}

/// Conversation complète avec l'agent (mémoire, charte, souvenirs).
pub fn run(cfg: Config, mut v: VoiceConfig, a: Args) -> Result<()> {
    // Ici, pas d'outil pour inventer des sons : elle parle.
    v.expression = "parole".into();
    let password = coffre::read_password()?;
    let print: Option<VoicePrint> = {
        let mem = coffre::open(&cfg, &password)?;
        match coffre::load_print(&mem)? {
            Some(p) => Some(p),
            None if a.sans_empreinte => None,
            None => {
                println!(
                    "Pas encore d'empreinte vocale : enregistrons-la (5 phrases, une minute). \
                     Ensuite Embryon n'écoutera que toi et tu pourras lui couper la parole.\n"
                );
                Some(crate::enroler::enroll_into(&v, &mem)?)
            }
        }
    };

    let (tx, rx) = channel();
    ctrl_c(tx.clone());
    let t = tx.clone();
    let agent = agent::spawn(cfg, a.reflex, move |e| {
        let _ = t.send(Msg::Agent(e));
    });
    agent.send(Request::Unlock { password });
    println!("Chargement d'Embryon…");
    loop {
        match rx.recv()? {
            Msg::Agent(Event::Ready { model, .. }) => {
                println!("Modèle : {model}");
                break;
            }
            Msg::Agent(Event::Progress { message }) => println!("{message}"),
            Msg::Agent(Event::Error { message }) => bail!("{message}"),
            Msg::Agent(Event::Closed { .. }) | Msg::Quit => return Ok(()),
            _ => {}
        }
    }

    let t = tx.clone();
    let session = VoiceSession::start(v, print, move |e| {
        let _ = t.send(Msg::Voice(e));
    })?;

    // Demandes dont la réponse est à dire (retirées si l'utilisateur coupe la parole).
    let mut a_dire: HashSet<u64> = HashSet::new();
    let mut numero = 0u64;
    let mut dire = false;
    let mut begun = false;
    let mut quitting = false;
    while let Ok(m) = rx.recv() {
        match m {
            Msg::Voice(e) => {
                print_voice_event(&e);
                match e {
                    VoiceEvent::Request(r) => {
                        println!("Toi : {r}");
                        numero += 1;
                        a_dire.insert(numero);
                        agent.send(Request::Send {
                            text: r,
                            image: None,
                            id: numero,
                            contexte: None,
                        });
                    }
                    VoiceEvent::Interrupted => {
                        a_dire.clear();
                        dire = false;
                        agent.send(Request::Stop);
                        if begun {
                            println!();
                        }
                        begun = false;
                    }
                    _ => {}
                }
            }
            Msg::Agent(Event::Debut { id }) => {
                dire = a_dire.remove(&id);
                begun = false;
            }
            Msg::Agent(Event::Token { text }) => {
                if dire {
                    if text.is_empty() {
                        // Morceau vide : ce qui précède était une réflexion du modèle,
                        // pas la réponse. On se tait et on reprend à zéro.
                        if begun {
                            session.stop_speaking();
                            session.begin_answer();
                            print!("\n[réflexion écartée]\nEmbryon : ");
                        }
                        continue;
                    }
                    if !begun {
                        session.begin_answer();
                        print!("Embryon : ");
                        begun = true;
                    }
                    print!("{text}");
                    use std::io::Write;
                    let _ = std::io::stdout().flush();
                    session.say(&text);
                }
            }
            Msg::Agent(Event::Answer { gen_tps, .. }) => {
                if std::mem::take(&mut dire) {
                    if begun {
                        println!("  [{gen_tps:.0} tok/s]");
                    } else {
                        session.begin_answer();
                    }
                    session.end_answer();
                }
                begun = false;
            }
            Msg::Agent(Event::Error { message }) => eprintln!("[erreur : {message}]"),
            Msg::Agent(Event::Echec { message, .. }) => {
                eprintln!("[erreur : {message}]");
                if std::mem::take(&mut dire) {
                    session.speak("Désolée, je n'ai pas réussi à répondre.");
                }
                begun = false;
            }
            Msg::Agent(Event::Closed { retained }) => {
                for r in retained {
                    println!("Retenu : {r}");
                }
                break;
            }
            Msg::Agent(Event::Info { message }) => println!("{message}"),
            Msg::Agent(_) => {}
            Msg::Quit => {
                if quitting {
                    break;
                }
                quitting = true;
                session.stop_speaking();
                println!("\nJe relis notre conversation avant de m'arrêter…");
                agent.send(Request::Quit);
            }
        }
    }
    Ok(())
}
