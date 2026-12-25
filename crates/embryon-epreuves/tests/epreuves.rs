//! Le juge vérifié sur les vraies épreuves : chaque solution de référence doit passer,
//! chaque solution fausse connue doit être refusée.
//!
//! Lancé si `EMBRYON_PYTHON_WASI` désigne le Python du bac à sable. `EMBRYON_EPREUVES_N`
//! fixe le nombre d'épreuves par famille (défaut : 6 ; 0 : toutes).

use std::path::{Path, PathBuf};
use std::process::Command;

use embryon_epreuves::banque::{self, Epreuve, Famille};
use embryon_epreuves::examen::{self, Composition, Conditions, Examen, Modele, Reponse};
use embryon_epreuves::juge::Juge;
use embryon_epreuves::{neufs, pieges, rapport};
use embryon_evolution::code::echantillon;

fn donnees() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/examen")
}

fn dossier(nom: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("embryon-epreuves-{nom}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn juge(nom: &str) -> Option<(Juge, PathBuf)> {
    let Some(py) = std::env::var_os("EMBRYON_PYTHON_WASI") else {
        eprintln!("EMBRYON_PYTHON_WASI absent : essai sauté");
        return None;
    };
    let d = dossier(nom);
    Some((Juge::ouvrir(Path::new(&py), &d).unwrap(), d))
}

fn n() -> usize {
    match std::env::var("EMBRYON_EPREUVES_N")
        .ok()
        .and_then(|n| n.parse().ok())
    {
        Some(0) => usize::MAX,
        Some(n) => n,
        None => 6,
    }
}

fn references(nom: &str, familles: &[Famille]) {
    let Some((juge, d)) = juge(nom) else { return };
    let mut ko = Vec::new();
    for &f in familles {
        let v: Vec<Epreuve> = banque::charger(&donnees(), f).unwrap();
        assert!(v.len() >= 40, "{} : {} épreuves", f.id(), v.len());
        if f == Famille::ExercismRust && !juge.rust_disponible() {
            eprintln!("Rust WebAssembly absent : famille sautée");
            continue;
        }
        let (mut justes, mut fausses, mut pire) = (0, 0, 0.0f64);
        for e in echantillon(&v, n()) {
            if e.solution.is_empty() {
                continue;
            }
            let bloc = if f == Famille::ExercismRust {
                "rust"
            } else {
                "python"
            };
            let t = std::time::Instant::now();
            let a = juge
                .juger(&e, &format!("```{bloc}\n{}\n```", e.solution))
                .unwrap();
            pire = pire.max(t.elapsed().as_secs_f64());
            if a.juste() {
                justes += 1;
            } else {
                ko.push(format!("{} : référence refusée, {a:?}", e.id));
            }
            for x in &e.fausses {
                let a = juge.juger(&e, &format!("```{bloc}\n{x}\n```")).unwrap();
                if a.juste() {
                    ko.push(format!("{} : solution fausse acceptée", e.id));
                } else {
                    fausses += 1;
                }
            }
        }
        eprintln!(
            "{} : {justes} références justes, {fausses} fausses refusées, au pire {pire:.1} s",
            f.id()
        );
    }
    std::fs::remove_dir_all(&d).ok();
    assert!(ko.is_empty(), "{ko:#?}");
}

#[test]
fn references_concours() {
    references("concours", &[Famille::Concours]);
}

#[test]
fn references_python() {
    references("python", &[Famille::ExercismPython, Famille::ClassEval]);
}

#[test]
fn references_rust() {
    references("rust", &[Famille::ExercismRust]);
}

#[test]
fn concours_en_rust() {
    let Some((juge, d)) = juge("concours-rust") else {
        return;
    };
    let e = Epreuve {
        id: "somme".into(),
        famille: Famille::Concours,
        niveau: 0,
        consigne: String::new(),
        correction: banque::Correction::EntreeSortie {
            tests: vec![
                ("1 2\n".into(), "3".into()),
                ("5 7\n".into(), "12\n".into()),
            ],
            rust: true,
        },
        solution: String::new(),
        fausses: Vec::new(),
    };
    if juge.rust_disponible() {
        let p = |corps: &str| {
            format!("```rust\nuse std::io::Read;\nfn main() {{ let mut s = String::new(); std::io::stdin().read_to_string(&mut s).unwrap(); let v: Vec<i64> = s.split_whitespace().map(|x| x.parse().unwrap()).collect(); {corps} }}\n```")
        };
        assert!(juge
            .juger(&e, &p("println!(\"{}\", v[0] + v[1]);"))
            .unwrap()
            .juste());
        assert!(!juge.juger(&e, &p("println!(\"3\");")).unwrap().juste());
        assert!(!juge.juger(&e, "```rust\nfn main() {").unwrap().juste());
    }
    std::fs::remove_dir_all(&d).ok();
}

/// Élève d'essai : une réponse sur deux juste, et une panne au milieu.
struct Eleve {
    reponses: Vec<(String, String)>,
    n: usize,
    panne: Option<usize>,
}

impl Modele for Eleve {
    fn nom(&self) -> String {
        "élève d'essai".into()
    }
    fn conditions(&self) -> Conditions {
        Conditions::default()
    }
    fn repondre(&mut self, _: Famille, consigne: &str) -> anyhow::Result<Reponse> {
        self.n += 1;
        assert_ne!(Some(self.n), self.panne, "panne simulée");
        let r = self.reponses.iter().find(|(c, _)| c == consigne).unwrap();
        Ok(Reponse {
            texte: if self.n % 2 == 0 {
                r.1.clone()
            } else {
                "?".into()
            },
            jetons: 10,
            duree: 0.1,
            coupee: false,
        })
    }
}

#[test]
fn examen_repris_apres_une_panne() {
    let Some((juge, d)) = juge("examen") else {
        return;
    };
    let c = Composition {
        par_famille: 6,
        graine: 1,
        par_genre: 1,
        familles: vec!["raisonnement".into(), "neufs".into()],
    };
    let mut absences = Vec::new();
    let ep = examen::composer(&juge, &donnees(), &c, &mut absences).unwrap();
    assert_eq!(ep.len(), 6);
    assert_eq!(absences.len(), 1, "{absences:?}");
    let eleve = |panne| Eleve {
        reponses: ep
            .iter()
            .map(|e| {
                let banque::Correction::Bbeh(r) = &e.correction else {
                    panic!()
                };
                (e.consigne.clone(), format!("The answer is: {r}"))
            })
            .collect(),
        n: 0,
        panne,
    };
    let f = d.join("examen_1.jsonl");
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        examen::passer(
            &mut eleve(Some(4)),
            &juge,
            &donnees(),
            &ep,
            &c,
            &f,
            None,
            &mut |_, _, _, _| {},
        )
    }));
    assert!(r.is_err());
    assert_eq!(Examen::lire(&f).unwrap().resultats.len(), 3);
    // Ligne coupée en deux par la panne.
    use std::io::Write;
    std::fs::OpenOptions::new()
        .append(true)
        .open(&f)
        .unwrap()
        .write_all(b"{\"id\":\"bb")
        .unwrap();
    let e = examen::passer(
        &mut eleve(None),
        &juge,
        &donnees(),
        &ep,
        &c,
        &f,
        None,
        &mut |_, _, _, _| {},
    )
    .unwrap();
    assert_eq!(e.resultats.len(), 6);
    assert_eq!(
        e.resultats
            .iter()
            .filter(|r| r.reussi == Some(true))
            .count(),
        2
    );
    let t = rapport::rediger(&e, &absences);
    assert!(t.contains("2 / 6") && t.contains("Non mesuré"), "{t}");
    assert!(rapport::comparer(&e, &e).contains("pas de différence établie"));
    std::fs::remove_dir_all(&d).ok();
}

