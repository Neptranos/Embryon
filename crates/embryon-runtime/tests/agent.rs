//! L'agent entier avec un modèle minuscule (voir scripts/dev/modele-minuscule.py) : ce
//! qu'il écrit n'a aucun sens, mais tout le reste est vrai (llama.cpp, coffre, contexte).

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Mutex;
use std::time::Duration;

use embryon_core::Config;
use embryon_runtime::agent::{self, AgentHandle, Event, Request};
use embryon_runtime::outils::{Suite, ToolBox, ToolOutput, TravailGpu};

/// Place que le moteur garde pour la réponse (`RESERVE_MIN` d'embryon-llm).
const RESERVE: usize = 256;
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
        let attendu = cfg
            .model_path(&cfg.core.file)
            .is_file()
            .then(|| cfg.core.file.display().to_string());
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
        let vus = e.jusqu_a(|e| matches!(e, Event::Ready { .. }));
        // Le modèle demandé répond, pas celui de secours.
        if let (Some(attendu), Some(Event::Ready { model, .. })) = (attendu, vus.last()) {
            assert_eq!(*model, attendu);
        }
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

    /// Pour un modèle qui ne finit jamais.
    fn arreter_la_reponse(&self) {
        self.jusqu_a(|e| match e {
            Event::Echec { message, .. } => panic!("{message}"),
            e => matches!(e, Event::Token { .. }),
        });
        self.agent.send(Request::Stop);
        let v = self.jusqu_a(|e| matches!(e, Event::Answer { .. } | Event::Echec { .. }));
        assert!(matches!(v.last(), Some(Event::Answer { .. })), "{v:?}");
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
            for (fin, lire) in [(texte.len() / 2, true), (texte.len() * 3 / 4, false)] {
                e.agent.send(Request::Brouillon {
                    texte: texte[..fin].into(),
                    voix: false,
                    lire,
                });
                std::thread::sleep(Duration::from_millis(30));
            }
        }
        e.envoyer(i, &texte);
        let (_, occupe, interrompue) = e.reponse(i);
        assert!(occupe <= 8192 && !interrompue);
    }
    e.fermer();
    let coffre = cfg.vault_dir();
    let copies = embryon_memory::sauvegarde::lister(&d.join("sauvegardes"));
    assert_eq!(copies.len(), 2, "une à l'ouverture, une à la fermeture");
    // Le disque du coffre lâche le premier jour : la dernière copie n'a rien oublié.
    embryon_memory::sauvegarde::restaurer(copies.last().unwrap(), &coffre, |c| {
        Ok(embryon_memory::Vault::open(c, MDP)?)
    })
    .unwrap();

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

/// Aucune limite de longueur : un message plus long que le contexte est lu en entier, par parties,
/// et une réponse continue tant que Jérémie ne l'arrête pas.
#[test]
fn aucune_limite_de_longueur() {
    let _g = UN_SEUL.lock().unwrap_or_else(|e| e.into_inner());
    let d = dossier("longueur");
    let e = Essai::ouvrir(config(&d, "bref.gguf"), true);
    e.envoyer(1, &"un tres long message ".repeat(4000));
    let v = e.jusqu_a(|e| matches!(e, Event::Answer { .. } | Event::Echec { .. }));
    let parties: Vec<_> = (v.iter())
        .filter_map(|e| match e {
            Event::Progress { message } if message.contains("texte en entier") => Some(message),
            _ => None,
        })
        .collect();
    assert!(parties.len() >= 3, "{parties:?}");
    assert!(
        matches!(
            v.last(),
            Some(Event::Answer {
                interrompue: false,
                ..
            })
        ),
        "{v:?}"
    );
    e.fermer();
    let _ = std::fs::remove_dir_all(&d);

    // Ce modèle écrit au hasard, sans fin.
    let d = dossier("sans-fin");
    let e = Essai::ouvrir(config(&d, "glissant.gguf"), true);
    // Il s'arrête parfois par hasard : plusieurs essais, pour une réponse bien plus longue que
    // deux contextes.
    let mut record = 0;
    for i in 1..=40 {
        e.envoyer(i, "Écris un roman.");
        let mut morceaux = 0;
        loop {
            match e.suivant() {
                Event::Token { .. } => morceaux += 1,
                Event::Answer { .. } => break,
                _ => {}
            }
            if morceaux == 20_000 {
                e.agent.send(Request::Stop);
            }
        }
        record = record.max(morceaux);
        if record >= 20_000 {
            break;
        }
    }
    println!("plus longue réponse : {record} morceaux");
    assert!(record >= 20_000, "{record}");
    e.fermer();
    let _ = std::fs::remove_dir_all(d);
}

