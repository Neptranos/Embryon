//! L'agent entier avec un modèle minuscule (voir scripts/dev/modele-minuscule.py) : ce
//! qu'il écrit n'a aucun sens, mais tout le reste est vrai (llama.cpp, coffre, contexte).

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Mutex;
use std::time::Duration;

use embryon_core::Config;
use embryon_runtime::agent::{self, AgentHandle, Event, Request};
use embryon_runtime::outils::{Suite, ToolBox, ToolOutput, TravailGpu};

const MDP: &str = "mot de passe d'essai";

/// llama.cpp ne s'initialise qu'une fois par processus : un agent à la fois.
static UN_SEUL: Mutex<()> = Mutex::new(());

struct Essai {
    agent: AgentHandle,
    rx: Receiver<Event>,
}

fn config(dossier: &std::path::Path, coeur: &str) -> Config {
    let donnees = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/donnees");
    let mut cfg = Config {
        home: dossier.to_path_buf(),
        models_dir: donnees,
        ..Config::default()
    };
    cfg.core.file = coeur.into();
    cfg.core.mmproj = None;
    cfg.core.n_ctx = 8192;
    cfg.core.n_gpu_layers = 0;
    cfg.reflex.file = "bref.gguf".into();
    cfg.reflex.mmproj = None;
    cfg.reflex.n_ctx = 8192;
    cfg.reflex.n_gpu_layers = 0;
    cfg.evolution.active = false;
    cfg
}

impl Essai {
    fn ouvrir(cfg: Config, nouveau: bool) -> Self {
        Self::ouvrir_avec(cfg, nouveau, None)
    }

    /// Ouvre avec `demande`, et rend aussi ce qui est arrivé jusqu'à ce qu'elle soit prête.
    fn ouvrir_par(cfg: Config, demande: Request) -> (Self, Vec<Event>) {
        let (tx, rx) = channel();
        let agent = agent::spawn_with_tools(cfg, false, None, move |e| {
            let _ = tx.send(e);
        });
        agent.send(demande);
        let e = Self { agent, rx };
        let v = e.jusqu_a(|e| matches!(e, Event::Ready { .. }));
        (e, v)
    }

    fn ouvrir_avec(cfg: Config, nouveau: bool, outils: Option<Box<dyn ToolBox>>) -> Self {
        let (tx, rx) = channel();
        let agent = agent::spawn_with_tools(cfg, false, outils, move |e| {
            let _ = tx.send(e);
        });
        let password = MDP.to_owned();
        agent.send(if nouveau {
            Request::Create {
                password,
                naissance: false,
            }
        } else {
            Request::Unlock { password }
        });
        let e = Self { agent, rx };
        e.jusqu_a(|e| matches!(e, Event::Ready { .. }));
        e
    }

    fn suivant(&self) -> Event {
        self.rx
            .recv_timeout(Duration::from_secs(60))
            .expect("l'agent ne répond plus")
    }

    fn jusqu_a(&self, voulu: impl Fn(&Event) -> bool) -> Vec<Event> {
        let mut v = Vec::new();
        loop {
            let e = self.suivant();
            assert!(!matches!(e, Event::Error { .. }), "{e:?}");
            let fin = voulu(&e);
            v.push(e);
            if fin {
                return v;
            }
        }
    }

    fn envoyer(&self, id: u64, text: &str) {
        self.agent.send(Request::Send {
            text: text.into(),
            image: None,
            id,
            contexte: Some("[indice secret]".into()),
        });
    }

    /// Attend la réponse au message `id` et rend (texte, contexte occupé, interrompue).
    fn reponse(&self, voulu: u64) -> (String, usize, bool) {
        let v = self.jusqu_a(|e| matches!(e, Event::Answer { .. } | Event::Echec { .. }));
        assert!(v
            .iter()
            .any(|e| matches!(e, Event::Debut { id } if *id == voulu)));
        match v.into_iter().last() {
            Some(Event::Answer {
                text,
                ctx_used,
                id,
                interrompue,
                ..
            }) => {
                assert_eq!(id, voulu);
                (text, ctx_used, interrompue)
            }
            e => panic!("pas de réponse : {e:?}"),
        }
    }

    fn fermer(self) {
        self.agent.send(Request::Quit);
        self.jusqu_a(|e| matches!(e, Event::Closed { .. }));
    }
}