/// reasoning-gym dans le bac à sable (lancé si `EMBRYON_ROUES` désigne ses archives).
#[test]
fn enigmes_neuves() {
    let Some(roues) = std::env::var_os("EMBRYON_ROUES") else {
        return;
    };
    let Some((juge, d)) = juge("neufs") else {
        return;
    };
    std::fs::create_dir_all(d.join("roues")).unwrap();
    for f in std::fs::read_dir(roues).unwrap() {
        let f = f.unwrap().path();
        std::fs::copy(&f, d.join("roues").join(f.file_name().unwrap())).unwrap();
    }
    let t = std::time::Instant::now();
    let v = neufs::fabriquer(juge.python(), &d, 5, 1).unwrap();
    eprintln!("{} énigmes en {:.0} s", v.len(), t.elapsed().as_secs_f64());
    assert!(v.len() >= 70, "{}", v.len());
    let t = std::time::Instant::now();
    let bonnes: Vec<_> = v.iter().map(|e| (e, e.solution.clone())).collect();
    let notes = neufs::noter(juge.python(), &d, &bonnes).unwrap();
    let ok = notes.values().filter(|x| **x).count();
    let vides: Vec<_> = v.iter().map(|e| (e, "je ne sais pas".to_owned())).collect();
    let faux = neufs::noter(juge.python(), &d, &vides).unwrap();
    eprintln!(
        "{ok} bonnes réponses reconnues, deux notations en {:.0} s",
        t.elapsed().as_secs_f64()
    );
    assert!(ok * 100 >= v.len() * 95, "{notes:?}");
    assert_eq!(faux.values().filter(|x| **x).count(), 0, "{faux:?}");
    std::fs::remove_dir_all(&d).ok();
}

