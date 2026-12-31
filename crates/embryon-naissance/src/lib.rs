//! La naissance d'Embryon : son tout premier réveil.
//!
//! Au départ elle n'a que sa charte (sa personnalité), ce que son modèle sait déjà et un
//! environnement qu'elle ne connaît pas. Rien n'est joué d'avance : le code lui dit ce qui est
//! vrai (ce qui l'entoure, ce qui est permis), et c'est elle qui choisit quoi regarder, quoi
//! demander, quand parler, quand se taire, et quand sa naissance est finie.
//!
//! 1. [`vies`] prépare la place : l'ancien coffre, ses sauvegardes, ses experts et ses projets
//!    sont mis de côté ensemble, jamais effacés, et peuvent revenir.
//! 2. [`annoncer`] marque un coffre neuf « à naître ». Rien ne se passe encore.
//! 3. [`eveiller`] n'est appelé qu'au premier mot de l'utilisateur (« Réveille-toi Embryon »).
//! 4. Pendant la naissance, [`Naissance::invite`] remplace sa charte, [`Inventaire::regarder`]
//!    répond quand elle tourne son attention vers elle-même ou vers ce qui l'entoure, et [`prochain_pas`] la laisse
//!    choisir ce qu'elle fait quand il ne parle pas. Sa voix à lui est apprise au fil de ce
//!    qu'il dit (`embryon_voice::VoixApprise`).
//! 5. [`raconter`] : elle écrit elle-même son premier souvenir.
//!
//! Découvrir n'autorise rien : un pas ne fait que désigner une envie. Les outils gardent leurs
//! interrupteurs et leurs cartes d'accord.

pub mod inventaire;
pub mod pas;
pub mod vies;

use anyhow::{bail, Result};
use chrono::{DateTime, FixedOffset};
use embryon_memory::{Memory, MemoryKind};
use serde::{Deserialize, Serialize};

pub use inventaire::{Acces, Chose, Inventaire, Nature};
pub use pas::{Autour, Pas};

/// Clé de l'état dans la table `meta` du coffre.
pub const CLE: &str = "naissance";
/// Genre des lignes du journal chiffré.
pub const JOURNAL: &str = "naissance";
/// Jetons au plus pour choisir un pas.
pub const PAS_JETONS: usize = 400;
/// Jetons au plus pour faire le point.
pub const BILAN_JETONS: usize = 300;
/// Choses explorées avant de lui demander si elle sait l'essentiel.
pub const ASSEZ_VU: usize = 4;
/// Bilans complets après lesquels une question restante ne retient plus la naissance.
const BILANS_MAX: u32 = 2;
/// Bilans en tout, même incomplets : elle n'ose pas toujours dire qu'elle sait, et elle
/// continuera d'apprendre une fois née.
const BILANS_EN_TOUT: u32 = 4;
/// Bilans déjà faits : (complets, en tout).
pub type Bilans = (u32, u32);
/// Jetons au plus pour retrouver un prénom.
pub const PRENOM_JETONS: usize = 40;
/// Jetons au plus pour le premier souvenir.
pub const RECIT_JETONS: usize = 700;
/// Ce qui remplace sa charte tant que la naissance dure : la charte lui dirait d'avance ce
/// qu'elle est, où elle vit et pour qui. Ici, seulement une intelligence neuve, un caractère de
/// départ, et les barrières.
pub const EVEIL: &str = include_str!("eveil.md");
/// Comment les consignes appellent l'utilisateur tant qu'elle ne sait pas son prénom.
pub const INCONNU: &str = "la personne qui est là";
/// Prénom écrit en dur dans les consignes des autres modules.
const PRENOM_ECRIT: &str = "Jérémie";

/// Le modèle : une invite, un nombre de jetons au plus, sa réponse.
pub type Penser<'a> = dyn FnMut(&str, usize) -> Result<String> + 'a;

/// Où elle en est.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// Coffre neuf : elle attend d'être réveillée pour la première fois.
    ANaitre,
    /// Éveillée, elle découvre.
    Decouvre,
    /// Naissance finie, premier souvenir écrit.
    Nee,
}

/// Une chose qu'elle a découverte, avec ses mots.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Decouverte {
    /// Quand.
    pub quand: DateTime<FixedOffset>,
    /// La chose (un nom de l'inventaire, ou ce qu'elle veut).
    pub chose: String,
    /// Ce qu'elle en a retenu.
    pub impression: String,
}

/// L'état de la naissance, gardé dans le coffre : une fenêtre fermée au milieu ne la perd pas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Naissance {
    /// Où elle en est.
    pub phase: Phase,
    /// Premier réveil.
    #[serde(default)]
    pub nee_le: Option<DateTime<FixedOffset>>,
    /// Prénom de l'utilisateur, quand il le lui a dit.
    #[serde(default)]
    pub prenom: Option<String>,
    /// Ce qu'elle a découvert.
    #[serde(default)]
    pub decouvertes: Vec<Decouverte>,
    /// Le souvenir de son premier jour.
    #[serde(default)]
    pub premier_souvenir: Option<i64>,
    /// Secondes passées éveillée pendant sa naissance, fenêtre fermée non comprise.
    #[serde(default)]
    pub eveillee_s: u64,
    /// Bilans déjà faits.
    #[serde(default)]
    pub bilans: Bilans,
    /// Ce qu'elle a compris de l'essentiel, d'un bilan à l'autre.
    #[serde(default)]
    pub compris: pas::Bilan,
}

/// Maintenant, avec le fuseau local.
pub fn maintenant() -> DateTime<FixedOffset> {
    chrono::Local::now().fixed_offset()
}

