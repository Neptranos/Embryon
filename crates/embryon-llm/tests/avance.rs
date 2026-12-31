//! Lire un message pendant qu'il s'écrit ne doit rien changer à la réponse, même avec les
//! couches à fenêtre glissante de Gemma. Modèle : scripts/dev/modele-minuscule.py.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;

use embryon_llm::{ChatSession, Engine, LoadOptions, Role, SessionOptions, Turn};

/// Un calcul à la fois : deux jeux de fils se gêneraient sans fin.
static UN_SEUL: Mutex<()> = Mutex::new(());

fn poser(s: &mut ChatSession<'_>, passe: &str, brouillons: &[&str], message: &str) -> String {
    s.reset();
    s.ask(passe, 40, |_| {}).unwrap();
    let avant = s.ctx_used();
    let stop = AtomicBool::new(false);
    for (i, b) in brouillons.iter().enumerate() {
        if i % 2 == 0 {
            s.lire_d_avance(b, &stop).unwrap();
            assert_eq!(s.ctx_used(), avant, "la conversation ne doit pas bouger");
        }
        s.sonder(b, "Veux-tu intervenir ?", 12, &stop).unwrap();
        assert_eq!(s.ctx_used(), avant, "la conversation ne doit pas bouger");
    }
    s.ask(message, 40, |_| {}).unwrap().0
}

#[test]
fn lire_d_avance_ne_change_pas_la_reponse() {
    let _g = UN_SEUL.lock().unwrap_or_else(|e| e.into_inner());
    let modele = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../embryon-runtime/tests/donnees/glissant.gguf");
    let engine = Engine::new(false).unwrap();
    let model = engine
        .load(
            &modele,
            &LoadOptions {
                n_gpu_layers: 0,
                ..Default::default()
            },
        )
        .unwrap();
    let opts = SessionOptions {
        n_ctx: 8192,
        ..Default::default()
    };
    let mut s = model.chat(&opts, "Tu es Embryon.", 0.0).unwrap();

    let long = "je raconte une longue histoire de bateau et de vent, ".repeat(16);
    let autre = "un tout autre sujet, sans rapport avec la mer ni le vent. ".repeat(12);
    for passe in ["Bonjour".to_owned(), autre.repeat(4)] {
        let message = format!("{long} et voila la fin");
        let attendu = poser(&mut s, &passe, &[], &message);
        assert_ne!(
            attendu,
            poser(&mut s, &passe, &[], &autre),
            "le modèle d'essai doit dépendre de ce qu'il lit"
        );
        let cas: [&[&str]; 4] = [
            // Le message grandit.
            &[&long[..100], &long[..400], &long],
            // Il revient en arrière, d'un peu puis de beaucoup.
            &[&long, &long[..780]],
            &[&long, &long[..60]],
            // Il change tout à fait d'avis.
            &[&autre, "je"],
        ];
        for (i, brouillons) in cas.iter().enumerate() {
            assert_eq!(
                poser(&mut s, &passe, brouillons, &message),
                attendu,
                "cas {i}"
            );
        }
        // Se demander s'il faut réfléchir ne laisse pas de trace non plus.
        s.reset();
        s.ask(&passe, 40, |_| {}).unwrap();
        let avant = s.ctx_used();
        let stop = AtomicBool::new(false);
        let p = s
            .juger(
                &message,
                "Facile ou difficile ?",
                ("difficile", "facile"),
                &stop,
            )
            .unwrap();
        assert!(p.is_none_or(|p| (0.0..=1.0).contains(&p)));
        assert_eq!(s.ctx_used(), avant);
        assert_eq!(s.ask(&message, 40, |_| {}).unwrap().0, attendu, "jugement");
        // Il efface presque tout : la réponse dépend alors surtout de ce qui précédait.
        let court = &long[..30];
        assert_eq!(
            poser(&mut s, &passe, &[&long, &long[..25]], court),
            poser(&mut s, &passe, &[], court),
            "message raccourci"
        );
    }
}