/// Un texte arrêté trop tôt est poursuivi, mais pas sans fin quand elle n'écrit presque plus rien.
#[test]
fn un_texte_trop_court_est_poursuivi() {
    let _g = UN_SEUL.lock().unwrap_or_else(|e| e.into_inner());
    let d = dossier("rallonge");
    let e = Essai::ouvrir(config(&d, "bref.gguf"), true);
    let morceaux = |id, texte: &str| {
        e.envoyer(id, texte);
        let v = e.jusqu_a(|e| matches!(e, Event::Answer { .. }));
        let coupes = (v.iter())
            .filter(|e| matches!(e, Event::Token { text } if text == "\n"))
            .count();
        match v.last() {
            Some(Event::Answer { text, .. }) => (text.split_whitespace().count(), coupes),
            _ => unreachable!(),
        }
    };
    let (court, _) = morceaux(1, "Ecris un conte.");
    let (long, coupes) = morceaux(2, "Ecris un conte de 3 000 mots.");
    println!("{court} mots, puis {long} en {} fois", coupes + 1);
    assert!(coupes >= 1 && long > 0);
    // Au-delà de 4 000 mots, une autre note : la suite doit venir aussi.
    let (long, coupes) = morceaux(3, "Ecris une histoire de 6 000 mots.");
    println!("6 000 mots : {long} en {} fois", coupes + 1);
    assert!(coupes >= 1 && long > 0);
    e.fermer();
    let _ = std::fs::remove_dir_all(d);
}

/// Une note par échange à la place du gros résumé : écrite au calme, gardée dans le coffre, et la
/// conversation continue une fois le contexte plein.
#[test]
fn une_note_par_echange() {
    let _g = UN_SEUL.lock().unwrap_or_else(|e| e.into_inner());
    let d = dossier("notes");
    let mut cfg = config(&d, "bref.gguf");
    cfg.memory.notes_par_echange = true;
    let e = Essai::ouvrir(cfg.clone(), true);
    let texte = |i| format!("Question numero {i}. {}", "encore un peu ".repeat(120));
    let mut progres = 0;
    for i in 1..=24 {
        e.envoyer(i, &texte(i));
        let v = e.jusqu_a(|e| matches!(e, Event::Answer { .. } | Event::Echec { .. }));
        assert!(
            matches!(v.last(), Some(Event::Answer { ctx_used, .. }) if *ctx_used <= 8192),
            "{:?}",
            v.last()
        );
        progres += (v.iter())
            .filter(|e| matches!(e, Event::Progress { message } if message.contains("Je note")))
            .count();
        assert!(!v
            .iter()
            .any(|e| matches!(e, Event::Progress { message } if message.contains("Je résume"))));
    }
    assert!(progres > 0, "le contexte doit s'être rempli");
    // Il ne dit plus rien : elle note le dernier échange, puis répond comme avant.
    std::thread::sleep(Duration::from_secs(12));
    e.envoyer(25, "Et maintenant ?");
    assert!(!e.reponse(25).2);
    e.fermer();
    let v = embryon_memory::Vault::open(&cfg.vault_dir(), MDP).unwrap();
    let m = embryon_memory::Memory::open(&v).unwrap();
    let notes = m.meta("notes_echanges").unwrap().expect("notes gardées");
    assert!(notes.len() > 20, "{notes}");
    drop(m);
    let _ = std::fs::remove_dir_all(d);
}