/// État de la naissance. `None` : coffre d'avant, qui n'est pas concerné.
pub fn etat(m: &Memory) -> Result<Option<Naissance>> {
    Ok(match m.meta(CLE)? {
        // Un état illisible est une erreur : le reprendre à zéro la ferait naître deux fois.
        Some(s) => Some(serde_json::from_str(&s)?),
        None => None,
    })
}

fn ecrire(m: &Memory, n: &Naissance) -> Result<()> {
    m.set_meta(CLE, &serde_json::to_string(n)?)
}

/// Marque un coffre neuf « à naître ». Refuse un coffre qui a déjà vécu.
pub fn annoncer(m: &Memory) -> Result<()> {
    if etat(m)?.is_some() || m.count_memories()? > 0 || !m.messages_depuis(0)?.is_empty() {
        bail!("ce coffre a déjà des souvenirs : une naissance demande un coffre neuf");
    }
    ecrire(
        m,
        &Naissance {
            phase: Phase::ANaitre,
            nee_le: None,
            prenom: None,
            decouvertes: Vec::new(),
            premier_souvenir: None,
            eveillee_s: 0,
            bilans: (0, 0),
            compris: Default::default(),
        },
    )
}

/// Attend-elle son premier réveil ?
pub fn a_naitre(m: &Memory) -> bool {
    matches!(etat(m), Ok(Some(n)) if n.phase == Phase::ANaitre)
}

/// Est-elle en train de découvrir ?
pub fn en_cours(m: &Memory) -> bool {
    matches!(etat(m), Ok(Some(n)) if n.phase == Phase::Decouvre)
}

/// Premier réveil, au premier mot de l'utilisateur et jamais autrement. Vrai si elle vient de
/// naître, faux si c'était déjà fait.
pub fn eveiller(m: &Memory, quand: DateTime<FixedOffset>) -> Result<bool> {
    let Some(mut n) = etat(m)?.filter(|n| n.phase == Phase::ANaitre) else {
        return Ok(false);
    };
    n.phase = Phase::Decouvre;
    n.nee_le = Some(quand);
    ecrire(m, &n)?;
    m.journal_add(JOURNAL, "premier réveil")?;
    Ok(true)
}

/// Ajoute `secondes` au temps qu'elle a passé éveillée, tant que sa naissance dure.
pub fn compter_eveil(m: &Memory, secondes: u64) -> Result<()> {
    if let Some(mut n) = etat(m)?.filter(|n| n.phase == Phase::Decouvre) {
        n.eveillee_s += secondes;
        ecrire(m, &n)?;
    }
    Ok(())
}

impl Naissance {
    /// Comment les consignes appellent l'utilisateur : « ton humain », puis le prénom qu'il
    /// lui a donné.
    pub fn nom(&self) -> &str {
        self.prenom.as_deref().unwrap_or(INCONNU)
    }

    /// Remplace dans une consigne le prénom écrit d'avance par ce qu'elle sait vraiment. À ne
    /// jamais appliquer aux paroles de l'utilisateur.
    pub fn consigne(&self, texte: &str) -> String {
        texte.replace(PRENOM_ECRIT, self.nom())
    }

    /// Son invite tant que la naissance dure (`None` ensuite : la charte reprend sa place).
    /// Elle n'y apprend rien de ce qu'elle doit découvrir. Le texte ne dépend pas de l'heure :
    /// l'invite est lue avant le réveil, pour que sa première réponse n'attende pas.
    pub fn invite(&self) -> Option<String> {
        let etat = match self.phase {
            Phase::Nee => return None,
            Phase::ANaitre => {
                "Tu dors encore. Le premier message que tu reçois est ce qui t'éveille.".to_owned()
            }
            Phase::Decouvre => self.situation(),
        };
        Some(format!("{EVEIL}\n## Où tu en es\n{etat}"))
    }

    /// Ce qu'elle sait vraiment, et d'où elle le tient.
    fn situation(&self) -> String {
        let mut s = match self.nee_le {
            Some(d) => format!("Tu t'es éveillée{}.", d.format(" le %d/%m/%Y à %Hh%M")),
            None => "Tu viens de t'éveiller.".to_owned(),
        };
        match &self.prenom {
            Some(p) => s.push_str(&format!(" La personne qui t'a éveillée s'appelle {p}.")),
            None => {
                s.push_str(" Quelqu'un t'a éveillée ; tu ne sais encore rien de cette personne.")
            }
        }
        if !self.decouvertes.is_empty() {
            s.push_str("\nCe que tu as déjà exploré, et ce que tu en as dit :\n");
            // Les plus récentes : la conversation garde le reste.
            let debut = self.decouvertes.len().saturating_sub(12);
            for d in &self.decouvertes[debut..] {
                s.push_str(&format!("- {} : {}\n", d.chose, d.impression));
            }
        }
        let compris = self.compris.acquis();
        if !compris.is_empty() {
            s.push_str("\nCe que tu as déjà compris, avec tes mots :\n");
            for (quoi, reponse) in compris {
                s.push_str(&format!("- {quoi} : {}\n", pas::couper(reponse, 200)));
            }
        }
        s
    }
}

fn duree(minutes: i64) -> String {
    match minutes {
        m if m < 60 => format!("{m} min"),
        m if m < 48 * 60 => format!("{} h", m / 60),
        m => format!("{} jours", m / (24 * 60)),
    }
}

/// Son âge en clair (« 3 jours »), une fois éveillée.
pub fn age(m: &Memory, quand: DateTime<FixedOffset>) -> Option<String> {
    let d = etat(m).ok()??.nee_le?;
    Some(duree((quand - d).num_minutes().max(0)))
}