/// L'invite gardée en octets sert à une autre session, même avec un autre contexte.
#[test]
fn invite_gardee_d_un_lancement_a_l_autre() {
    let _g = UN_SEUL.lock().unwrap_or_else(|e| e.into_inner());
    for nom in ["glissant", "qwen4"] {
        let modele = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../embryon-runtime/tests/donnees/{nom}.gguf"));
        let engine = Engine::new(false).unwrap();
        let options = LoadOptions {
            n_gpu_layers: 0,
            ..Default::default()
        };
        let model = engine.load(&modele, &options).unwrap();
        let opts = |n_ctx| SessionOptions {
            n_ctx,
            ..Default::default()
        };
        let invite: String = (0..220)
            .map(|i| format!("r{} ", i * i * 7919 % 9973))
            .collect();
        let question = "je raconte une longue histoire de bateau et de vent";
        let mut s = model.chat(&opts(8192), &invite, 0.0).unwrap();
        s.prechauffer().unwrap();
        let octets = s.tete_a_garder().expect("l'invite vient d'être lue");
        assert!(s.tete_a_garder().is_none(), "une seule fois");
        let attendu = s.ask(question, 40, |_| {}).unwrap().0;
        drop(s);

        let mut s = model.chat(&opts(4096), &invite, 0.0).unwrap();
        assert!(!s.rendre_tete(&octets[..3]) && !s.tete_prete());
        assert!(s.rendre_tete(&octets) && s.tete_prete());
        s.prechauffer().unwrap();
        assert!(s.tete_a_garder().is_none(), "{nom} : elle a été relue");
        assert_eq!(s.ask(question, 40, |_| {}).unwrap().0, attendu, "{nom}");
        drop(s);

        // Octets abîmés : relue, sans erreur.
        let mut s = model.chat(&opts(4096), &invite, 0.0).unwrap();
        s.rendre_tete(&octets[..octets.len() / 2]);
        s.prechauffer().unwrap();
        assert_eq!(s.ask(question, 40, |_| {}).unwrap().0, attendu, "{nom}");
        // Autre invite : elle ne sert pas.
        let mut s = model.chat(&opts(4096), &invite[4..], 0.0).unwrap();
        s.rendre_tete(&octets);
        assert!(!s.tete_prete());
    }
}

/// L'invite remise en place d'un coup donne la même réponse que l'invite relue.
#[test]
fn invite_gardee_meme_reponse() {
    let _g = UN_SEUL.lock().unwrap_or_else(|e| e.into_inner());
    for nom in ["glissant", "qwen4"] {
        let modele = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../embryon-runtime/tests/donnees/{nom}.gguf"));
        let engine = Engine::new(false).unwrap();
        let model = engine
            .load(
                &modele,
                &LoadOptions {
                    n_gpu_layers: 0,
                    ..Default::default()
                },
            )
            .unwrap();
        let opts = SessionOptions {
            n_ctx: 8192,
            ..Default::default()
        };
        let invite: String = (0..220)
            .map(|i| format!("r{} ", i * i * 7919 % 9973))
            .collect();
        let neuve = |message: &str| {
            let mut s = model.chat(&opts, &invite, 0.0).unwrap();
            s.ask(message, 40, |_| {}).unwrap().0
        };
        let a = "je raconte une longue histoire de bateau et de vent, ".repeat(16);
        let b = "un tout autre sujet, sans rapport avec la mer ni le vent. ".repeat(12);
        let (a, b) = (a.as_str(), b.as_str());
        let mut s = model.chat(&opts, &invite, 0.0).unwrap();
        for (i, m) in [a, b, a].into_iter().enumerate() {
            s.reset();
            if i == 1 {
                // Un autre travail entre-temps, avec sa propre longue consigne.
                s.a_part(&"Autre consigne. ".repeat(80), &[], 0.0, None, |s| {
                    s.ask("Va.", 10, |_| {})
                })
                .unwrap();
                s.reset();
            }
            if i == 2 {
                // Une pensée de fond arrêtée pendant sa lecture ne lit rien et n'abîme rien.
                s.ask(a, 5, |_| {}).unwrap();
                let occupe = s.ctx_used();
                let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
                let (texte, stats) = s
                    .a_part(&"Autre consigne. ".repeat(80), &[], 0.0, Some(stop), |s| {
                        s.ask("Va.", 10, |_| {})
                    })
                    .unwrap();
                assert!(texte.is_empty() && stats.interrompue && stats.prompt_tokens == 0);
                assert_eq!(s.ctx_used(), occupe);
                s.reset();
            }
            assert_eq!(s.ask(m, 40, |_| {}).unwrap().0, neuve(m), "{nom}, {i}");
            assert!(s.ctx_used() > 1000);
        }
        // Le Qwen4 d'essai écrit toujours la même chose : lui ne vérifie que le mécanisme.
        if nom == "glissant" {
            assert_ne!(
                neuve(a),
                neuve(b),
                "le modèle d'essai doit dépendre de ce qu'il lit"
            );
        }
    }
}

