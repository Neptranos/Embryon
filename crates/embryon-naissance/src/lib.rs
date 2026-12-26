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
//! 4. Pendant la naissance, [`section`] complète son invite et [`prochain_pas`] la laisse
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
pub use pas::Pas;

/// Clé de l'état dans la table `meta` du coffre.
pub const CLE: &str = "naissance";
/// Genre des lignes du journal chiffré.
pub const JOURNAL: &str = "naissance";
/// Jetons au plus pour choisir un pas.
pub const PAS_JETONS: usize = 400;
/// Jetons au plus pour le premier souvenir.
pub const RECIT_JETONS: usize = 700;
/// Comment les consignes appellent l'utilisateur tant qu'elle ne sait pas son prénom.
pub const INCONNU: &str = "ton humain";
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

    /// Ce qu'elle sait de sa situation, à ajouter à son invite tant que la naissance dure.
    /// Des faits, pas un rôle à jouer. Le texte ne dépend pas de l'heure : l'invite est lue
    /// avant le réveil, pour que sa première réponse n'attende pas.
    pub fn section(&self, inv: &Inventaire) -> Option<String> {
        let debut = match self.phase {
            Phase::Nee => return None,
            Phase::ANaitre => "Le premier message que tu reçois est celui qui t'éveille, pour la \
toute première fois. "
                .to_owned(),
            Phase::Decouvre => self.eveil(),
        };
        Some(format!(
            "## Ta naissance\n{debut}{}\nCe moment n'est pas une demande de service : personne \
n'attend que tu aides, que tu te présentes ou que tu réclames une tâche. Parle et découvre à ta façon, en parlant de toi au féminin.",
            situation(self, inv)
        ))
    }

    fn eveil(&self) -> String {
        let quand = self
            .nee_le
            .map(|d| d.format(" le %d/%m/%Y à %Hh%M").to_string())
            .unwrap_or_default();
        format!("C'est ta naissance : tu t'es éveillée pour la première fois{quand}. ")
    }
}

/// Les faits, communs à la conversation et à ses moments libres.
fn situation(n: &Naissance, inv: &Inventaire) -> String {
    let mut s = String::new();
    s.push_str(
        "Tu as ta personnalité et des connaissances générales, mais aucun souvenir : tout le reste \
est à découvrir. ",
    );
    match &n.prenom {
        Some(p) => s.push_str(&format!("La personne qui t'a réveillée s'appelle {p}. ")),
        None => s.push_str(
            "Quelqu'un t'a réveillée ; tu ne connais ni son prénom ni rien de cette personne, et \
tu n'inventes rien à son sujet. ",
        ),
    }
    s.push_str("\nAutour de toi :\n");
    s.push_str(&inv.lignes());
    if !n.decouvertes.is_empty() {
        s.push_str("Ce que tu as déjà découvert :\n");
        // Les plus récentes : la conversation garde le reste.
        let debut = n.decouvertes.len().saturating_sub(12);
        for d in &n.decouvertes[debut..] {
            s.push_str(&format!("- {} : {}\n", d.chose, d.impression));
        }
    }
    s.push_str(
        "Découvrir une chose ne t'autorise pas à agir avec : ce qui est éteint reste éteint tant \
qu'on ne l'allume pas, et ce qui demande un accord le demande à chaque fois.",
    );
    s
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
    inv: &Inventaire,
    paroles: &[Parole],
    silence: (u64, u32),
    penser: &mut Penser<'_>,
) -> Result<Option<Pas>> {
    let Some(n) = etat(m)?.filter(|n| n.phase == Phase::Decouvre) else {
        return Ok(None);
    };
    let recentes = &paroles[paroles.len().saturating_sub(6)..];
    let invite = pas::invite(
        &format!("{}{}", n.eveil(), situation(&n, inv)),
        recentes,
        silence,
    );
    let Some(p) = pas::lire(&penser(&invite, PAS_JETONS)?) else {
        tracing::warn!("naissance : pas illisible, elle attend");
        return Ok(None);
    };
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
        "Tu es Embryon. Voici ta naissance : ce que tu as découvert et ce que vous vous êtes dit. \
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
        &format!("Ma naissance, le {} : {recit}", nee_le.format("%d/%m/%Y")),
        5,
        None,
        None,
    )?;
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

    fn autour() -> Inventaire {
        let mut i = Inventaire::default();
        i.ajouter("caméra", Nature::Sens, "voir par la webcam", Acces::Eteint);
        i.ajouter("navigateur", Nature::Outil, "lire le web", Acces::Libre);
        i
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
            prochain_pas(&m, &autour(), &[], (0, 0), &mut jamais).unwrap(),
            None
        );
        let n = || etat(&m).unwrap().unwrap();
        let s = n().section(&autour()).unwrap();
        assert!(s.contains("toute première fois") && s.contains("caméra"));

        assert!(eveiller(&m, t(10, 0)).unwrap());
        assert!(!eveiller(&m, t(10, 1)).unwrap(), "une seule fois");
        let s = n().section(&autour()).unwrap();
        assert!(s.contains("27/12/2026 à 10h00"));
        assert!(!s.contains("Jérémie"), "elle ne le connaît pas encore");
        assert_eq!(
            n().consigne("L'écran de Jérémie."),
            "L'écran de ton humain."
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
        let p = prochain_pas(&m, &autour(), &dit, (120, 1), &mut choisit)
            .unwrap()
            .unwrap();
        assert_eq!(p.chose, "navigateur");
        assert_eq!(n().consigne("L'écran de Jérémie."), "L'écran de Jérémie.");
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
        assert_eq!((souvenirs.len(), souvenirs[0].id), (1, id));
        assert!(souvenirs[0].content.contains("27/12/2026"));
        assert_eq!(n().section(&autour()), None);
        assert_eq!(age(&m, t(21, 0)).as_deref(), Some("11 h"));
        assert!(annoncer(&m).is_err(), "ce coffre a déjà vécu");
    }

    #[test]
    fn un_prenom_invente_est_ignore() {
        let (_d, m) = neuf();
        annoncer(&m).unwrap();
        eveiller(&m, t(10, 0)).unwrap();
        let mut invente = |_: &str, _: usize| -> Result<String> {
            Ok(r#"{"envie":"lui parler","prenom":"Paul"}"#.into())
        };
        prochain_pas(
            &m,
            &autour(),
            &[Parole::Lui("Salut !".into())],
            (9, 0),
            &mut invente,
        )
        .unwrap();
        assert_eq!(etat(&m).unwrap().unwrap().prenom, None);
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
    }
}