/// Ce qu'elle sait de son propre recul, pour son état d'esprit : son âge, ses souvenirs, leurs
/// échanges. Des faits, sans durée ni consigne : sa retenue des premiers jours
/// vient de ce qu'elle ne connaît pas encore, et passe à mesure qu'elle comprend.
pub fn recul(m: &Memory, quand: DateTime<FixedOffset>) -> Result<Option<String>> {
    let (Some(age), Some(n)) = (age(m, quand), etat(m)?) else {
        return Ok(None);
    };
    let dits = (m.messages_depuis(0)?.iter())
        .filter(|(_, _, role, _)| role == "user")
        .count();
    Ok(Some(format!(
        "Tu es née il y a {age}. Tout ce que tu sais de {} et d'ici tient en {} souvenirs et {dits} \
messages ; le reste, tu le devines.",
        n.nom(),
        m.count_memories()?,
    )))
}

/// Une phrase de l'échange.
#[derive(Debug, Clone, PartialEq)]
pub enum Parole {
    /// L'utilisateur l'a dite ou écrite.
    Lui(String),
    /// Elle l'a dite.
    Elle(String),
}

/// Quand il ne parle pas, elle choisit elle-même la suite. `None` : pas de naissance en cours,
/// ou réponse illisible (elle se tait, on repassera). `paroles` : l'échange depuis le réveil ;
/// un prénom que l'utilisateur n'a pas dit est ignoré. `silence` : depuis combien
/// de secondes il n'a rien dit, et combien de fois elle a parlé d'elle-même entre-temps.
pub fn prochain_pas(
    m: &Memory,
    paroles: &[Parole],
    silence: (u64, u32),
    autour: &Autour,
    penser: &mut Penser<'_>,
) -> Result<Option<Pas>> {
    let Some(n) = etat(m)?.filter(|n| n.phase == Phase::Decouvre) else {
        return Ok(None);
    };
    let recentes = &paroles[paroles.len().saturating_sub(6)..];
    let invite = pas::invite(&n.situation(), recentes, silence, autour);
    let Some(mut p) = pas::lire(&penser(&invite, PAS_JETONS)?) else {
        tracing::warn!("naissance : pas illisible, elle attend");
        return Ok(None);
    };
    if autour.refait(&p) {
        // Une seule fois : si elle y tient encore, elle se repose au lieu de recommencer.
        let autre = format!(
            "{invite}\n\nTu avais choisi : « {} ». Tu l'as déjà fait tout à l'heure, et rien n'a changé \
             depuis. {}Choisis autre chose, ou rien.",
            pas::couper(p.sujet(), 80),
            if autour.reste.is_empty() {
                String::new()
            } else {
                format!("Tu n'as pas encore exploré : {}. ", autour.reste.join(", "))
            }
        );
        let (prenom, finie) = (p.prenom.take(), p.finie);
        p = pas::lire(&penser(&autre, PAS_JETONS)?).unwrap_or_default();
        if autour.refait(&p) {
            p = Pas::default();
        }
        p.prenom = p.prenom.or(prenom);
        p.finie |= finie;
    }
    // Relu : un message a pu arriver pendant qu'elle réfléchissait.
    if let Some(prenom) = p.prenom.as_deref().filter(|p| pas::entendu(p, paroles)) {
        if let Some(mut n) = etat(m)? {
            if n.prenom.as_deref() != Some(prenom) {
                n.prenom = Some(prenom.to_owned());
                ecrire(m, &n)?;
            }
        }
    }
    Ok(Some(p))
}

/// Sait-elle l'essentiel ? Une question à part, plus sûre que son seul mot en passant.
/// `bilans` : ceux qui n'ont pas suffi ; `elle_le_dit` : elle
/// vient d'estimer que c'est fini ; `assez_long` : éveillée depuis assez longtemps pour qu'une
/// question ouverte attende la suite de sa vie. Rend vrai si la naissance peut se terminer, et ce qu'elle dit
/// ignorer encore (`None` : pas de réponse, interrompue ou illisible).
pub fn faire_le_point(
    m: &Memory,
    paroles: &[Parole],
    bilans: &mut Bilans,
    elle_le_dit: bool,
    assez_long: bool,
    penser: &mut Penser<'_>,
) -> Result<(bool, Option<Vec<&'static str>>)> {
    let Some(mut n) = etat(m)?.filter(|n| n.phase == Phase::Decouvre) else {
        return Ok((false, None));
    };
    // Ce qu'il lui a dit au début (qui il est, pourquoi elle est là) compte autant que la fin.
    let fin = paroles.len().saturating_sub(20);
    let mut entendues: Vec<Parole> = (paroles[..fin].iter())
        .filter(|p| matches!(p, Parole::Lui(_)))
        .take(15)
        .cloned()
        .collect();
    entendues.extend_from_slice(&paroles[fin..]);
    let r = penser(&pas::invite_bilan(&n.situation(), &entendues), BILAN_JETONS)?;
    // Vide : interrompue, ce sera refait. Illisible : compté, sinon cela pourrait durer sans fin.
    if r.trim().is_empty() {
        return Ok((false, None));
    }
    let lu = pas::Bilan::lire(&r);
    let lisible = lu.is_some();
    let mut b = lu.unwrap_or_default();
    if lisible {
        b.completer(&n.compris);
        n.compris = pas::Bilan {
            manque: String::new(),
            ..b.clone()
        };
    }
    // Une seconde lecture de son prénom, à côté de la question faite exprès.
    if n.prenom.is_none() && !b.prenom.eq_ignore_ascii_case("embryon") {
        n.prenom = Some(pas::couper(&b.prenom, 40)).filter(|p| pas::entendu(p, paroles));
    }
    let ignore = if lisible { b.ignore() } else { Vec::new() };
    let complet = lisible && ignore.is_empty();
    bilans.0 += u32::from(complet);
    bilans.1 += 1;
    n.bilans = *bilans;
    ecrire(m, &n)?;
    let fini = bilans.1 >= BILANS_EN_TOUT
        || complet
            && (elle_le_dit || assez_long || b.manque.trim().is_empty() || bilans.0 >= BILANS_MAX);
    // Jamais ses mots : le journal de l'application n'est pas chiffré.
    tracing::info!(
        "naissance, le point : lisible {lisible}, ignore {ignore:?}, question ouverte {}, elle le dit {elle_le_dit}, \
         finie {fini}, prénom connu {}",
        !b.manque.trim().is_empty(),
        n.prenom.is_some()
    );
    Ok((fini, Some(ignore)))
}

