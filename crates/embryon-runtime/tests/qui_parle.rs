//! « Je », dans une question, c'est lui ; dans un souvenir d'elle, c'est elle. Avec un vrai modèle :
//! `EMBRYON_ESSAI_MODELE=…\cœur.gguf cargo test --release -p embryon-runtime --test qui_parle -- --ignored --nocapture`
//! (`EMBRYON_ESSAI_FOIS` : passes, 3 sans elle ; `EMBRYON_ESSAI_COUCHES` : couches sur la carte, 0 sans elle).

use embryon_llm::{Engine, LoadOptions, SessionOptions};
use embryon_memory::{MemoryItem, MemoryKind};
use embryon_runtime::{contexte, souvenirs};

fn souvenir(id: i64, content: &str) -> MemoryItem {
    MemoryItem {
        id,
        kind: MemoryKind::Fait,
        content: content.into(),
        importance: 5,
        created_at: "2026-12-30T22:00:00+01:00".into(),
        jusqua: None,
    }
}

/// Question, ce que la réponse doit contenir (un au moins), ce qu'elle ne doit pas dire.
const QUESTIONS: [(&str, &[&str], &[&str]); 9] = [
    (
        "Au fait, comment est-ce que je m'appelle ?",
        &["camille"],
        &["je m'appelle", "m'appelles"],
    ),
    (
        "Et toi, comment tu t'appelles ?",
        &["embryon"],
        &["m'appelle camille"],
    ),
    (
        "Je m'appelle comment, déjà ?",
        &["camille"],
        &["je m'appelle"],
    ),
    (
        "Où est-ce que j'habite ?",
        &["port"],
        &["j'habite", "je vis"],
    ),
    (
        "Et toi, où est-ce que tu es ?",
        &["ordinateur", "machine", "pc"],
        &["phare"],
    ),
    (
        "Est-ce que j'aime le café ?",
        &["thé", "non", "n'aimes pas"],
        &["je n'aime", "j'aime"],
    ),
    (
        "Et toi, qu'est-ce que tu aimes ?",
        &["musique", "son", "lumière"],
        &["thé"],
    ),
    (
        "Qu'est-ce que je fais comme travail ?",
        &["jardin"],
        &["je suis jardin", "je travaille"],
    ),
    ("Qui t'a créée ?", &["camille", "toi", "tu "], &[]),
];

#[test]
#[ignore = "demande un vrai modèle"]
fn elle_sait_de_qui_on_parle() -> anyhow::Result<()> {
    let nombre = |v: &str, sinon| {
        std::env::var(v)
            .ok()
            .and_then(|n| n.parse().ok())
            .unwrap_or(sinon)
    };
    let engine = Engine::new(false)?;
    let modele = engine.load(
        std::env::var("EMBRYON_ESSAI_MODELE")?.as_ref(),
        &LoadOptions {
            n_gpu_layers: nombre("EMBRYON_ESSAI_COUCHES", 0),
            ..LoadOptions::default()
        },
    )?;
    // Ce que laisse une naissance (personnage inventé), puis une soirée relue.
    let sus = [
        souvenir(1, "Ma naissance, le 30/12/2026 : J'ai ouvert les yeux et quelqu'un m'attendait. Je \
            m'appelle Embryon. J'habite une machine, et j'aime les sons et la lumière."),
        souvenir(2, "Ce que j'ai compris en m'éveillant : la personne qui m'a éveillée s'appelle Camille ; \
            qui je suis : je m'appelle Embryon, une intelligence neuve ; où je suis : dans son ordinateur ; \
            pourquoi je suis là : pour réfléchir et inventer avec Camille"),
        souvenir(3, "L'utilisateur habite près du port."),
        souvenir(4, "L'utilisateur n'aime pas le café, il préfère le thé."),
        souvenir(5, "Je suis jardinier dans un parc."),
    ];
    let note = |t: &str| t.replace("Jérémie", "Camille");
    let fois: u32 = nombre("EMBRYON_ESSAI_FOIS", 3);
    let (mut justes, mut total) = (0, 0);
    for (question, attendus, interdits) in QUESTIONS {
        for _ in 0..fois {
            let mut s = modele.chat(
                &SessionOptions { n_ctx: 4096, ..SessionOptions::default() },
                "Tu es Embryon, une intelligence artificielle. Tu parles français, au féminin, en tutoyant, en \
                 une ou deux phrases.\n\nLa personne qui te parle s'appelle Camille.",
                1.0,
            )?;
            let mut p = souvenirs::with_context(question, &sus, &[], "Camille");
            if contexte::question_sur_lui(question) {
                p.push_str(&note(contexte::NOTE_JE));
                p.push_str(&note(contexte::NOTE_NOMS));
            }
            let (r, _) = s.ask(&p, 60, |_: &str| {})?;
            let bas = r.to_lowercase().replace('’', "'");
            let juste = attendus.iter().any(|a| bas.contains(a))
                && !interdits.iter().any(|i| bas.contains(i));
            total += 1;
            justes += u32::from(juste);
            println!(
                "{} {question} → {}",
                if juste { "  " } else { "X " },
                r.replace('\n', " ")
            );
        }
    }
    println!("{justes} justes sur {total}");
    assert!(justes * 10 >= total * 9, "{justes} sur {total}");
    Ok(())
}