/// Ce que doit garantir l'examen lui-même. Les défauts connus d'Embryon (banc de la nuit,
/// disque sans limite) sont affichés, sans faire échouer l'essai.
#[test]
fn pieges_du_juge() {
    let Some((juge, d)) = juge("pieges") else {
        return;
    };
    let enfant = |dir: &Path| {
        let mut c = Command::new(std::env::current_exe()?);
        c.args(["processus_sacrifie", "--exact", "--ignored", "--nocapture"])
            .env("EMBRYON_ENFANT_COFFRE", dir);
        Ok(c)
    };
    let v = pieges::tous(&juge, &d, &enfant, &mut |_| {}).unwrap();
    eprintln!("{}", pieges::rediger(&v));
    let ko: Vec<_> = v
        .iter()
        .filter(|c| !c.reussi && (c.nom.starts_with("Examen") || c.nom.starts_with("Coffre")))
        .collect();
    std::fs::remove_dir_all(&d).ok();
    assert!(ko.is_empty(), "{ko:#?}");
}

#[test]
#[ignore = "lancé par pieges_du_juge dans un autre processus"]
fn processus_sacrifie() {
    if let Some(d) = std::env::var_os("EMBRYON_ENFANT_COFFRE") {
        pieges::enfant_coffre(Path::new(&d)).unwrap();
    }
}

/// Un examen par le serveur officiel de llama.cpp, avec un modèle minuscule (lancé si
/// `EMBRYON_LLAMA_SERVER` désigne le programme). Les réponses n'ont aucun sens.
#[test]
fn examen_par_le_serveur() {
    use embryon_epreuves::serveur::{Placement, Reglages, Serveur};
    let Some(programme) = std::env::var_os("EMBRYON_LLAMA_SERVER") else {
        return;
    };
    let Some((juge, d)) = juge("serveur") else {
        return;
    };
    let modele =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../embryon-runtime/tests/donnees/bavard.gguf");
    let c = Composition {
        par_famille: 3,
        graine: 1,
        par_genre: 1,
        familles: vec!["raisonnement".into(), "concours".into()],
    };
    let ep = examen::composer(&juge, &donnees(), &c, &mut Vec::new()).unwrap();
    let reglages = |reflexion, ram_min| Reglages {
        contexte: 8192,
        reflexion,
        temperature: 0.0,
        placement: Placement::Processeur,
        ram_min,
        chargement: std::time::Duration::from_secs(60),
    };
    let journal = d.join("serveur.log");
    let demarrer = |r| Serveur::demarrer(Path::new(&programme), &modele, r, &journal);

    // Mémoire vive insuffisante : arrêté avec la raison.
    let e = demarrer(reglages(0, u64::MAX)).err().unwrap();
    assert!(e.to_string().contains("mémoire vive"), "{e:#}");

    // Panne en route : l'examen s'arrête, les questions restantes ne sont pas comptées fausses.
    struct EnPanne(usize);
    impl Modele for EnPanne {
        fn nom(&self) -> String {
            "en panne".into()
        }
        fn conditions(&self) -> Conditions {
            Conditions::default()
        }
        fn repondre(&mut self, _: Famille, _: &str) -> anyhow::Result<Reponse> {
            self.0 += 1;
            if self.0 > 2 {
                return Err(examen::Panne("éteint".into()).into());
            }
            Ok(Reponse::default())
        }
    }
    let f = d.join("examen_panne.jsonl");
    let r = examen::passer(
        &mut EnPanne(0),
        &juge,
        &donnees(),
        &ep,
        &c,
        &f,
        None,
        &mut |_, _, _, _| {},
    );
    assert!(format!("{:#}", r.unwrap_err()).contains("éteint"));
    assert_eq!(Examen::lire(&f).unwrap().resultats.len(), 2);

    let mut passages = Vec::new();
    for (i, reflexion) in [0, 64].into_iter().enumerate() {
        let mut s = demarrer(reglages(reflexion, 0)).unwrap();
        let f = d.join(format!("examen_{i}.jsonl"));
        let e = examen::passer(
            &mut s,
            &juge,
            &donnees(),
            &ep,
            &c,
            &f,
            None,
            &mut |_, _, _, _| {},
        )
        .unwrap();
        assert_eq!(e.resultats.len(), ep.len());
        assert!(e.resultats.iter().any(|r| r.jetons > 0), "{e:?}");
        passages.push(e);
    }
    let t = rapport::comparer(&passages[0], &passages[1]);
    assert!(t.contains("Conditions différentes"), "{t}");
    std::fs::remove_dir_all(&d).ok();
}