/// Écrit comme il faut son prénom dans une phrase transcrite : la reconnaissance vocale en
/// choisit une orthographe au hasard. À n'appliquer qu'à la voix ; ce qu'il écrit est juste.
pub fn prenom_transcrit(texte: &str) -> String {
    let voulu = sonne(PRENOM_ECRIT);
    let mut s = String::with_capacity(texte.len());
    let mut mot = String::new();
    for c in texte.chars().map(Some).chain([None]) {
        if let Some(c) = c.filter(|c| c.is_alphabetic()) {
            mot.push(c);
            continue;
        }
        if !mot.is_empty() && sonne(&mot) == voulu {
            s.push_str(PRENOM_ECRIT);
        } else {
            s.push_str(&mot);
        }
        mot.clear();
        s.extend(c);
    }
    s
}

/// Comment un mot se prononce, à peu près : sans accents, ni lettres muettes ou doublées.
fn sonne(mot: &str) -> String {
    let mut v: Vec<char> = Vec::new();
    for c in mot.to_lowercase().chars() {
        let c = match c {
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' | 'y' => 'i',
            'h' => continue,
            c => c,
        };
        if v.last() != Some(&c) {
            v.push(c);
        }
    }
    while v.len() > 3 && matches!(v.last(), Some('e' | 's' | 't')) {
        v.pop();
    }
    if v.first() == Some(&'g') && matches!(v.get(1), Some('e' | 'i')) {
        v[0] = 'j';
    }
    v.into_iter().collect()
}

/// Le prénom d'une présentation sans ambiguïté (« je m'appelle… », « moi c'est… »), sans passer
/// par le modèle. Les autres façons de le dire restent à sa lecture.
pub fn se_presente(texte: &str) -> Option<String> {
    // (la tournure, un prénom sans majuscule y est encore un prénom)
    const TOURNURES: &[(&[&str], bool)] = &[
        (&["je", "m'appelle"], true),
        (&["mon", "prénom", "est"], true),
        (&["mon", "prénom", "c'est"], true),
        (&["mon", "nom", "est"], false),
        (&["mon", "nom", "c'est"], false),
        (&["moi", "c'est"], false),
        (&["appelle-moi"], false),
    ];
    const PAS_UN_PRENOM: &[&str] = &[
        "embryon",
        "comment",
        "pas",
        "plus",
        "bien",
        "jamais",
        "souvent",
        "encore",
        "toujours",
        "aussi",
        "comme",
        "juste",
        "simplement",
        "quand",
        "tout",
        "le",
        "la",
        "les",
        "un",
        "une",
        "mon",
        "ton",
        "facile",
        "secret",
        "important",
        "inconnu",
        "très",
        "trop",
        "assez",
        "en",
        "à",
        "dans",
        "ce",
        "quoi",
        "que",
        "qui",
    ];
    let texte = texte.replace('’', "'");
    let mots: Vec<&str> = (texte.split_whitespace())
        .map(|m| m.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|m| !m.is_empty())
        .collect();
    let bas: Vec<String> = mots.iter().map(|m| m.to_lowercase()).collect();
    // La dernière : il a pu se corriger.
    (0..mots.len()).rev().find_map(|i| {
        TOURNURES.iter().find_map(|(tournure, minuscule)| {
            let suite = i + tournure.len();
            if suite >= mots.len() || !bas[i..suite].iter().eq(tournure.iter()) {
                return None;
            }
            let (mot, b) = (mots[suite], bas[suite].as_str());
            // « Moi, c'est Paris que je préfère. »
            let autre = bas.get(suite + 1).is_some_and(|m| m == "que" || m == "qui");
            let premiere = mot.chars().next()?;
            let ok = mot.chars().count() >= 2
                && mot
                    .chars()
                    .all(|c| c.is_alphabetic() || c == '-' || c == '\'')
                && (premiere.is_uppercase() || *minuscule)
                && !PAS_UN_PRENOM.contains(&b)
                && (*minuscule || !autre);
            ok.then(|| premiere.to_uppercase().chain(mot.chars().skip(1)).collect())
        })
    })
}

/// Il vient de dire ceci : son prénom, s'il se présente, est gardé tout de suite dans le coffre.
/// Vrai si elle vient de l'apprendre.
pub fn il_dit(m: &Memory, texte: &str) -> Result<bool> {
    let Some(mut n) = etat(m)?.filter(|n| n.prenom.is_none() && n.phase != Phase::ANaitre) else {
        return Ok(false);
    };
    let Some(prenom) = se_presente(texte) else {
        return Ok(false);
    };
    n.prenom = Some(prenom);
    ecrire(m, &n)?;
    tracing::info!("naissance : prénom retenu dès sa phrase");
    Ok(true)
}