fn dossier(nom: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("embryon-agent-{nom}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn une_longue_conversation_ne_bute_jamais_sur_le_contexte() {
    let _g = UN_SEUL.lock().unwrap_or_else(|e| e.into_inner());
    let d = dossier("longue");
    let cfg = config(&d, "bref.gguf");
    let e = Essai::ouvrir(cfg.clone(), true);
    for i in 1..=40 {
        // Un message sur dix est bien plus long que le contexte entier.
        let texte = if i % 10 == 0 {
            "un tres long message ".repeat(600)
        } else {
            format!(
                "Question numero {i}, avec du texte. {}",
                "encore un peu ".repeat(20)
            )
        };
        // Il l'écrit peu à peu, ou change d'avis en route : cela ne doit rien déranger.
        if i % 3 == 0 {
            for fin in [texte.len() / 2, texte.len() * 3 / 4] {
                e.agent.send(Request::Brouillon {
                    texte: texte[..fin].into(),
                    voix: false,
                });
                std::thread::sleep(Duration::from_millis(30));
            }
        }
        e.envoyer(i, &texte);
        let (_, occupe, interrompue) = e.reponse(i);
        assert!(occupe <= 8192 && !interrompue);
    }
    e.fermer();
    let copies = std::fs::read_dir(d.join("sauvegardes")).map(Iterator::count);
    assert_eq!(
        copies.ok(),
        Some(1),
        "le coffre est sauvegardé à l'ouverture"
    );

    // Les notes jointes (humeur…) ne sont gardées nulle part.
    let v = embryon_memory::Vault::open(&cfg.vault_dir(), MDP).unwrap();
    let m = embryon_memory::Memory::open(&v).unwrap();
    let messages = m.messages_depuis(0).unwrap();
    assert_eq!(messages.len(), 80);
    assert!(messages.iter().all(|m| !m.3.contains("indice secret")));
    // Et la conversation a été relue à la fermeture.
    assert!(m.conversations_to_review().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn stop_arrete_la_reponse_et_la_suivante_repart() {
    let _g = UN_SEUL.lock().unwrap_or_else(|e| e.into_inner());
    let d = dossier("stop");
    let cfg = config(&d, "bavard.gguf");
    let e = Essai::ouvrir(cfg, true);
    e.envoyer(1, "Parle longtemps.");
    e.envoyer(2, "Et encore.");
    e.jusqu_a(|e| matches!(e, Event::Token { .. }));
    e.agent.send(Request::Stop);
    let v = e.jusqu_a(|e| matches!(e, Event::Answer { .. }));
    match v.last() {
        Some(Event::Answer {
            text, interrompue, ..
        }) => assert!(*interrompue && text.chars().count() < 6000),
        _ => unreachable!(),
    }
    // Le message déjà en file est annulé aussi, sans réponse.
    let (texte, _, interrompue) = e.reponse(2);
    assert!(interrompue && texte.is_empty());
    // Le suivant est lu normalement, jusqu'à la limite de place.
    e.envoyer(3, "Reprends.");
    let (texte, occupe, interrompue) = e.reponse(3);
    assert!(!interrompue && !texte.is_empty() && occupe < 8192);
    e.agent.send(Request::Reset);
    e.fermer();
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn coeur_illisible_le_petit_modele_repond() {
    let _g = UN_SEUL.lock().unwrap_or_else(|e| e.into_inner());
    let d = dossier("secours");
    let mut cfg = config(&d, "absent.gguf");
    // `bref.gguf` tire parfois la fin de réponse en premier : sa réponse serait vide.
    cfg.reflex.file = "bavard.gguf".into();
    let e = Essai::ouvrir(cfg, true);
    e.envoyer(7, "Tu es la ?");
    assert!(!e.reponse(7).0.is_empty());
    e.fermer();
    let _ = std::fs::remove_dir_all(d);
}

/// Demande une création après chacune de ses réponses, sans jamais être satisfaite.
struct Insatisfaite(std::sync::Arc<std::sync::atomic::AtomicU32>);

impl ToolBox for Insatisfaite {
    fn specs(&self) -> Vec<embryon_llm::ToolSpec> {
        Vec::new()
    }
    fn consignes(&self) -> String {
        String::new()
    }
    fn call(&mut self, _: &embryon_llm::ToolCall) -> ToolOutput {
        ToolOutput::erreur("aucun outil")
    }
    fn travaux_gpu(&mut self) -> Vec<TravailGpu> {
        let faits = self.0.clone();
        vec![Box::new(move || {
            faits.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Some(Suite {
                note: "ton image est prête, regarde-la.".into(),
                image: None,
                reagir: true,
                element: Some(serde_json::json!({"id": "image", "genre": "fichier"})),
            })
        })]
    }
}

#[test]
fn elle_regarde_ses_creations_sans_tourner_en_rond() {
    let _seul = UN_SEUL.lock().unwrap_or_else(|e| e.into_inner());
    let d = dossier("creations");
    let faits = std::sync::Arc::default();
    let e = Essai::ouvrir_avec(
        config(&d, "bref.gguf"),
        true,
        Some(Box::new(Insatisfaite(std::sync::Arc::clone(&faits)))),
    );
    e.envoyer(1, "Dessine un chat.");
    e.reponse(1);
    for _ in 0..3 {
        let v = e.jusqu_a(|e| matches!(e, Event::Answer { .. } | Event::Echec { .. }));
        assert!(v.iter().any(|e| matches!(e, Event::Suite { .. })));
        assert!(matches!(v.last(), Some(Event::Answer { .. })), "{v:?}");
    }
    // Quatrième création : montrée, mais plus de nouvelle réaction ; un message repart.
    e.envoyer(2, "Merci.");
    e.reponse(2);
    assert!(faits.load(std::sync::atomic::Ordering::SeqCst) >= 4);
    e.agent.send(Request::ListConversations { query: None });
    let v = e.jusqu_a(|e| matches!(e, Event::Conversations { .. }));
    let Some(Event::Conversations { courante, .. }) = v.last() else {
        unreachable!()
    };
    e.agent.send(Request::OpenConversation { id: *courante });
    let v = e.jusqu_a(|e| matches!(e, Event::Conversation { .. }));
    let Some(Event::Conversation { elements, .. }) = v.last() else {
        unreachable!()
    };
    assert_eq!(elements.len(), 1, "l'image reste dans la discussion");
    e.fermer();
    std::fs::remove_dir_all(d).ok();
}

fn phase(e: &Event) -> Option<embryon_naissance::Phase> {
    match e {
        Event::Naissance { phase } => Some(*phase),
        _ => None,
    }
}

#[test]
fn elle_nait_au_premier_message_et_une_nouvelle_vie_garde_l_ancienne() {
    use embryon_naissance::{vies, Phase};
    let _g = UN_SEUL.lock().unwrap_or_else(|e| e.into_inner());
    let d = dossier("naissance");
    let cfg = config(&d, "bref.gguf");
    let (e, _) = Essai::ouvrir_par(
        cfg.clone(),
        Request::Create {
            password: MDP.into(),
            naissance: true,
        },
    );
    // Rien ne commence sans lui.
    let v = e.jusqu_a(|e| phase(e).is_some());
    assert_eq!(phase(v.last().unwrap()), Some(Phase::ANaitre));
    e.envoyer(1, "Reveille-toi Embryon");
    let v = e.jusqu_a(|e| phase(e).is_some());
    assert_eq!(phase(v.last().unwrap()), Some(Phase::Decouvre));
    e.reponse(1);
    // Il se tait : elle se demande ce qu'elle veut faire, puis la conversation reprend.
    std::thread::sleep(Duration::from_secs(30));
    e.envoyer(2, "Je suis la.");
    let v = e.jusqu_a(|e| matches!(e, Event::Answer { id: 2, .. } | Event::Echec { .. }));
    assert!(matches!(v.last(), Some(Event::Answer { .. })), "{v:?}");
    e.fermer();

    // Une nouvelle naissance : mauvais mot de passe, rien ne bouge.
    let (tx, rx) = channel();
    let agent = agent::spawn_with_tools(cfg.clone(), false, None, move |e| {
        let _ = tx.send(e);
    });
    agent.send(Request::NouvelleNaissance {
        password: "autre".into(),
        oublier: true,
    });
    let e = Essai { agent, rx };
    while !matches!(e.suivant(), Event::Error { .. }) {}
    assert!(vies::lister(&cfg).is_empty());
    e.agent.send(Request::NouvelleNaissance {
        password: MDP.into(),
        oublier: false,
    });
    let v = e.jusqu_a(|e| phase(e).is_some());
    assert!(v.iter().any(|e| matches!(
        e,
        Event::Unlocked {
            recovery_code: Some(_),
            ..
        }
    )));
    assert_eq!(phase(v.last().unwrap()), Some(Phase::ANaitre));
    e.fermer();

    // Le coffre neuf est vide ; l'ancienne vie est entière et se rouvre.
    let messages = || {
        let v = embryon_memory::Vault::open(&cfg.vault_dir(), MDP).unwrap();
        let m = embryon_memory::Memory::open(&v).unwrap();
        m.messages_depuis(0).unwrap().len()
    };
    assert_eq!(messages(), 0);
    let vies = vies::lister(&cfg);
    assert_eq!(vies.len(), 1);
    let v = embryon_memory::Vault::open(&cfg.vault_dir(), MDP).unwrap();
    let m = embryon_memory::Memory::open(&v).unwrap();
    vies::mettre_de_cote(&cfg, v, m).unwrap();
    vies::reprendre(&cfg, &vies[0]).unwrap();
    assert!(messages() >= 4);

    // S'il demande de les effacer : seulement ces souvenirs-là, l'autre vie reste.
    let gardee = vies::lister(&cfg);
    std::thread::sleep(Duration::from_millis(1100));
    let dits = std::cell::RefCell::new(Vec::new());
    let (m, code) = embryon_runtime::naissance::renaitre(&cfg, MDP, true, &|t| {
        dits.borrow_mut().push(t);
    })
    .unwrap();
    assert!(code.is_some() && embryon_naissance::a_naitre(&m));
    drop(m);
    assert_eq!(messages(), 0);
    assert_eq!(vies::lister(&cfg), gardee);
    assert!(dits.borrow().iter().any(|t| t.contains("sont effacés")));
    let _ = std::fs::remove_dir_all(d);
}