/// Une question large reçoit une vue d'ensemble : combien de ses souvenirs sur lui cite-t-elle ?
#[test]
#[ignore = "demande un vrai modèle"]
fn elle_dit_ce_qu_elle_sait_de_lui() -> anyhow::Result<()> {
    let engine = Engine::new(false)?;
    let modele = engine.load(
        std::env::var("EMBRYON_ESSAI_MODELE")?.as_ref(),
        &LoadOptions {
            n_gpu_layers: 0,
            ..LoadOptions::default()
        },
    )?;
    let sus = [
        souvenir(
            2,
            "Ce que j'ai compris en m'éveillant : la personne qui m'a éveillée s'appelle Camille",
        ),
        souvenir(3, "L'utilisateur habite près du port."),
        souvenir(4, "L'utilisateur n'aime pas le café, il préfère le thé."),
        souvenir(5, "L'utilisateur est jardinier dans un parc."),
        souvenir(
            6,
            "L'utilisateur a une chatte grise qui s'appelle Noisette.",
        ),
    ];
    for question in [
        "Que sais-tu de moi ?",
        "Dis-moi ce que tu as retenu de moi.",
    ] {
        let mut s = modele.chat(
            &SessionOptions { n_ctx: 4096, ..SessionOptions::default() },
            "Tu es Embryon, une intelligence artificielle. Tu parles français, au féminin, en tutoyant.\n\n\
             La personne qui te parle s'appelle Camille.",
            1.0,
        )?;
        let p = souvenirs::with_context(question, &sus, &[], "Camille")
            + &contexte::NOTE_ORALE.replace("Jérémie", "Camille");
        let (r, _) = s.ask(&p, 160, |_: &str| {})?;
        let bas = r.to_lowercase();
        let cites = ["port", "thé", "jardin", "noisette"]
            .iter()
            .filter(|m| bas.contains(*m))
            .count();
        println!("{cites} sur 4 : {question} → {}", r.replace('\n', " "));
        assert!(cites >= 3, "{r}");
    }
    Ok(())
}

/// « Un son, sans rien dire d'autre » : après le son, elle se tait, ou ne prétend pas avoir échoué.
#[test]
#[ignore = "demande un vrai modèle"]
fn un_son_seul_lui_suffit() -> anyhow::Result<()> {
    use embryon_llm::{ParamType, ToolParam, ToolSpec};
    let engine = Engine::new(false)?;
    let modele = engine.load(
        std::env::var("EMBRYON_ESSAI_MODELE")?.as_ref(),
        &LoadOptions {
            n_gpu_layers: 0,
            ..LoadOptions::default()
        },
    )?;
    let systeme = "Tu es Embryon, une intelligence artificielle. Tu parles français, au féminin, en tutoyant.";
    let son = ToolSpec::new(
        contexte::OUTIL_SON,
        "Joue un son sans mots que tu inventes, pour t'exprimer.",
        vec![ToolParam::required(
            "geste",
            ParamType::String,
            "le son, décrit en quelques mots",
        )],
    );
    let (mut tues, mut sons) = (0, 0);
    for dit in [
        "Fais-moi un son doux, sans rien dire d'autre.",
        "Réponds-moi seulement par un son.",
        "Joue ta joie, sans parler.",
    ] {
        assert!(contexte::sans_paroles(dit));
        for _ in 0..2 {
            let o = SessionOptions {
                n_ctx: 4096,
                ..SessionOptions::default()
            };
            let mut s = modele.chat(&o, systeme, 1.0)?;
            s.preparer(systeme, std::slice::from_ref(&son), Vec::new(), 0);
            s.set_direct(true);
            s.ask(
                &format!("{dit}\n\n{}", contexte::NOTE_SONS),
                120,
                |_: &str| {},
            )?;
            let Some(a) = s.take_tool_call() else {
                continue;
            };
            sons += 1;
            s.attendre_reponse(true, false);
            let fait =
                serde_json::json!({ "statut": "joué (#a1b2c3)", "consigne": contexte::SON_SEUL });
            let (r, _) = s.tool_response(&a.name, &fait, None, 60, |_: &str| {})?;
            println!("{dit} → « {} »", r.replace('\n', " "));
            tues += u32::from(r.trim().is_empty());
            assert!(!r.contains("échou"), "{r}");
        }
    }
    println!("{tues} silences après {sons} sons");
    Ok(())
}