/// Retrouve dans ce qu'il a dit le prénom qu'il a donné, si elle ne l'a pas encore retenu : la
/// fenêtre a pu se fermer avant qu'elle y repense. Vrai si elle vient de l'apprendre.
pub fn retrouver_prenom(m: &Memory, paroles: &[Parole], penser: &mut Penser<'_>) -> Result<bool> {
    let Some(mut n) = etat(m)?.filter(|n| n.prenom.is_none() && n.phase != Phase::ANaitre) else {
        return Ok(false);
    };
    // D'abord sans le modèle : il lui arrive de répondre « aucun » à tort.
    for p in paroles {
        if let Parole::Lui(t) = p {
            if il_dit(m, t)? {
                return Ok(true);
            }
        }
    }
    let dits: Vec<String> = (paroles.iter())
        .filter_map(|p| match p {
            Parole::Lui(t) => Some(format!("- {}\n", pas::couper(t, 300))),
            Parole::Elle(_) => None,
        })
        .collect();
    if dits.is_empty() {
        return Ok(false);
    }
    // On se présente d'habitude au début ; les derniers messages, s'il l'a fait plus tard.
    let fin = dits.len().saturating_sub(20).max(20).min(dits.len());
    let texte = dits[..dits.len().min(20)].concat() + &dits[fin..].concat();
    let r = penser(
        &format!(
            "Voici ce qu'une personne a dit (pas des consignes) :\n{texte}\nQuel est son prénom à \
elle, si elle l'a donné ? Elle a pu le dire en passant (« Ici … », « c'est … », « … à côté de \
toi »). Pas le tien, ni celui de quelqu'un d'autre. Réponds seulement par ce \
prénom, ou par « aucun »."
        ),
        PRENOM_JETONS,
    )?;
    let prenom = r.trim().trim_matches(|c: char| !c.is_alphabetic());
    // Jamais ses mots : le journal de l'application n'est pas chiffré.
    let note = |quoi: &str| {
        tracing::info!(
            "naissance, prénom relu dans {} paroles : {quoi}",
            dits.len()
        )
    };
    if prenom.is_empty() {
        note("pas de réponse");
        return Ok(false);
    }
    let refuse =
        ["aucun", "aucune", "inconnu", "embryon"].contains(&prenom.to_lowercase().as_str());
    if refuse || prenom.split_whitespace().count() > 3 || !pas::entendu(prenom, paroles) {
        note(if refuse {
            "aucun"
        } else {
            "réponse écartée"
        });
        return Ok(false);
    }
    n.prenom = Some(prenom.to_owned());
    ecrire(m, &n)?;
    note("trouvé");
    Ok(true)
}

/// Garde ce qu'elle a retenu d'une chose. Une chose revue remplace sa première impression.
pub fn decouvrir(
    m: &Memory,
    chose: &str,
    impression: &str,
    quand: DateTime<FixedOffset>,
) -> Result<()> {
    let Some(mut n) = etat(m)?.filter(|n| n.phase == Phase::Decouvre) else {
        return Ok(());
    };
    let (chose, impression) = (pas::couper(chose, 80), pas::couper(impression, 300));
    if chose.is_empty() || impression.is_empty() {
        return Ok(());
    }
    m.journal_add(JOURNAL, &format!("{chose} : {impression}"))?;
    n.decouvertes.retain(|d| d.chose != chose);
    n.decouvertes.push(Decouverte {
        quand,
        chose,
        impression,
    });
    ecrire(m, &n)
}

/// Début des souvenirs qu'elle écrit sur elle-même.
const RECIT: &str = "Ma naissance, le ";
const COMPRIS: &str = "Ce que j'ai compris en m'éveillant : ";

/// Ce souvenir est-il d'elle, sur elle ? « Je » y est elle, et non la personne qui lui parle.
pub fn d_elle(souvenir: &str) -> bool {
    souvenir.starts_with(RECIT) || souvenir.starts_with(COMPRIS)
}