/// Refaire le contexte pendant un silence : fini, c'est le même que d'habitude ; interrompu, la
/// conversation d'avant reprend comme si de rien n'était.
#[test]
fn contexte_refait_au_calme() {
    let _g = UN_SEUL.lock().unwrap_or_else(|e| e.into_inner());
    let modele = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../embryon-runtime/tests/donnees/glissant.gguf");
    let engine = Engine::new(false).unwrap();
    let options = LoadOptions {
        n_gpu_layers: 0,
        ..Default::default()
    };
    let model = engine.load(&modele, &options).unwrap();
    let opts = SessionOptions {
        n_ctx: 8192,
        ..Default::default()
    };
    let passe = "je raconte une longue histoire de bateau et de vent, ".repeat(30);
    let tour = |role, content: &str| Turn {
        role,
        content: content.into(),
    };
    let amorce = || vec![tour(Role::User, &passe), tour(Role::Assistant, "Je vois.")];
    let mut s = model.chat(&opts, "Tu es Embryon.", 0.0).unwrap();
    let stop = |oui| std::sync::Arc::new(AtomicBool::new(oui));

    s.ask(&passe, 20, |_| {}).unwrap();
    let attendu = s.ask("et la suite ?", 40, |_| {}).unwrap().0;
    s.reset();
    s.ask(&passe, 20, |_| {}).unwrap();
    let (occupe, etat) = (s.ctx_used(), s.sauver());
    s.preparer("Tu es Embryon.", &[], amorce(), 0);
    assert!(!s.prechauffer_au_calme(&stop(true)).unwrap());
    assert_eq!(s.ctx_used(), 0);
    s.preparer("Tu es Embryon.", &[], Vec::new(), 0);
    s.restaurer(&etat).unwrap();
    assert_eq!(s.ctx_used(), occupe);
    assert_eq!(s.ask("et la suite ?", 40, |_| {}).unwrap().0, attendu);

    let mut suite = |calme: bool| {
        s.preparer("Tu es Embryon.", &[], amorce(), 0);
        if calme {
            assert!(s.prechauffer_au_calme(&stop(false)).unwrap());
        } else {
            s.prechauffer().unwrap();
        }
        s.ask("et la suite ?", 40, |_| {}).unwrap().0
    };
    assert_eq!(suite(true), suite(false));
}

/// Sa naissance finie, elle relit une autre invite : s'il écrit pendant ce temps, la conversation
/// d'avant revient telle quelle, et la lecture reprend ensuite sans rien changer à ses réponses.
#[test]
fn changer_d_invite_sans_faire_attendre() {
    let _g = UN_SEUL.lock().unwrap_or_else(|e| e.into_inner());
    let modele = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../embryon-runtime/tests/donnees/glissant.gguf");
    let engine = Engine::new(false).unwrap();
    let options = LoadOptions {
        n_gpu_layers: 0,
        ..Default::default()
    };
    let model = engine.load(&modele, &options).unwrap();
    let opts = SessionOptions {
        n_ctx: 8192,
        ..Default::default()
    };
    let nouvelle = "Tu es née, voici tout ce que tu sais faire. ".repeat(60);
    let amorce = || {
        vec![
            Turn {
                role: Role::User,
                content: "je suis là".into(),
            },
            Turn {
                role: Role::Assistant,
                content: "Je vois.".into(),
            },
        ]
    };
    let mut s = model.chat(&opts, "Tu t'éveilles.", 0.0).unwrap();
    s.ask("je suis là", 20, |_| {}).unwrap();
    let avant = s.ask("et la suite ?", 40, |_| {}).unwrap().0;
    s.reset();
    s.preparer(&nouvelle, &[], amorce(), 0);
    let apres = s.ask("et la suite ?", 40, |_| {}).unwrap().0;
    s.preparer("Tu t'éveilles.", &[], Vec::new(), 0);

    s.ask("je suis là", 20, |_| {}).unwrap();
    let occupe = s.ctx_used();
    let stop = std::sync::Arc::new(AtomicBool::new(true));
    // Arrêtée d'emblée, puis en pleine lecture : dans les deux cas, rien n'a bougé.
    assert!(!s.passer_a(&nouvelle, &[], amorce(), 0, &stop).unwrap());
    assert_eq!(s.ctx_used(), occupe);
    stop.store(false, std::sync::atomic::Ordering::SeqCst);
    let leve = std::sync::Arc::clone(&stop);
    let fil = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(15));
        leve.store(true, std::sync::atomic::Ordering::SeqCst);
    });
    let fini = s.passer_a(&nouvelle, &[], amorce(), 0, &stop).unwrap();
    fil.join().unwrap();
    println!("lecture finie avant l'arrêt : {fini}");
    if !fini {
        assert_eq!(s.ctx_used(), occupe);
        assert_eq!(s.ask("et la suite ?", 40, |_| {}).unwrap().0, avant);
        stop.store(false, std::sync::atomic::Ordering::SeqCst);
        assert!(s.passer_a(&nouvelle, &[], amorce(), 0, &stop).unwrap());
    }
    assert!(s.tete_prete());
    assert_eq!(s.ask("et la suite ?", 40, |_| {}).unwrap().0, apres);
}