/// Presque pleine, la conversation est résumée pendant un silence : le message suivant n'attend pas.
/// Un message qui arrive pendant ce travail passe devant, sans rien perdre.
#[test]
fn la_conversation_se_refait_pendant_un_silence() {
    let _g = UN_SEUL.lock().unwrap_or_else(|e| e.into_inner());
    let d = dossier("calme");
    let mut cfg = config(&d, "bref.gguf");
    cfg.memory.reprise_au_calme_s = 2;
    cfg.core.n_ctx = 16_384;
    let e = Essai::ouvrir(cfg, true);
    let texte = |i| format!("Question numero {i}. {}", "encore un peu ".repeat(120));
    let (mut avant, mut baisses, mut attentes) = (0, 0, 0);
    let mut silences = 0;
    for i in 1..=22 {
        if avant > 16_384 * 11 / 16 {
            // Une fois sur deux, il parle juste quand elle commence.
            let silence = if silences % 2 == 0 { 15_000 } else { 2_050 };
            silences += 1;
            std::thread::sleep(Duration::from_millis(silence));
        }
        e.envoyer(i, &texte(i));
        let v = e.jusqu_a(|e| matches!(e, Event::Answer { .. } | Event::Echec { .. }));
        let Some(Event::Answer { ctx_used, .. }) = v.last() else {
            panic!("{:?}", v.last())
        };
        attentes += (v.iter())
            .filter(|e| matches!(e, Event::Progress { message } if message.contains("Je résume")))
            .count();
        baisses += usize::from(*ctx_used < avant);
        println!("{i} : {avant} -> {ctx_used}");
        avant = *ctx_used;
    }
    println!("{silences} silences, {baisses} reprises, {attentes} avec attente");
    assert!(silences >= 2 && baisses >= 2 && attentes < baisses);
    e.fermer();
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
    // Le suivant est lu normalement. Coupée faute de place, elle continue seule dans un contexte
    // résumé, aussi longtemps qu'il la laisse faire.
    e.envoyer(3, "Reprends.");
    let ecrit = std::cell::Cell::new(0);
    e.jusqu_a(|e| {
        if let Event::Token { text } = e {
            ecrit.set(ecrit.get() + text.chars().count());
        }
        assert!(
            !matches!(e, Event::Answer { .. }),
            "arrêtée à {}",
            ecrit.get()
        );
        ecrit.get() > 20_000
    });
    e.agent.send(Request::Stop);
    e.jusqu_a(|e| matches!(e, Event::Answer { id: 3, .. }));
    e.agent.send(Request::Reset);
    e.fermer();
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn jamais_de_reponse_vide() {
    let _g = UN_SEUL.lock().unwrap_or_else(|e| e.into_inner());
    let d = dossier("muet");
    let e = Essai::ouvrir(config(&d, "muet.gguf"), true);
    for i in 1..=2 {
        e.envoyer(i, "Regarde mon écran.");
        let (texte, _, interrompue) = e.reponse(i);
        assert!(!interrompue && texte.contains("pas réussi"), "« {texte} »");
    }
    e.fermer();
    let _ = std::fs::remove_dir_all(d);
}

/// Relancée après une réponse vide dans un contexte plein, elle repart d'un contexte neuf : la
/// demande de Jérémie doit y être, pas seulement la note qui la relance.
#[test]
fn la_demande_survit_a_une_relance_en_contexte_plein() {
    let _g = UN_SEUL.lock().unwrap_or_else(|e| e.into_inner());
    let d = dossier("relance");
    let e = Essai::ouvrir(config(&d, "muet.gguf"), true);
    e.envoyer(1, "Bonjour");
    let (_, court, _) = e.reponse(1);
    e.agent.send(Request::Reset);
    // Un caractère, un jeton : le message tient, mais plus la note de relance.
    let place = 8192 - RESERVE - court;
    e.envoyer(2, &"x".repeat(place + 100));
    let (_, plein, _) = e.reponse(2);
    assert!(
        plein > court + 1000,
        "demande perdue : {court} puis {plein}"
    );
    e.fermer();
    let _ = std::fs::remove_dir_all(d);
}

/// La lecture de l'invite est faite une fois : le lancement suivant la reprend.
#[test]
fn la_preparation_sert_au_lancement_suivant() {
    let _g = UN_SEUL.lock().unwrap_or_else(|e| e.into_inner());
    let d = dossier("preparation");
    let cfg = config(&d, "bref.gguf");
    let gardee = cfg.vault_dir().join("preparation.scelle");
    let lancer = |nouveau: bool| {
        let e = Essai::ouvrir(cfg.clone(), nouveau);
        e.envoyer(1, "Bonjour.");
        let v = e.jusqu_a(|e| matches!(e, Event::Answer { .. } | Event::Echec { .. }));
        assert!(matches!(v.last(), Some(Event::Answer { .. })), "{v:?}");
        for _ in 0..100 {
            if gardee.is_file() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        e.fermer();
        v.iter()
            .any(|e| matches!(e, Event::Progress { message } if message.contains("prépare")))
    };
    assert!(lancer(true), "la première fois, il faut la lire");
    assert!(!lancer(false), "la deuxième fois, elle est prête");
    // Abîmée : elle est relue, sans gêner.
    std::fs::write(&gardee, b"EMBSCEL1abime").unwrap();
    assert!(lancer(false));
    std::fs::remove_dir_all(d).ok();
}

#[test]
fn apres_une_panne_la_discussion_reprend() {
    let _g = UN_SEUL.lock().unwrap_or_else(|e| e.into_inner());
    let d = dossier("panne");
    let cfg = config(&d, "bavard.gguf");
    Essai::ouvrir(cfg.clone(), true).fermer();
    let c = {
        let v = embryon_memory::Vault::open(&cfg.vault_dir(), MDP).unwrap();
        let m = embryon_memory::Memory::open(&v).unwrap();
        let c = m.new_conversation().unwrap();
        m.set_meta("message_en_cours", &format!("[{c}, \"Raconte.\"]"))
            .unwrap();
        c
    };
    let e = Essai::ouvrir(cfg, false);
    let v = e.jusqu_a(|e| matches!(e, Event::Conversation { .. }));
    match v.last() {
        Some(Event::Conversation { id, messages, .. }) => {
            assert_eq!((*id, messages.len()), (c, 2));
        }
        _ => unreachable!(),
    }
    // Elle répond dans cette discussion.
    e.envoyer(1, "Reprends.");
    e.jusqu_a(|e| matches!(e, Event::Token { .. }));
    e.agent.send(Request::Stop);
    e.jusqu_a(|e| matches!(e, Event::Answer { .. }));
    e.agent.send(Request::ListConversations { query: None });
    let v = e.jusqu_a(|e| matches!(e, Event::Conversations { .. }));
    assert!(matches!(v.last(), Some(Event::Conversations { courante, .. }) if *courante == c));
    e.fermer();
    let _ = std::fs::remove_dir_all(d);
}

/// Un autre programme remplit la carte pendant qu'elle répond : la fenêtre reste ouverte, elle
/// recharge son modèle, et rien de la conversation n'est perdu.
#[test]
fn carte_pleine_en_pleine_reponse() {
    let _g = UN_SEUL.lock().unwrap_or_else(|e| e.into_inner());
    let d = dossier("carte-pleine");
    let e = Essai::ouvrir(config(&d, "bavard.gguf"), true);
    e.envoyer(1, "Bonjour.");
    e.arreter_la_reponse();
    embryon_llm::panne::simuler(12);
    e.envoyer(2, "Raconte ta journée.");
    let v = e.jusqu_a(|e| matches!(e, Event::Answer { .. } | Event::Echec { .. }));
    // Ce qu'elle avait écrit reste, et la raison est dite.
    let Some(Event::Answer {
        text: debut,
        id: 2,
        interrompue: true,
        ..
    }) = v.last()
    else {
        panic!("{:?}", v.last())
    };
    assert!(!debut.is_empty());
    let v = e.jusqu_a(|e| matches!(e, Event::Info { .. }));
    assert!(matches!(v.last(), Some(Event::Info { message }) if message.contains("plus de place")));
    // Dès le message suivant, elle répond, avec tout ce qui a été dit avant.
    e.envoyer(3, "Reprends.");
    e.arreter_la_reponse();
    e.agent.send(Request::ListConversations { query: None });
    let v = e.jusqu_a(|e| matches!(e, Event::Conversations { .. }));
    let Some(Event::Conversations { courante, .. }) = v.last() else {
        unreachable!()
    };
    e.agent.send(Request::OpenConversation { id: *courante });
    let v = e.jusqu_a(|e| matches!(e, Event::Conversation { .. }));
    let Some(Event::Conversation { messages, .. }) = v.last() else {
        unreachable!()
    };
    assert_eq!(messages.len(), 6);
    assert!(messages[3].content.starts_with(debut.as_str()));
    assert!(messages[3].content.contains("[réponse coupée"));
    assert!(!embryon_llm::panne::survenue());
    e.fermer();
    let _ = std::fs::remove_dir_all(d);
}

/// Le premier calcul d'un message cherche dans ses souvenirs, avec un contexte à part : une panne
/// là se répare sans recharger le cœur, et ne bloque ni cette réponse ni les suivantes.
#[test]
fn carte_pleine_en_cherchant_ses_souvenirs() {
    let _g = UN_SEUL.lock().unwrap_or_else(|e| e.into_inner());
    let d = dossier("carte-pleine-sens");
    let mut cfg = config(&d, "bavard.gguf");
    cfg.memory.embedding_model = "sens.gguf".into();
    let e = Essai::ouvrir(cfg, true);
    for id in 1..=3 {
        if id == 2 {
            embryon_llm::panne::simuler(1);
        }
        e.envoyer(id, "De quoi te souviens-tu ?");
        e.arreter_la_reponse();
        assert!(!embryon_llm::panne::survenue());
    }
    e.fermer();
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn fermer_sans_mot_de_passe() {
    let _g = UN_SEUL.lock().unwrap_or_else(|e| e.into_inner());
    let d = dossier("sans-mdp");
    let (tx, rx) = channel();
    let agent = agent::spawn_with_tools(config(&d, "bavard.gguf"), false, None, move |e| {
        let _ = tx.send(e);
    });
    agent.send(Request::Quit);
    let vus: Vec<Event> = rx.iter().collect();
    assert!(vus.iter().any(|e| matches!(e, Event::Closed { .. })));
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
    // Ce modèle n'a jamais fini : on l'arrête, comme Jérémie le ferait.
    e.jusqu_a(|e| matches!(e, Event::Token { .. }));
    e.agent.send(Request::Stop);
    let v = e.jusqu_a(|e| matches!(e, Event::Answer { .. } | Event::Echec { .. }));
    assert!(matches!(v.last(), Some(Event::Answer { text, .. }) if !text.is_empty()));
    e.fermer();
    let _ = std::fs::remove_dir_all(d);
}

/// Qwen4 : une couche récurrente ne revient pas en arrière, et l'invite a un autre format.
/// Même parcours qu'avec le format de Gemma 4 : longue conversation, résumé, Stop.
#[test]
fn qwen4_tient_une_longue_conversation() {
    let _g = UN_SEUL.lock().unwrap_or_else(|e| e.into_inner());
    let d = dossier("qwen4");
    let mut cfg = config(&d, "qwen4.gguf");
    cfg.coeur = embryon_core::Coeur::Qwen4;
    let e = Essai::ouvrir(cfg.clone(), true);
    for i in 1..=6 {
        let texte = if i == 4 {
            "un tres long message ".repeat(600)
        } else {
            format!("Question numero {i}. {}", "encore un peu ".repeat(60))
        };
        e.envoyer(i, &texte);
        let (texte, occupe, interrompue) = e.reponse(i);
        assert!(occupe <= 8192 && !interrompue);
        assert!(!texte.contains("<|im_") && !texte.contains("think>"));
    }
    e.envoyer(7, "Parle.");
    e.agent.send(Request::Stop);
    e.reponse(7);
    e.envoyer(8, "Reprends.");
    assert!(!e.reponse(8).2);
    e.fermer();

    let v = embryon_memory::Vault::open(&cfg.vault_dir(), MDP).unwrap();
    let m = embryon_memory::Memory::open(&v).unwrap();
    assert!(m.messages_depuis(0).unwrap().len() >= 14);
    let _ = std::fs::remove_dir_all(d);
}

/// Seul le nouveau message est lu à chaque tour, jamais toute la conversation : avec Qwen4,
/// qui ne revient pas en arrière, la relire coûterait environ 17 s par question.
#[test]
fn la_conversation_n_est_jamais_relue() {
    let _g = UN_SEUL.lock().unwrap_or_else(|e| e.into_inner());
    for (modele, coeur) in [
        ("glissant.gguf", embryon_core::Coeur::Gemma4),
        ("qwen4.gguf", embryon_core::Coeur::Qwen4),
    ] {
        let d = dossier(modele);
        let mut cfg = config(&d, modele);
        cfg.coeur = coeur;
        // Assez de place pour ne pas résumer : là, relire est normal.
        cfg.core.n_ctx = 16384;
        let e = Essai::ouvrir(cfg, true);
        let mut avant = 0;
        for i in 1..=8 {
            let texte = format!("Question numero {i}. {}", "encore un peu ".repeat(40));
            // Lu pendant qu'il écrit, puis il change la fin : rien d'autre n'est à relire.
            if i % 2 == 0 {
                e.agent.send(Request::Brouillon {
                    texte: format!("{} et autre chose", &texte[..texte.len() / 2]),
                    voix: false,
                    lire: i % 4 == 0,
                });
                std::thread::sleep(Duration::from_millis(200));
            }
            e.envoyer(i, &texte);
            // Ces modèles écrivent au hasard, sans fin : on les coupe dès les premiers mots.
            let mut v = e.jusqu_a(|e| {
                matches!(
                    e,
                    Event::Token { .. }
                        | Event::Reflexion
                        | Event::Answer { .. }
                        | Event::Echec { .. }
                )
            });
            if matches!(v.last(), Some(Event::Token { .. } | Event::Reflexion)) {
                e.agent.send(Request::Stop);
                v = e.jusqu_a(|e| matches!(e, Event::Answer { .. } | Event::Echec { .. }));
            }
            let Some(Event::Answer {
                prompt_tokens,
                ctx_used,
                ..
            }) = v.last()
            else {
                panic!("{modele} : pas de réponse : {v:?}");
            };
            eprintln!("{modele} {i} : {prompt_tokens} lus, {ctx_used} occupés (avant : {avant})");
            if i > 1 {
                assert!(
                    *prompt_tokens < 1000,
                    "{modele} : {prompt_tokens} tokens relus"
                );
                assert!(*ctx_used > avant, "{modele} : contexte vidé");
            }
            avant = *ctx_used;
        }
        // Sinon le test ne distinguerait pas une relecture.
        assert!(
            avant > 2500,
            "{modele} : conversation trop courte ({avant})"
        );
        e.fermer();
        let _ = std::fs::remove_dir_all(d);
    }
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

/// Le modèle d'essai écrit au hasard : aucun bilan lisible. La naissance finit quand même,
/// à la limite, juste après une réponse coupée comme dans un silence total.
#[test]
fn la_naissance_finit_toujours() {
    use embryon_naissance::Phase;
    let _g = UN_SEUL.lock().unwrap_or_else(|e| e.into_inner());
    for parle in [true, false] {
        let d = dossier(if parle { "fin-parle" } else { "fin-silence" });
        let cfg = config(&d, if parle { "bavard.gguf" } else { "bref.gguf" });
        let creer = Request::Create {
            password: MDP.into(),
            naissance: true,
        };
        let (e, _) = Essai::ouvrir_par(cfg.clone(), creer);
        e.envoyer(
            1,
            if parle {
                "Reveille-toi Embryon, moi je m'appelle Camille."
            } else {
                "Reveille-toi Embryon"
            },
        );
        e.jusqu_a(|e| matches!(e, Event::Token { .. } | Event::Answer { .. }));
        e.agent.send(Request::Stop);
        std::thread::sleep(Duration::from_millis(500));
        e.fermer();
        // Bien plus longtemps éveillée que la limite, sans rien savoir de l'essentiel.
        {
            let v = embryon_memory::Vault::open(&cfg.vault_dir(), MDP).unwrap();
            let m = embryon_memory::Memory::open(&v).unwrap();
            assert!(embryon_naissance::en_cours(&m));
            embryon_naissance::compter_eveil(&m, 40 * 60).unwrap();
        }
        let ouvrir = Request::Unlock {
            password: MDP.into(),
        };
        let (e, vus) = Essai::ouvrir_par(cfg.clone(), ouvrir);
        if parle {
            e.envoyer(2, "Raconte");
            e.agent.send(Request::Stop);
        }
        let nee = |e: &Event| phase(e) == Some(Phase::Nee);
        if !vus.iter().any(nee) {
            e.jusqu_a(nee);
        }
        if !parle {
            // Son nouveau départ est lu et enregistré dès que personne n'attend : le prochain lancement ne le relit pas.
            let gardee = cfg.vault_dir().join("preparation.scelle");
            // Celui de l'éveil y est déjà, écrit au plus tard à l'instant.
            let nee_a = std::time::SystemTime::now() + Duration::from_millis(500);
            let ecrit = || gardee.metadata().and_then(|m| m.modified());
            for _ in 0..200 {
                if ecrit().is_ok_and(|t| t > nee_a) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            e.fermer();
            let ouvrir = Request::Unlock {
                password: MDP.into(),
            };
            let (e, _) = Essai::ouvrir_par(cfg.clone(), ouvrir);
            e.envoyer(3, "Bonjour.");
            let v = e.jusqu_a(|e| matches!(e, Event::Answer { .. } | Event::Echec { .. }));
            let relue =
                |e: &Event| matches!(e, Event::Progress { message } if message.contains("prépare"));
            assert!(gardee.is_file() && !v.iter().any(relue), "{v:?}");
            e.fermer();
        } else {
            e.agent.send(Request::Stop);
            e.fermer();
        }
        let v = embryon_memory::Vault::open(&cfg.vault_dir(), MDP).unwrap();
        let m = embryon_memory::Memory::open(&v).unwrap();
        let n = embryon_naissance::etat(&m).unwrap().unwrap();
        // Dit juste avant une réponse coupée : il est gardé quand même.
        let prenom = parle.then(|| "Camille".to_owned());
        assert_eq!((n.phase, n.prenom), (Phase::Nee, prenom));
        assert!(n.premier_souvenir.is_some());
        drop((m, v));
        let _ = std::fs::remove_dir_all(d);
    }
}

/// Un décor sans outil pour agir : elle ne peut que percevoir ce qui l'entoure.
struct Decor;

impl ToolBox for Decor {
    fn specs(&self) -> Vec<embryon_llm::ToolSpec> {
        Vec::new()
    }
    fn consignes(&self) -> String {
        String::new()
    }
    fn call(&mut self, _: &embryon_llm::ToolCall) -> ToolOutput {
        ToolOutput::erreur("aucun outil")
    }
    fn environnement(&self) -> Vec<embryon_naissance::Chose> {
        use embryon_naissance::{Acces, Chose, Nature};
        let chose = |nom: &str, nature, quoi: &str, acces| Chose {
            nom: nom.into(),
            nature,
            quoi: quoi.into(),
            acces,
        };
        vec![
            chose(
                "ton corps",
                Nature::Corps,
                "une boule de lumière qui flotte sur l'écran de ce PC, et c'est toi : tu la \
                 déplaces et tu changes ses couleurs, comme on bouge sa main",
                Acces::Libre,
            ),
            chose(
                "ta voix",
                Nature::Corps,
                "c'est par elle qu'on t'entend quand on te parle à voix haute",
                Acces::Libre,
            ),
            chose("caméra", Nature::Sens, "voir par la webcam", Acces::Eteint),
            chose(
                "ce PC",
                Nature::Accessoire,
                "la machine où tu vis : c'est dans ses circuits que tu penses, et ce que tu \
                 penses n'en sort pas",
                Acces::Libre,
            ),
        ]
    }
}

/// La fenêtre se ferme juste après son prénom : au réveil suivant, elle le connaît.
/// `EMBRYON_ESSAI_MODELE=/chemin/modele.gguf cargo test … --ignored --nocapture prenom_garde`
#[test]
#[ignore = "demande un vrai modèle"]
fn prenom_garde_apres_une_fermeture() {
    let _g = UN_SEUL.lock().unwrap_or_else(|e| e.into_inner());
    let modele = PathBuf::from(std::env::var("EMBRYON_ESSAI_MODELE").unwrap());
    let d = dossier("prenom");
    let mut cfg = config(&d, "bref.gguf");
    cfg.models_dir = modele.parent().unwrap().into();
    cfg.core.file = modele.file_name().unwrap().into();
    cfg.reflex.file = cfg.core.file.clone();
    let repondre = |premier: bool, dit: &str| {
        let (tx, rx) = channel();
        let agent = agent::spawn_with_tools(cfg.clone(), false, None, move |e| {
            let _ = tx.send(e);
        });
        let password = MDP.into();
        agent.send(if premier {
            Request::Create {
                password,
                naissance: true,
            }
        } else {
            Request::Unlock { password }
        });
        agent.send(Request::Send {
            text: dit.into(),
            image: None,
            id: 1,
            contexte: None,
        });
        let texte = loop {
            match rx.recv_timeout(Duration::from_secs(600)).unwrap() {
                Event::Answer { text, id: 1, .. } => break text,
                Event::Echec { message, .. } => panic!("{message}"),
                _ => {}
            }
        };
        agent.send(Request::Quit);
        while !matches!(
            rx.recv_timeout(Duration::from_secs(600)).unwrap(),
            Event::Closed { .. }
        ) {}
        println!("Lui : {dit}\nEmbryon : {texte}\n");
        texte
    };
    repondre(true, "Réveille-toi Embryon. Moi c'est Camille.");
    let r = repondre(false, "Bonjour ! Tu te souviens de mon prénom ?");
    let v = embryon_memory::Vault::open(&cfg.vault_dir(), MDP).unwrap();
    let m = embryon_memory::Memory::open(&v).unwrap();
    let etat = embryon_naissance::etat(&m).unwrap().unwrap();
    assert_eq!(etat.prenom.as_deref(), Some("Camille"));
    assert!(r.contains("Camille"), "{r}");
    std::fs::remove_dir_all(d).ok();
}

/// À lire, pas à compter : ce que donne une naissance avec un vrai modèle (gabarit de Gemma 4).
/// `EMBRYON_ESSAI_MODELE=/chemin/modele.gguf cargo test … --ignored --nocapture naissance_lue`
#[test]
#[ignore = "demande un vrai modèle"]
fn naissance_lue() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            "warn,embryon_naissance=info,embryon_runtime=info,embryon_llm::chaleur=info",
        )
        .try_init();
    let _g = UN_SEUL.lock().unwrap_or_else(|e| e.into_inner());
    let modele = PathBuf::from(std::env::var("EMBRYON_ESSAI_MODELE").unwrap());
    let d = dossier("lue");
    let mut cfg = config(&d, "bref.gguf");
    cfg.models_dir = modele.parent().unwrap().into();
    cfg.core.file = modele.file_name().unwrap().into();
    cfg.reflex.file = cfg.core.file.clone();
    let (tx, rx) = channel();
    let agent = agent::spawn_with_tools(cfg.clone(), false, Some(Box::new(Decor)), move |e| {
        let _ = tx.send(e);
    });
    agent.send(Request::Create {
        password: MDP.into(),
        naissance: true,
    });
    // Au processeur, une réponse prend des minutes.
    let jusqu_a = |fin: &dyn Fn(&Event) -> bool, secondes| loop {
        let Ok(e) = rx.recv_timeout(Duration::from_secs(secondes)) else {
            return;
        };
        match &e {
            Event::Answer { text, id, .. } => println!("[{id}] Embryon : {text}\n"),
            Event::Token { .. } => {}
            Event::Echec { message, .. } | Event::Error { message } => panic!("{message}"),
            e => println!("  ({e:?})"),
        }
        if fin(&e) {
            return;
        }
    };
    jusqu_a(&|e| matches!(e, Event::Ready { .. }), 600);
    for (i, dit) in [
        "Réveille-toi Embryon",
        "Bonjour. Je m'appelle Camille, je suis content que tu sois là.",
        "C'est moi qui t'ai construite. J'avais envie de quelqu'un avec qui réfléchir et inventer.",
    ]
    .iter()
    .enumerate()
    {
        let id = i as u64 + 1;
        println!("Lui : {dit}");
        agent.send(Request::Send {
            text: (*dit).into(),
            image: None,
            id,
            contexte: None,
        });
        jusqu_a(
            &|e| matches!(e, Event::Answer { id: j, .. } if *j == id),
            600,
        );
        // Deux prises de parole d'elle-même, ou deux minutes et demie de silence.
        for _ in 0..2 {
            jusqu_a(&|e| matches!(e, Event::Answer { .. }), 150);
        }
    }
    // Elle finit d'elle-même, ou au plus tard avant sa première nuit.
    let finie = std::cell::Cell::new(false);
    let debut = std::time::Instant::now();
    while !finie.get() && debut.elapsed() < Duration::from_secs(1200) {
        jusqu_a(
            &|e| {
                finie.set(finie.get() || phase(e) == Some(embryon_naissance::Phase::Nee));
                finie.get() || matches!(e, Event::Answer { .. })
            },
            300,
        );
    }
    println!(
        "finie d'elle-même : {} ({:?})",
        finie.get(),
        debut.elapsed()
    );
    if !finie.get() {
        agent.send(Request::Evoluer);
        jusqu_a(&|e| phase(e) == Some(embryon_naissance::Phase::Nee), 300);
    }
    agent.send(Request::Quit);
    jusqu_a(&|e| matches!(e, Event::Closed { .. }), 900);
    let v = embryon_memory::Vault::open(&cfg.vault_dir(), MDP).unwrap();
    let m = embryon_memory::Memory::open(&v).unwrap();
    println!("{:#?}", embryon_naissance::etat(&m).unwrap());
    for s in m.list_memories(20).unwrap() {
        println!("- {}", s.content);
    }
    let _ = std::fs::remove_dir_all(d);
}

/// Le micro n'entend rien : même appel, même résultat, sans fin.
struct Silence {
    ecoutes: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    /// Résultat différent à chaque fois : seule la limite d'étapes peut arrêter.
    change: bool,
}

impl ToolBox for Silence {
    fn specs(&self) -> Vec<embryon_llm::ToolSpec> {
        vec![embryon_llm::ToolSpec::new(
            "ecouter",
            "écoute la pièce",
            Vec::new(),
        )]
    }
    fn consignes(&self) -> String {
        String::new()
    }
    fn call(&mut self, _: &embryon_llm::ToolCall) -> ToolOutput {
        let n = self
            .ecoutes
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let sons = if self.change { n } else { 0 };
        ToolOutput::ok("rien de net", serde_json::json!({ "sons": sons }))
    }
}

/// Vu sur le PC : 106 écoutes de suite dans le silence, sans jamais répondre.
#[test]
fn un_outil_rappele_sans_fin_finit_par_une_reponse() {
    let _seul = UN_SEUL.lock().unwrap_or_else(|e| e.into_inner());
    for (change, voulu) in [(false, 3), (true, embryon_runtime::outils::MAX_ETAPES)] {
        let d = dossier(if change { "tetu-change" } else { "tetu" });
        let ecoutes = std::sync::Arc::default();
        let e = Essai::ouvrir_avec(
            config(&d, "tetu.gguf"),
            true,
            Some(Box::new(Silence {
                ecoutes: std::sync::Arc::clone(&ecoutes),
                change,
            })),
        );
        e.envoyer(1, "Quels sons entends-tu ?");
        let (texte, _, interrompue) = e.reponse(1);
        assert!(!texte.trim().is_empty() && !interrompue, "{texte:?}");
        assert_eq!(ecoutes.load(std::sync::atomic::Ordering::SeqCst), voulu);
        // La conversation reste utilisable.
        e.envoyer(2, "Merci.");
        e.reponse(2);
        e.fermer();
        let _ = std::fs::remove_dir_all(d);
    }
}

/// Vu sur le PC : au réveil, « Bonjour » attendait la fin de ce qu'elle faisait d'elle-même.
#[test]
fn un_message_passe_avant_ce_qu_elle_fait_d_elle_meme() {
    let _seul = UN_SEUL.lock().unwrap_or_else(|e| e.into_inner());
    let d = dossier("cede");
    let e = Essai::ouvrir_avec(
        config(&d, "bavard.gguf"),
        true,
        Some(Box::new(Insatisfaite(std::sync::Arc::default()))),
    );
    e.envoyer(1, "Dessine un chat.");
    e.jusqu_a(|e| matches!(e, Event::Token { .. }));
    e.agent.send(Request::Stop);
    e.jusqu_a(|e| matches!(e, Event::Answer { id: 1, .. }));
    // Elle réagit à sa création, sans jamais finir.
    e.jusqu_a(|e| matches!(e, Event::Suite { .. }));
    e.jusqu_a(|e| matches!(e, Event::Token { .. }));
    e.envoyer(2, "Bonjour.");
    let v = e.jusqu_a(|e| matches!(e, Event::Debut { id: 2 }));
    let ecrits = v
        .iter()
        .filter(|e| matches!(e, Event::Token { .. }))
        .count();
    assert!(ecrits < 500, "{ecrits} lettres écrites avant de lui céder");
    e.jusqu_a(|e| matches!(e, Event::Token { .. }));
    e.agent.send(Request::Stop);
    e.jusqu_a(|e| matches!(e, Event::Answer { id: 2, .. }));
    e.fermer();
    let _ = std::fs::remove_dir_all(d);
}