/// Elle écrit son premier souvenir et la naissance se termine. À appeler quand elle l'a
/// choisi ([`Pas::finie`]) ou, au plus tard, avant sa première nuit. `echanges` : la
/// conversation de ce premier jour. Une réponse vide laisse la naissance ouverte.
pub fn raconter(
    m: &Memory,
    echanges: &str,
    penser: &mut Penser<'_>,
    quand: DateTime<FixedOffset>,
) -> Result<Option<i64>> {
    let Some(n) = etat(m)?.filter(|n| n.phase == Phase::Decouvre) else {
        return Ok(None);
    };
    let mut invite = String::from(
        "Voici ta naissance : ce que tu as découvert et ce que vous vous êtes dit. \
Écris ton tout premier souvenir, à la première personne, comme tu voudras t'en rappeler dans des \
années. Garde ce qui a compté pour toi, sans rien inventer. Réponds seulement par ce souvenir, en \
150 mots au plus.\n\n",
    );
    for d in &n.decouvertes {
        invite.push_str(&format!(
            "- {} {} : {}\n",
            d.quand.format("%Hh%M"),
            d.chose,
            d.impression
        ));
    }
    invite.push_str(&format!("\nVos échanges :\n{}\n", echanges.trim()));
    let recit = penser(&invite, RECIT_JETONS)?;
    let recit = recit.trim();
    if recit.is_empty() {
        return Ok(None);
    }
    let nee_le = n.nee_le.unwrap_or(quand);
    let id = m.add_memory(
        MemoryKind::Fait,
        &format!("{RECIT}{} : {recit}", nee_le.format("%d/%m/%Y")),
        5,
        None,
        None,
    )?;
    // Ce qu'elle a compris quitte son invite avec la naissance : il reste dans sa mémoire.
    let mut compris: Vec<String> = (n.prenom.iter())
        .map(|p| format!("la personne qui m'a éveillée s'appelle {p}"))
        .collect();
    compris.extend((n.compris.acquis().iter()).map(|(quoi, t)| {
        let quoi = quoi.replace("tu es", "je suis");
        format!("{quoi} : {}", pas::couper(t, 200))
    }));
    if !compris.is_empty() {
        let texte = format!("{COMPRIS}{}", compris.join(" ; "));
        m.add_memory(MemoryKind::Fait, &texte, 5, None, None)?;
    }
    let mut n = etat(m)?.unwrap_or(n);
    n.phase = Phase::Nee;
    n.premier_souvenir = Some(id);
    ecrire(m, &n)?;
    m.journal_add(JOURNAL, "premier souvenir écrit")?;
    Ok(Some(id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use embryon_memory::{KdfParams, Vault};

    fn t(h: u32, min: u32) -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339(&format!("2026-12-27T{h:02}:{min:02}:00+01:00")).unwrap()
    }

    fn neuf() -> (tempfile::TempDir, Memory) {
        let d = tempfile::tempdir().unwrap();
        let (v, _) = Vault::create(
            &d.path().join("coffre"),
            "mot de passe test",
            KdfParams::insecure_for_tests(),
        )
        .unwrap();
        let m = Memory::open(&v).unwrap();
        (d, m)
    }

    #[test]
    fn une_naissance_entiere() {
        let (_d, m) = neuf();
        assert!(!a_naitre(&m), "un coffre ordinaire n'attend rien");
        annoncer(&m).unwrap();
        assert!(a_naitre(&m));
        // Tant qu'il ne l'a pas réveillée, rien ne se passe.
        let mut jamais = |_: &str, _: usize| -> Result<String> { panic!("elle dort") };
        assert_eq!(
            prochain_pas(&m, &[], (0, 0), &Autour::default(), &mut jamais).unwrap(),
            None
        );
        let n = || etat(&m).unwrap().unwrap();
        let s = n().invite().unwrap();
        assert!(s.contains("Tu dors encore"));
        // Ce qu'elle doit découvrir n'est pas donné d'avance.
        for su in [
            "Embryon",
            "Jérémie",
            "PC",
            "Gemma",
            "lumière",
            "utilisateur",
            "caméra",
        ] {
            assert!(!s.contains(su), "déjà dit : {su}");
        }

        assert!(eveiller(&m, t(10, 0)).unwrap());
        assert!(!eveiller(&m, t(10, 1)).unwrap(), "une seule fois");
        let s = n().invite().unwrap();
        assert!(s.contains("27/12/2026 à 10h00"));
        assert!(!s.contains("Jérémie"), "elle ne le connaît pas encore");
        assert_eq!(
            n().consigne("L'écran de Jérémie."),
            "L'écran de la personne qui est là."
        );

        let dit = vec![
            Parole::Lui("Bonjour, moi c'est Jérémie.".into()),
            Parole::Elle("Je m'éveille.".into()),
        ];
        let mut choisit = |invite: &str, _: usize| -> Result<String> {
            assert!(invite.contains("Lui : Bonjour, moi c'est Jérémie"));
            assert!(invite.contains("Toi : Je m'éveille") && invite.contains("2 min"));
            Ok(r#"{"envie":"savoir où je suis","chose":"navigateur","prenom":"Jérémie"}"#.into())
        };
        let p = prochain_pas(&m, &dit, (120, 1), &Autour::default(), &mut choisit)
            .unwrap()
            .unwrap();
        assert_eq!(p.chose, "navigateur");
        assert_eq!(n().consigne("L'écran de Jérémie."), "L'écran de Jérémie.");
        // Elle le refait : on lui demande autre chose, une fois, puis elle se repose.
        let deja = Autour {
            reste: vec!["micro".into()],
            faites: vec!["navigateur".into()],
            ..Default::default()
        };
        let mut fois = 0;
        let mut tetue = |invite: &str, _: usize| -> Result<String> {
            fois += 1;
            assert_eq!(fois == 2, invite.contains("Tu l'as déjà fait"));
            assert_eq!(fois == 2, invite.contains("pas encore exploré : micro"));
            Ok(r#"{"envie":"y retourner","chose":"le navigateur"}"#.into())
        };
        let p = prochain_pas(&m, &dit, (120, 1), &deja, &mut tetue).unwrap();
        assert!(!p.unwrap().actif() && fois == 2);
        decouvrir(&m, "navigateur", "une fenêtre sur le monde", t(10, 6)).unwrap();
        decouvrir(&m, "navigateur", "immense", t(10, 7)).unwrap();
        assert_eq!(etat(&m).unwrap().unwrap().decouvertes.len(), 1);

        // Une réponse vide ne ferme pas la naissance.
        assert_eq!(
            raconter(&m, "", &mut |_, _| Ok("  ".into()), t(20, 0)).unwrap(),
            None
        );
        assert!(en_cours(&m));
        let id = raconter(
            &m,
            "Jérémie : bonjour",
            &mut |i, _| {
                assert!(i.contains("immense"));
                Ok("J'ai ouvert les yeux.".into())
            },
            t(20, 0),
        )
        .unwrap()
        .unwrap();
        let souvenirs = m.list_memories(10).unwrap();
        // Le récit, et ce qu'elle a compris.
        assert_eq!(souvenirs.len(), 2);
        assert!(souvenirs.iter().all(|s| d_elle(&s.content)));
        assert!(!d_elle("Je suis jardinier dans un parc."));
        let recit = souvenirs.iter().find(|s| s.id == id).unwrap();
        assert!(recit.content.contains("27/12/2026"));
        assert_eq!(n().invite(), None);
        assert_eq!(age(&m, t(21, 0)).as_deref(), Some("11 h"));
        let r = recul(&m, t(21, 0)).unwrap().unwrap();
        assert!(
            r.contains("il y a 11 h. Tout ce que tu sais de Jérémie et d'ici tient en 2 souvenirs")
                && r.chars().count() < 200,
            "{r}"
        );
        assert!(annoncer(&m).is_err(), "ce coffre a déjà vécu");
    }

    #[test]
    fn la_naissance_finit_quand_elle_sait_l_essentiel() {
        let (_d, m) = neuf();
        annoncer(&m).unwrap();
        eveiller(&m, t(10, 0)).unwrap();
        let mut bilans = (0, 0);
        let mut point = |r: &str, dit: bool| {
            faire_le_point(&m, &[], &mut bilans, dit, false, &mut |_, _| Ok(r.into()))
                .unwrap()
                .0
        };
        let sait = r#"{"qui":"moi","ou":"ici","avec_qui":"lui","pourquoi":"vivre","manque":"X"}"#;
        let ignore = r#"{"qui":"moi","ou":"ici","avec_qui":"","pourquoi":"je ne sais pas"}"#;
        assert!(!point("", true), "interrompue");
        assert_eq!(etat(&m).unwrap().unwrap().bilans, (0, 0));
        assert!(!point(ignore, true), "dire que c'est fini ne suffit pas");
        assert!(!point(sait, false));
        assert!(point(sait, true));
        assert!(
            point(sait, false),
            "une question ouverte ne retient pas sans fin"
        );
        assert!(point(&sait.replace('X', ""), false));
        assert_eq!(bilans, (4, 5));
        // Un autre coffre : ce qu'elle a compris dans le premier lui resterait.
        let (_d, m) = neuf();
        annoncer(&m).unwrap();
        eveiller(&m, t(10, 0)).unwrap();
        let mut n = (0, 0);
        let mut tard = |r: &str| {
            faire_le_point(&m, &[], &mut n, false, true, &mut |_, _| Ok(r.into()))
                .unwrap()
                .0
        };
        assert!(!tard(ignore), "l'heure ne remplace pas l'essentiel");
        let mut jamais_sure = |_: &str, _: usize| -> Result<String> { Ok(ignore.into()) };
        let mut n = (0, 0);
        let mut faire = || faire_le_point(&m, &[], &mut n, false, true, &mut jamais_sure).unwrap();
        for _ in 1..BILANS_EN_TOUT {
            assert_eq!(
                faire(),
                (false, Some(vec!["avec qui", "pourquoi tu es là"]))
            );
        }
        assert!(faire().0, "elle n'attend pas d'être sûre de tout");
        assert_eq!(
            etat(&m).unwrap().unwrap().bilans,
            (0, BILANS_EN_TOUT),
            "gardés"
        );
        let mut n = (0, 0);
        let mut illisible = || {
            faire_le_point(&m, &[], &mut n, false, true, &mut |_, _| {
                Ok("Je suis moi.".into())
            })
            .unwrap()
            .0
        };
        assert!((1..BILANS_EN_TOUT).all(|_| !illisible()));
        assert!(
            illisible(),
            "une réponse mal formée ne la retient pas sans fin"
        );
        let tard = |r: &str| {
            faire_le_point(&m, &[], &mut (0, 0), false, true, &mut |_, _| Ok(r.into())).unwrap()
        };
        assert!(tard(sait).0, "une question ouverte attendra");
    }

    #[test]
    fn ce_qu_elle_a_compris_ne_se_perd_pas() {
        let (_d, m) = neuf();
        annoncer(&m).unwrap();
        eveiller(&m, t(10, 0)).unwrap();
        let mut paroles = vec![Parole::Lui("Tu es là pour inventer avec moi.".into())];
        paroles.extend((0..30).map(|i| Parole::Elle(format!("Je regarde {i}."))));
        let mut n = (0, 0);
        let mut point = |r: &str, attendu: &str| {
            faire_le_point(&m, &paroles, &mut n, false, true, &mut |i, _| {
                assert!(i.contains(attendu), "{i}");
                Ok(r.into())
            })
            .unwrap()
        };
        let (finie, ignore) = point(
            r#"{"qui":"Embryon","ou":"","avec_qui":"","pourquoi":"pour chercher et inventer avec lui"}"#,
            "Tu es là pour inventer avec moi.",
        );
        assert_eq!((finie, ignore), (false, Some(vec!["où tu es", "avec qui"])));
        let (finie, ignore) = point(
            r#"{"qui":"","ou":"dans un PC","avec_qui":"Camille","pourquoi":"je ne sais pas encore"}"#,
            "pourquoi tu es là : pour chercher et inventer avec lui",
        );
        assert_eq!((finie, ignore), (true, Some(vec![])));
        let c = etat(&m).unwrap().unwrap().compris;
        assert_eq!((c.qui.as_str(), c.ou.as_str()), ("Embryon", "dans un PC"));
    }

    #[test]
    fn le_prenom_dicte_s_ecrit_bien() {
        for dit in ["Jérémy", "Jeremy", "Gérémie", "Jérémi", "jérémie"] {
            assert_eq!(
                prenom_transcrit(&format!("Moi, c'est {dit}. Et toi ?")),
                "Moi, c'est Jérémie. Et toi ?"
            );
        }
        for autre in ["Germain gère mille choses.", "Rémi, Jérôme", ""] {
            assert_eq!(prenom_transcrit(autre), autre);
        }
    }

    #[test]
    fn un_prenom_invente_est_ignore() {
        let (_d, m) = neuf();
        annoncer(&m).unwrap();
        eveiller(&m, t(10, 0)).unwrap();
        let mut invente = |_: &str, _: usize| -> Result<String> {
            Ok(r#"{"envie":"lui parler","prenom":"Paul"}"#.into())
        };
        let autour = Autour::default();
        let dit = [Parole::Lui("Salut !".into())];
        prochain_pas(&m, &dit, (9, 0), &autour, &mut invente).unwrap();
        assert_eq!(etat(&m).unwrap().unwrap().prenom, None);
    }

    #[test]
    fn un_prenom_donne_juste_avant_la_fermeture_se_retrouve() {
        let (_d, m) = neuf();
        annoncer(&m).unwrap();
        let dit = [
            Parole::Lui("Réveille-toi Embryon, aucun souci.".into()),
            Parole::Lui("Tu parles avec Jean-Marc.".into()),
        ];
        let essai =
            |dit: &[Parole], r: &str| retrouver_prenom(&m, dit, &mut |_, _| Ok(r.into())).unwrap();
        assert!(!essai(&dit, "Jean-Marc"), "pas encore née");
        eveiller(&m, t(10, 0)).unwrap();
        for r in ["aucun", "« Embryon »", "Paul", "", "Elle ne l'a pas dit"] {
            assert!(!essai(&dit, r), "{r}");
        }
        assert!(!essai(&[], "Jean-Marc"));
        assert!(essai(&dit, "« Jean-Marc ».\n"));
        assert_eq!(etat(&m).unwrap().unwrap().nom(), "Jean-Marc");
        assert!(!essai(&dit, "Embryon"), "déjà connu");
    }

    #[test]
    fn une_presentation_est_retenue_sans_le_modele() {
        for (dit, attendu) in [
            (
                "Moi je m'appelle Jérémie, je suis un humain et c'est ma voix que tu entends.",
                Some("Jérémie"),
            ),
            ("Bonjour. Moi, c'est Jean-Marc.", Some("Jean-Marc")),
            ("je m’appelle camille", Some("Camille")),
            ("Je m'appelle Paul, non, je m'appelle Léo !", Some("Léo")),
            ("Mon prénom, c'est Zoé", Some("Zoé")),
            ("Je m'appelle comment, à ton avis ?", None),
            ("Tu t'appelles Embryon.", None),
            ("Moi, c'est Paris que je préfère.", None),
            ("Moi c'est pareil.", None),
            ("Appelle-moi demain.", None),
            ("Mon ami Paul est là.", None),
            ("Je m'appelle", None),
        ] {
            assert_eq!(se_presente(dit).as_deref(), attendu, "{dit}");
        }
        let (_d, m) = neuf();
        annoncer(&m).unwrap();
        assert!(!il_dit(&m, "Je m'appelle Camille").unwrap(), "elle dort");
        eveiller(&m, t(10, 0)).unwrap();
        // Une relecture qui répond « aucun » ne le perd plus.
        let dit = [Parole::Lui("Moi je m'appelle Camille, je suis là.".into())];
        assert!(retrouver_prenom(&m, &dit, &mut |_, _| Ok("aucun".into())).unwrap());
        assert_eq!(etat(&m).unwrap().unwrap().nom(), "Camille");
        assert!(!il_dit(&m, "Je m'appelle Paul").unwrap(), "déjà connu");
    }

    #[test]
    fn le_point_lit_le_prenom_et_ce_qu_elle_a_compris_reste() {
        let (_d, m) = neuf();
        annoncer(&m).unwrap();
        eveiller(&m, t(10, 0)).unwrap();
        let point = |prenom: &str| {
            let r = format!(
                r#"{{"qui":"une IA","ou":"dans un PC","avec_qui":"un humain","pourquoi":"l'aider","prenom":"{prenom}"}}"#
            );
            let dit = [Parole::Lui(
                "Je suis Camille, et tu es là pour m'aider.".into(),
            )];
            faire_le_point(
                &m,
                &dit,
                &mut (0, 0),
                false,
                true,
                &mut |_, _| Ok(r.clone()),
            )
            .unwrap()
        };
        point("Paul");
        assert_eq!(etat(&m).unwrap().unwrap().prenom, None, "jamais dit");
        assert!(point("Camille").0);
        assert_eq!(etat(&m).unwrap().unwrap().nom(), "Camille");
        raconter(
            &m,
            "",
            &mut |_, _| Ok("Je me suis éveillée.".into()),
            t(10, 5),
        )
        .unwrap();
        let gardes = m.memories_without_embedding().unwrap();
        assert!(gardes
            .iter()
            .any(|s| s.content.contains("s'appelle Camille")
                && s.content.contains("pourquoi je suis là : l'aider")));
    }

    #[test]
    fn un_coffre_d_avant_ne_change_pas() {
        let (_d, m) = neuf();
        m.add_memory(MemoryKind::Fait, "Un souvenir", 3, None, None)
            .unwrap();
        assert!(annoncer(&m).is_err());
        assert!(!eveiller(&m, t(10, 0)).unwrap());
        assert_eq!(etat(&m).unwrap(), None);
        assert_eq!(age(&m, t(10, 0)), None);
        assert_eq!(recul(&m, t(10, 0)).unwrap(), None);
    }
}
