//! Freiner une carte chaude ne change pas les réponses : le calcul se repose toutes les
//! quelques couches. Thermomètre simulé, modèle de scripts/dev/modele-minuscule.py.

use std::path::PathBuf;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::mpsc::channel;
use std::time::Duration;

use embryon_llm::chaleur::{self, Etat};
use embryon_llm::{Engine, LoadOptions, SessionOptions};

/// Prochaine température lue, une seule fois ; `ENSUITE` après.
static CHAUD: AtomicI32 = AtomicI32::new(70);
static ENSUITE: AtomicI32 = AtomicI32::new(70);

#[test]
fn une_carte_chaude_donne_la_meme_reponse() {
    // Départ en douceur : lui non plus ne change rien aux réponses.
    std::env::set_var("EMBRYON_CHALEUR_DEPART", "1,30");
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
    let message = "je raconte une longue histoire de bateau et de vent, ".repeat(110);
    let repondre = || {
        let mut s = model.chat(&opts, "Tu es Embryon.", 0.0).unwrap();
        let debut = std::time::Instant::now();
        let r = [message.as_str(), "et la suite ?"].map(|m| s.ask(m, 40, |_| {}).unwrap().0);
        (r, debut.elapsed())
    };
    // Le tout premier passage est plus lent : il ne sert pas de repère.
    repondre();
    let (attendu, sans) = repondre();

    let (tx, rx) = channel();
    chaleur::surveiller_avec(
        || {
            Some(Box::new(|| {
                Some(CHAUD.swap(ENSUITE.load(Ordering::SeqCst), Ordering::SeqCst))
            }))
        },
        "1,20",
        move |e| tx.send(e).unwrap(),
    );
    assert!(chaleur::lisible());
    let (obtenu, froide) = repondre();
    assert_eq!(obtenu, attendu);
    assert!(
        froide > sans + Duration::from_millis(120),
        "départ en douceur"
    );
    assert!(rx.try_recv().is_err(), "rien à dire sous le seuil");

    // Le seuil est touché pendant la lecture, pas avant.
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(60));
        CHAUD.store(101, Ordering::SeqCst);
    });
    let (obtenu, avec) = repondre();
    println!("sans garde {sans:?}, sous le seuil {froide:?}, dosée {avec:?}");
    assert_eq!(obtenu, attendu, "mêmes calculs, mêmes mots");
    assert!(
        avec > sans + Duration::from_millis(300),
        "elle se repose vraiment : {sans:?} puis {avec:?}"
    );
    assert_eq!(rx.try_recv(), Ok(Etat::Ralentie), "et le dit");

    // Déjà chaude au début, sans jamais toucher le seuil : dosée aussi, sauf un court message.
    std::thread::sleep(Duration::from_secs(6));
    ENSUITE.store(82, Ordering::SeqCst);
    CHAUD.store(82, Ordering::SeqCst);
    let mut s = model.chat(&opts, "Tu es Embryon.", 0.0).unwrap();
    s.ask("bonjour", 5, |_| {}).unwrap();
    let dites: Vec<_> = rx.try_iter().collect();
    assert_eq!(dites, [Etat::Normale], "un court message n'attend pas");
    let (obtenu, chaude) = repondre();
    println!("déjà chaude {chaude:?}");
    assert_eq!(obtenu, attendu);
    assert!(chaude > sans + Duration::from_millis(300));
    assert_eq!(rx.try_recv(), Ok(Etat::Ralentie), "et le dit");

    // Le creux juste après un calcul ne la rend pas froide.
    ENSUITE.store(72, Ordering::SeqCst);
    CHAUD.store(72, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(100));
    let (obtenu, creux) = repondre();
    println!("dans le creux {creux:?}");
    assert_eq!(obtenu, attendu);
    assert!(creux > sans + Duration::from_millis(300));

    // Carte froide, lu d'avance pendant qu'il écrit : étalé sans rien afficher, même réponse.
    std::thread::sleep(Duration::from_secs(6));
    ENSUITE.store(50, Ordering::SeqCst);
    CHAUD.store(50, Ordering::SeqCst);
    let mut s = model.chat(&opts, "Tu es Embryon.", 0.0).unwrap();
    s.ask("bonjour", 5, |_| {}).unwrap();
    let _: Vec<_> = rx.try_iter().collect();
    let libre = std::sync::atomic::AtomicBool::new(false);
    let debut = std::time::Instant::now();
    s.lire_d_avance(&message, &libre).unwrap();
    let etalee = debut.elapsed();
    println!("d'avance {etalee:?}");
    assert!(etalee > sans + Duration::from_millis(300));
    s.ask(&message, 40, |_| {}).unwrap();
    assert!(rx.try_recv().is_err(), "personne n'attend : rien à dire");
}
