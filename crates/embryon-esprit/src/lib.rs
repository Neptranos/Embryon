//! État d'esprit d'Embryon : un seul mécanisme pour s'adapter en temps réel, partout.
//!
//! 1. Les sources (heure, météo, humeur de Jérémie, discussion, nuit, PC…) posent chacune une
//!    ligne dans le [`Tableau`] avec [`poser_facteur`].
//! 2. Quand la carte est libre, [`mise_a_jour`] fait écrire au modèle son [`EtatEsprit`] : les
//!    facteurs qu'elle retient et pourquoi. Aucune règle figée : elle peut tout ignorer sauf la
//!    météo, ou mêler l'humeur et la discussion, ou ce qu'elle a appris la nuit.
//! 3. Les effets : [`ligne`] pour la conversation, [`fond_avatar`] pour la boule,
//!    [`initiative_permise`] et [`envies`] pour ses initiatives.
//!
//! Garde-fous : l'état d'esprit ne donne aucun droit (installer, envoyer, effacer, acheter,
//! toucher un appareil demandent toujours une carte d'accord, côté agent). Chaque état est
//! gardé avec son pourquoi dans le journal chiffré ([`pourquoi`]), et chaque initiative avec la
//! réaction de Jérémie dans le [`Carnet`] ([`noter_action`], [`noter_avis`]), compacté la nuit
//! ([`compacter`]). Tout reste dans le coffre.

pub mod carnet;
pub mod conscience;
pub mod corps;
pub mod curiosite;
pub mod etat;
pub mod facteurs;
pub mod habitudes;

use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Result;
use chrono::{DateTime, Duration, FixedOffset, Local, Timelike};
use embryon_memory::Memory;
use serde::{Deserialize, Serialize};

pub use carnet::{Avis, Carnet, Essai};
pub use curiosite::{
    lire_programme, mesurer, recherche_sure, Bornes, Materiel, Politesse, Programme, Refus,
};
pub use etat::{EtatEsprit, Fond, Retenu};
pub use facteurs::{Facteur, Tableau};

/// Clé du tableau des facteurs (table `meta` du coffre).
pub const CLE_FACTEURS: &str = "esprit_facteurs";
/// Clé de l'état d'esprit courant et de l'événement en attente.
pub const CLE_ETAT: &str = "esprit_etat";
/// Clé du carnet commun (préfixe `habitudes_` comme le carnet de l'avatar).
pub const CLE_CARNET: &str = "habitudes_esprit";
/// Programme qu'elle s'est composé pour le moment libre en cours (soir, nuit).
pub const CLE_PROGRAMME: &str = "esprit_programme";
/// Carnet de sa lumière, tenu par l'avatar (lu ici, jamais écrit).
pub const CLE_LUMIERE: &str = "habitudes_lumiere";
/// Carnet de ses gestes, tenu par l'avatar (lu ici, jamais écrit).
pub const CLE_GESTES: &str = "habitudes_gestes";
/// Noms, lieux et détails privés que les recherches ne doivent jamais contenir (liste JSON).
pub const CLE_PRIVES: &str = "esprit_prives";
/// Genre des lignes du journal.
pub const JOURNAL: &str = "esprit";
/// Jetons maximum de la ligne de contexte (≈ 4 caractères par jeton).
pub const LIGNE_JETONS: usize = 60;
/// Jetons maximum de la réponse du modèle.
pub const REPONSE_JETONS: usize = 300;
/// Délai minimal entre deux choix, même sur événement (évite de tourner en boucle).
pub const ECART_MIN: i64 = 5;

/// Ce qui écrit l'état d'esprit : le modèle de l'agent, appelé par sa boucle d'arrière-plan.
pub trait Penseur {
    /// Génère une réponse courte à `invite`. Doit s'arrêter vite si `annuler` passe à vrai.
    fn penser(&mut self, invite: &str, max_jetons: usize, annuler: &AtomicBool) -> Result<String>;
}

impl<F> Penseur for F
where
    F: FnMut(&str, usize, &AtomicBool) -> Result<String>,
{
    fn penser(&mut self, invite: &str, max_jetons: usize, annuler: &AtomicBool) -> Result<String> {
        self(invite, max_jetons, annuler)
    }
}

/// État courant gardé dans le coffre.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Courant {
    etat: Option<EtatEsprit>,
    /// Événements arrivés depuis le dernier choix.
    #[serde(default)]
    evenements: Vec<String>,
    /// Dernier essai (réussi ou non) de mise à jour.
    #[serde(default)]
    dernier_essai: Option<DateTime<FixedOffset>>,
}

/// Présence de Jérémie, telle que la fenêtre la voit.
#[derive(Debug, Clone, Copy, Default)]
pub struct Presence {
    /// Il est en train d'écrire (ou de parler).
    pub tape: bool,
    /// Minutes depuis son dernier message (`None` : pas venu aujourd'hui).
    pub depuis_message_min: Option<i64>,
    /// Embryon est en train de répondre.
    pub occupee: bool,
}

/// Maintenant, avec le fuseau local.
pub fn maintenant() -> DateTime<FixedOffset> {
    Local::now().fixed_offset()
}

fn lire_json<T: Default + for<'de> Deserialize<'de>>(m: &Memory, cle: &str) -> Result<T> {
    Ok(match m.meta(cle)? {
        Some(s) => serde_json::from_str(&s).unwrap_or_else(|e| {
            tracing::warn!("{cle} illisible, repris à zéro : {e}");
            T::default()
        }),
        None => T::default(),
    })
}

fn ecrire_json<T: Serialize>(m: &Memory, cle: &str, v: &T) -> Result<()> {
    m.set_meta(cle, &serde_json::to_string(v)?)
}

/// Clé coffre de sa conscience d'elle-même et de son environnement.
pub const META_CONSCIENCE: &str = "esprit_conscience";

/// Sa conscience (vide au départ).
pub fn conscience(m: &Memory) -> conscience::Conscience {
    m.meta(META_CONSCIENCE)
        .ok()
        .flatten()
        .and_then(|j| serde_json::from_str(&j).ok())
        .unwrap_or_default()
}

pub fn sauver_conscience(m: &Memory, c: &conscience::Conscience) -> Result<()> {
    m.set_meta(META_CONSCIENCE, &serde_json::to_string(c)?)
}

/// Ses habitudes à lui (carnet du coffre).
pub fn routines(m: &Memory) -> habitudes::Routines {
    m.meta(habitudes::META)
        .ok()
        .flatten()
        .and_then(|j| serde_json::from_str(&j).ok())
        .unwrap_or_default()
}

pub fn sauver_routines(m: &Memory, r: &habitudes::Routines) -> Result<()> {
    m.set_meta(habitudes::META, &serde_json::to_string(r)?)
}

/// L'ordinateur où elle vit : système, processeur, mémoire, et la carte si on la connaît.
pub fn ordinateur(carte: Option<&str>) -> String {
    use sysinfo::{CpuRefreshKind, System};
    let mut sys = System::new();
    sys.refresh_memory();
    sys.refresh_cpu_list(CpuRefreshKind::nothing());
    let mut v = vec![System::long_os_version().unwrap_or_else(|| std::env::consts::OS.into())];
    if let Some(c) = sys.cpus().first().filter(|c| !c.brand().trim().is_empty()) {
        v.push(format!("processeur {}", c.brand().trim()));
    }
    let go = (sys.total_memory() as f64 / (1u64 << 30) as f64).round();
    v.push(format!("{go} Go de mémoire vive"));
    if let Some(c) = carte {
        v.push(format!("carte graphique {c}"));
    }
    v.join(", ")
}

/// Ce qui l'entoure côté machine : système, mémoire, disque (une ligne chacun).
pub fn machine(dossier: &std::path::Path) -> Vec<String> {
    vec![ordinateur(None), mesurer(dossier).texte()]
}

/// Le carnet.
pub fn carnet(m: &Memory) -> Result<Carnet> {
    lire_json(m, CLE_CARNET)
}

/// Le tableau des facteurs.
pub fn tableau(m: &Memory) -> Result<Tableau> {
    lire_json(m, CLE_FACTEURS)
}

/// Pose le facteur d'une source (texte vide : la retire). `valable_min` : durée pendant
/// laquelle il reste pertinent (180 min par défaut). Si `evenement` est vrai et que le texte a
/// changé, l'état d'esprit sera revu au prochain passage, sans attendre qu'il expire.
pub fn poser_facteur(
    m: &Memory,
    source: &str,
    texte: &str,
    valable_min: Option<i64>,
    evenement: bool,
) -> Result<bool> {
    poser_facteur_a(m, source, texte, valable_min, evenement, maintenant())
}

/// [`poser_facteur`] à une date donnée.
pub fn poser_facteur_a(
    m: &Memory,
    source: &str,
    texte: &str,
    valable_min: Option<i64>,
    evenement: bool,
    quand: DateTime<FixedOffset>,
) -> Result<bool> {
    let mut t = tableau(m)?;
    t.nettoyer(quand);
    let change = t.poser(source, texte, valable_min, quand);
    ecrire_json(m, CLE_FACTEURS, &t)?;
    if change && evenement {
        signaler(m, &format!("{} a changé", facteurs::nom_de_source(source)))?;
    }
    Ok(change)
}

/// Signale un événement qui mérite de revoir l'état d'esprit (message de Jérémie, fin de la
/// séance de nuit…).
pub fn signaler(m: &Memory, evenement: &str) -> Result<()> {
    let mut c: Courant = lire_json(m, CLE_ETAT)?;
    let e = facteurs::couper(evenement, 80);
    if !e.is_empty() && !c.evenements.contains(&e) {
        c.evenements.push(e);
        if c.evenements.len() > 8 {
            c.evenements.remove(0);
        }
    }
    ecrire_json(m, CLE_ETAT, &c)
}

/// État d'esprit courant (même périmé), s'il y en a un.
pub fn etat(m: &Memory) -> Result<Option<EtatEsprit>> {
    Ok(lire_json::<Courant>(m, CLE_ETAT)?.etat)
}

/// Ligne de contexte pour la prochaine réponse (au plus [`LIGNE_JETONS`] jetons), ou `None`
/// s'il n'y a pas d'état d'esprit récent. À ajouter aux notes valables pour une seule réponse.
pub fn ligne(m: &Memory) -> Option<String> {
    ligne_a(m, maintenant())
}

/// [`ligne`] à une date donnée.
pub fn ligne_a(m: &Memory, quand: DateTime<FixedOffset>) -> Option<String> {
    let e = etat(m).ok()??;
    // Un état un peu dépassé reste son humeur du moment tant qu'aucun autre n'est choisi.
    if quand - e.quand > Duration::minutes(e.duree_min * 2) {
        return None;
    }
    let mut s = format!(
        "Ton état d'esprit (choisi par toi d'après {}) : {}",
        e.noms(),
        e.en_tete
    );
    if !e.ton.is_empty() {
        s.push_str(&format!(" Ton : {}.", e.ton.trim_end_matches('.')));
    }
    Some(facteurs::couper(&s, LIGNE_JETONS * 4))
}

/// Humeur de fond pour l'avatar (`Cerveau::humeur_de_repos(valence, énergie)`).
pub fn fond_avatar(m: &Memory) -> Option<Fond> {
    let e = etat(m).ok()??;
    (maintenant() - e.quand <= Duration::minutes(e.duree_min * 2))
        .then_some(e.fond)
        .flatten()
}

/// Envies d'initiatives de l'état d'esprit courant.
pub fn envies(m: &Memory) -> Vec<String> {
    etat(m).ok().flatten().map(|e| e.envies).unwrap_or_default()
}

/// Faut-il revoir l'état d'esprit maintenant ?
pub fn a_revoir(m: &Memory, quand: DateTime<FixedOffset>) -> Result<bool> {
    let c: Courant = lire_json(m, CLE_ETAT)?;
    if c.dernier_essai
        .is_some_and(|d| quand - d < Duration::minutes(ECART_MIN))
    {
        return Ok(false);
    }
    Ok(match &c.etat {
        None => true,
        Some(e) => !e.valable(quand) || !c.evenements.is_empty(),
    })
}

/// Invite donnée au modèle pour choisir son état d'esprit.
pub fn invite(m: &Memory, quand: DateTime<FixedOffset>) -> Result<String> {
    let mut t = tableau(m)?;
    t.nettoyer(quand);
    let c: Courant = lire_json(m, CLE_ETAT)?;
    let carnet = carnet(m)?;
    let mut s = String::from(
        "Tu es Embryon. Choisis ton état d'esprit pour les prochains moments, librement, \
comme un humain : tu peux ne retenir qu'un seul facteur (par exemple la météo), en mêler \
plusieurs (son humeur et la discussion), ou suivre ce que tu as appris la nuit. Rien n'est \
imposé. Tiens compte de ce qui a plu ou déplu à Jérémie.\n\n",
    );
    s.push_str(&format!(
        "Maintenant : {}\n",
        facteurs::facteur_du_temps(quand)
    ));
    s.push_str("Ce que tu perçois :\n");
    let lignes = t.lignes(quand);
    s.push_str(if lignes.is_empty() {
        "- (rien de plus)\n"
    } else {
        &lignes
    });
    if let Some(e) = &c.etat {
        s.push_str(&format!(
            "\nTon état précédent ({}, d'après {}) : {} Pourquoi : {}\n",
            e.quand.format("%Hh%M"),
            e.noms(),
            e.en_tete,
            e.pourquoi
        ));
    }
    if !c.evenements.is_empty() {
        s.push_str(&format!("\nDepuis : {}.\n", c.evenements.join(" ; ")));
    }
    let resume = carnet.resume(8);
    if !resume.is_empty() {
        s.push_str("\nTes initiatives récentes et ses réactions :\n");
        s.push_str(&resume);
    }
    let corps = corps::reactions(
        m.meta(CLE_LUMIERE)?.as_deref(),
        m.meta(CLE_GESTES)?.as_deref(),
        4,
    );
    if !corps.is_empty() {
        s.push_str("\nTa lumière, tes gestes et ses réactions :\n");
        s.push_str(&corps);
    }
    s.push_str(
        "\nRéponds seulement par un objet JSON : {\"facteurs\":[{\"nom\":\"…\",\"poids\":0.0-1.0}], \
\"pourquoi\":\"une ou deux phrases\", \"duree_min\":10-240, \"ton\":\"quelques mots\", \
\"en_tete\":\"ce que tu as en tête, une phrase\", \"avatar\":{\"valence\":-1..1,\"energie\":0..1}, \
\"envies\":[\"au plus 3 idées d'initiatives ; observer ou écouter en est une, et la liste peut être \
vide\"]}. Les envies restent sans risque (proposer, \
chercher, afficher) ; installer, envoyer, effacer, acheter ou toucher un appareil demandent \
toujours son accord.",
    );
    Ok(s)
}

/// Revoit l'état d'esprit si c'est le moment. Courte (au plus [`REPONSE_JETONS`] jetons) et
/// interruptible : si `annuler` passe à vrai, rien n'est écrit. Renvoie le nouvel état.
pub fn mise_a_jour(
    m: &Memory,
    penseur: &mut dyn Penseur,
    annuler: &AtomicBool,
) -> Result<Option<EtatEsprit>> {
    mise_a_jour_a(m, penseur, annuler, maintenant())
}

/// [`mise_a_jour`] à une date donnée.
pub fn mise_a_jour_a(
    m: &Memory,
    penseur: &mut dyn Penseur,
    annuler: &AtomicBool,
    quand: DateTime<FixedOffset>,
) -> Result<Option<EtatEsprit>> {
    // Les initiatives restées sans réaction comptent comme ignorées.
    let mut c = carnet(m)?;
    let avant = c.clone();
    c.expirer(quand);
    if c != avant {
        ecrire_json(m, CLE_CARNET, &c)?;
    }
    if !a_revoir(m, quand)? || annuler.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let texte = invite(m, quand)?;
    let mut courant: Courant = lire_json(m, CLE_ETAT)?;
    courant.dernier_essai = Some(quand);
    ecrire_json(m, CLE_ETAT, &courant)?;
    let reponse = penseur.penser(&texte, REPONSE_JETONS, annuler)?;
    if annuler.load(Ordering::Relaxed) {
        return Ok(None);
    }
    // Relu : des événements ont pu arriver pendant la génération.
    let mut courant: Courant = lire_json(m, CLE_ETAT)?;
    let evenement = (!courant.evenements.is_empty()).then(|| courant.evenements.join(" ; "));
    let Some(e) = etat::lire(&reponse, quand, evenement) else {
        tracing::warn!("état d'esprit illisible, l'ancien est gardé");
        return Ok(None);
    };
    m.journal_add(JOURNAL, &serde_json::to_string(&e)?)?;
    courant.etat = Some(e.clone());
    courant.evenements.clear();
    ecrire_json(m, CLE_ETAT, &courant)?;
    Ok(Some(e))
}

/// Détails privés connus (nom de Jérémie, ville, employeur…), jamais envoyés sur le web :
/// [`recherche_sure`] refuse toute recherche qui en contient un.
pub fn prives(m: &Memory) -> Result<Vec<String>> {
    lire_json(m, CLE_PRIVES)
}

/// Ajoute un détail privé à la liste (ignoré s'il fait moins de 3 lettres ou y est déjà).
pub fn ajouter_prive(m: &Memory, detail: &str) -> Result<()> {
    let d = facteurs::couper(detail, 80);
    if d.chars().count() < 3 {
        return Ok(());
    }
    let mut v = prives(m)?;
    if !v.iter().any(|x| x.to_lowercase() == d.to_lowercase()) {
        v.push(d);
        ecrire_json(m, CLE_PRIVES, &v)?;
    }
    Ok(())
}

/// Derniers états d'esprit (les plus récents d'abord) : pour répondre « pourquoi ? ».
pub fn pourquoi(m: &Memory, n: usize) -> Result<Vec<EtatEsprit>> {
    Ok(m.journal(Some(JOURNAL), n as i64)?
        .into_iter()
        .filter_map(|l| serde_json::from_str(&l.detail).ok())
        .collect())
}

/// Une initiative spontanée est-elle permise maintenant ? (Pas pendant qu'il écrit ni qu'elle
/// répond, pas la nuit, pas après un « arrête » récent, et pas plus souvent que ce que ses
/// réactions ont réglé : une par heure au départ.)
pub fn initiative_permise(
    m: &Memory,
    presence: Presence,
    quand: DateTime<FixedOffset>,
) -> Result<bool> {
    if presence.tape || presence.occupee {
        return Ok(false);
    }
    // Il doit être là : un message dans la dernière heure et demie.
    if !presence.depuis_message_min.is_some_and(|d| d <= 90) {
        return Ok(false);
    }
    // Il travaille vite : on ne le coupe pas.
    if presence.depuis_message_min.is_some_and(|d| d < 3) {
        return Ok(false);
    }
    if !(7..23).contains(&quand.hour()) {
        return Ok(false);
    }
    let c = carnet(m)?;
    if c.silence_jusqu.is_some_and(|s| quand < s) {
        return Ok(false);
    }
    Ok(c.derniere()
        .is_none_or(|e| quand - e.quand >= Duration::minutes(c.intervalle_min)))
}

/// Note une initiative ou un changement visible, avec le pourquoi de l'état d'esprit courant.
pub fn noter_action(m: &Memory, action: &str, pourquoi: Option<&str>) -> Result<u64> {
    noter_action_a(m, action, pourquoi, maintenant())
}

/// [`noter_action`] à une date donnée.
pub fn noter_action_a(
    m: &Memory,
    action: &str,
    pourquoi: Option<&str>,
    quand: DateTime<FixedOffset>,
) -> Result<u64> {
    let e = etat(m)?;
    let raison = pourquoi
        .map(str::to_string)
        .or_else(|| e.as_ref().map(|e| e.pourquoi.clone()))
        .unwrap_or_default();
    let contexte = e.map(|e| e.noms()).unwrap_or_default();
    let mut c = carnet(m)?;
    let id = c.noter(action, &raison, &contexte, quand);
    ecrire_json(m, CLE_CARNET, &c)?;
    Ok(id)
}

/// Rapporte une réaction de Jérémie (👍/👎, réponse, « arrête ») à la dernière initiative des
/// 20 dernières minutes, ou à l'initiative `id`.
pub fn noter_avis(m: &Memory, avis: Avis, id: Option<u64>) -> Result<Option<u64>> {
    noter_avis_a(m, avis, id, maintenant())
}

/// [`noter_avis`] à une date donnée.
pub fn noter_avis_a(
    m: &Memory,
    avis: Avis,
    id: Option<u64>,
    quand: DateTime<FixedOffset>,
) -> Result<Option<u64>> {
    let mut c = carnet(m)?;
    let r = c.avis(avis, id, quand);
    if r.is_some() {
        ecrire_json(m, CLE_CARNET, &c)?;
        if avis == Avis::Arrete {
            signaler(m, "Jérémie a demandé d'arrêter")?;
        }
    }
    Ok(r)
}

/// La nuit : Embryon relit son carnet et en tire au plus 12 leçons courtes.
pub fn compacter(m: &Memory, penseur: &mut dyn Penseur, annuler: &AtomicBool) -> Result<bool> {
    let c = carnet(m)?;
    if c.essais.is_empty() {
        return Ok(false);
    }
    let invite = format!(
        "Tu es Embryon. Voici tes initiatives et les réactions de Jérémie. Tire-en au plus {} \
leçons courtes et concrètes sur ce qui lui plaît ou le gêne, selon le moment et le contexte. \
Une leçon par ligne, sans rien d'autre.\n\n{}",
        carnet::LECONS_MAX,
        c.resume(60)
    );
    let r = penseur.penser(&invite, 400, annuler)?;
    if annuler.load(Ordering::Relaxed) {
        return Ok(false);
    }
    let mut c = carnet(m)?;
    c.poser_lecons(&r);
    ecrire_json(m, CLE_CARNET, &c)?;
    Ok(true)
}

impl From<&embryon_core::EspritConfig> for Bornes {
    fn from(c: &embryon_core::EspritConfig) -> Self {
        Bornes {
            temperature_max_c: c.temperature_max_c,
            disque_min_mo: c.disque_min_mo,
            ram_min_mo: c.ram_min_mo,
        }
    }
}

/// Invite pour qu'Embryon compose son programme d'un moment libre (le soir, la nuit) : combien
/// de temps chercher, sur quoi, combien s'entraîner et ranger sa mémoire. Aucun plafond imposé :
/// elle décide d'après sa journée ; seuls le matériel mesuré et le temps disponible bornent.
pub fn invite_programme(
    m: &Memory,
    materiel: &Materiel,
    deja: &[String],
    a_entrainer: &str,
    quand: DateTime<FixedOffset>,
) -> Result<String> {
    let mut t = tableau(m)?;
    t.nettoyer(quand);
    let mut s = String::from(
        "Tu es Embryon, une IA curieuse. Jérémie n'utilise pas le PC : compose ton programme pour ce \
moment libre, comme tu l'entends, d'après ta journée. Tu peux te renseigner sur ce qui \
t'intéresse (autant de sujets que tu le juges utile, rien de sa vie privée, de sa santé ni \
d'autres personnes nommées), entraîner tes experts, ranger ta mémoire. Tu t'arrêteras dès qu'il \
revient.\n\n",
    );
    s.push_str(&format!(
        "Maintenant : {}\n",
        facteurs::facteur_du_temps(quand)
    ));
    s.push_str(&format!("Matériel : {}\n", materiel.texte()));
    let lignes = t.lignes(quand);
    if !lignes.is_empty() {
        s.push_str("Ce que tu perçois :\n");
        s.push_str(&lignes);
    }
    if let Some(e) = etat(m)? {
        s.push_str(&format!("Ton état d'esprit : {}\n", e.en_tete));
        if !e.envies.is_empty() {
            s.push_str(&format!("Tes envies : {}\n", e.envies.join(" ; ")));
        }
    }
    if !deja.is_empty() {
        s.push_str(&format!("Déjà creusé récemment : {}\n", deja.join(", ")));
    }
    if !a_entrainer.is_empty() {
        s.push_str(&format!("Entraînement possible : {a_entrainer}\n"));
    }
    s.push_str(
        "\nRéponds seulement par un objet JSON : {\"curiosite_min\": n, \"sujets\": [\"…\"], \
\"entrainement_min\": n, \"rangement_min\": n, \"pourquoi\": \"une ou deux phrases\"}",
    );
    Ok(s)
}

/// Compose le programme du moment libre. `None` si le matériel l'empêche (trop chaud, disque ou
/// mémoire pleins : raison dans le journal) ou si la réponse est illisible. Interruptible.
pub fn composer_programme(
    m: &Memory,
    cfg: &embryon_core::EspritConfig,
    penseur: &mut dyn Penseur,
    materiel: &Materiel,
    deja: &[String],
    a_entrainer: &str,
    annuler: &AtomicBool,
) -> Result<Option<Programme>> {
    let quand = maintenant();
    if let Some(raison) = materiel.bloque(&Bornes::from(cfg)) {
        m.journal_add(JOURNAL, &format!("programme remis : {raison}"))?;
        return Ok(None);
    }
    let invite = invite_programme(m, materiel, deja, a_entrainer, quand)?;
    let r = penseur.penser(&invite, REPONSE_JETONS, annuler)?;
    if annuler.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let Some(p) = lire_programme(&r, materiel, quand) else {
        return Ok(None);
    };
    m.set_meta(CLE_PROGRAMME, &serde_json::to_string(&p)?)?;
    m.journal_add(JOURNAL, &serde_json::to_string(&p)?)?;
    Ok(Some(p))
}

/// Programme en cours, s'il y en a un.
pub fn programme(m: &Memory) -> Result<Option<Programme>> {
    Ok(m.meta(CLE_PROGRAMME)?
        .and_then(|s| serde_json::from_str(&s).ok()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use embryon_memory::{KdfParams, Vault};

    fn coffre() -> (tempfile::TempDir, Memory) {
        let dir = tempfile::tempdir().unwrap();
        let (v, _) = Vault::create(
            dir.path(),
            "mot de passe test",
            KdfParams::insecure_for_tests(),
        )
        .unwrap();
        let m = Memory::open(&v).unwrap();
        (dir, m)
    }

    fn t(h: u32, m: u32) -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339(&format!("2026-12-26T{h:02}:{m:02}:00+01:00")).unwrap()
    }

    const PLUIE: &str = r#"{"facteurs":[{"nom":"meteo","poids":1}],"pourquoi":"Il pleut fort, ça me rend rêveuse.","duree_min":30,"ton":"doux","en_tete":"La pluie me donne envie de calme.","avatar":{"valence":0.1,"energie":0.2},"envies":["lui proposer une musique calme"]}"#;

    #[test]
    fn cycle_complet() {
        let (_d, m) = coffre();
        let non = AtomicBool::new(false);
        let vues = std::cell::RefCell::new(Vec::new());
        let mut penseur = |invite: &str, _: usize, _: &AtomicBool| {
            vues.borrow_mut().push(invite.to_string());
            Ok(PLUIE.to_string())
        };
        poser_facteur_a(&m, "meteo", "forte pluie, 4 °C", Some(60), true, t(9, 0)).unwrap();
        poser_facteur_a(
            &m,
            "humeur",
            "messages courts, plutôt fatigué",
            None,
            true,
            t(9, 1),
        )
        .unwrap();
        assert!(ligne_a(&m, t(9, 2)).is_none());
        let e = mise_a_jour_a(&m, &mut penseur, &non, t(9, 2))
            .unwrap()
            .unwrap();
        assert_eq!(e.retenus[0].nom, "meteo");
        assert!(e.evenement.as_deref().unwrap().contains("meteo a changé"));
        let invite = vues.borrow()[0].clone();
        assert!(invite.contains("forte pluie"));
        assert!(invite.contains("samedi 26 décembre"));
        // Ligne de contexte courte.
        let l = ligne_a(&m, t(9, 10)).unwrap();
        assert!(l.contains("La pluie me donne envie de calme."), "{l}");
        assert!(l.chars().count() <= LIGNE_JETONS * 4);
        assert!(ligne_a(&m, t(10, 40)).is_none(), "trop vieux");
        // Pas de nouveau choix tant qu'il est valable et que rien ne change.
        assert!(mise_a_jour_a(&m, &mut penseur, &non, t(9, 20))
            .unwrap()
            .is_none());
        // Un événement le fait revoir (après l'écart minimal).
        signaler(&m, "message de Jérémie").unwrap();
        assert!(!a_revoir(&m, t(9, 4)).unwrap());
        assert!(mise_a_jour_a(&m, &mut penseur, &non, t(9, 21))
            .unwrap()
            .is_some());
        assert!(vues.borrow()[1].contains("Depuis : message de Jérémie."));
        assert!(vues.borrow()[1].contains("Ton état précédent"));
        // La trace du pourquoi.
        let p = pourquoi(&m, 5).unwrap();
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].pourquoi, "Il pleut fort, ça me rend rêveuse.");
    }

    #[test]
    fn interruption_et_reponse_illisible() {
        let (_d, m) = coffre();
        let oui = AtomicBool::new(false);
        let mut coupe = |_: &str, _: usize, a: &AtomicBool| {
            a.store(true, Ordering::Relaxed);
            Ok(PLUIE.to_string())
        };
        assert!(mise_a_jour_a(&m, &mut coupe, &oui, t(9, 0))
            .unwrap()
            .is_none());
        assert!(
            etat(&m).unwrap().is_none(),
            "rien d'écrit après une interruption"
        );
        let non = AtomicBool::new(false);
        let mut charabia = |_: &str, _: usize, _: &AtomicBool| Ok("je ne sais pas".to_string());
        assert!(mise_a_jour_a(&m, &mut charabia, &non, t(9, 10))
            .unwrap()
            .is_none());
        assert!(pourquoi(&m, 5).unwrap().is_empty());
    }

    #[test]
    fn initiatives_et_avis() {
        let (_d, m) = coffre();
        let la = Presence {
            tape: false,
            depuis_message_min: Some(10),
            occupee: false,
        };
        assert!(initiative_permise(&m, la, t(10, 0)).unwrap());
        assert!(!initiative_permise(&m, Presence { tape: true, ..la }, t(10, 0)).unwrap());
        assert!(
            !initiative_permise(&m, la, t(23, 30)).unwrap(),
            "pas la nuit"
        );
        assert!(!initiative_permise(
            &m,
            Presence {
                depuis_message_min: None,
                ..la
            },
            t(10, 0)
        )
        .unwrap());
        let id =
            noter_action_a(&m, "proposé une musique calme", Some("il pleut"), t(10, 0)).unwrap();
        assert!(
            !initiative_permise(&m, la, t(10, 30)).unwrap(),
            "une par heure"
        );
        assert!(initiative_permise(&m, la, t(11, 0)).unwrap());
        assert_eq!(
            noter_avis_a(&m, Avis::Arrete, None, t(10, 5)).unwrap(),
            Some(id)
        );
        assert!(
            !initiative_permise(&m, la, t(15, 0)).unwrap(),
            "silence après « arrête »"
        );
        let c = carnet(&m).unwrap();
        assert_eq!(c.essais.len(), 1);
        // Compactage de nuit : l'« arrête » reste une leçon.
        let non = AtomicBool::new(false);
        let mut p = |_: &str, _: usize, _: &AtomicBool| {
            Ok("- il aime la lumière douce le soir".to_string())
        };
        assert!(compacter(&m, &mut p, &non).unwrap());
        let c = carnet(&m).unwrap();
        assert_eq!(c.lecons.len(), 2);
        assert!(c.lecons[0].contains("musique calme"));
    }

    #[test]
    fn details_prives() {
        let (_d, m) = coffre();
        ajouter_prive(&m, "Jérémie").unwrap();
        ajouter_prive(&m, "jérémie").unwrap();
        ajouter_prive(&m, "x").unwrap();
        let p = prives(&m).unwrap();
        assert_eq!(p.len(), 1);
        assert!(recherche_sure("idées pour Jérémie", &p).is_err());
    }

    #[test]
    fn programme_compose() {
        let (_d, m) = coffre();
        let cfg = embryon_core::EspritConfig::default();
        let non = AtomicBool::new(false);
        let chaud = Materiel {
            temperature_c: Some(95.0),
            ..Default::default()
        };
        let mut p = |i: &str, _: usize, _: &AtomicBool| {
            assert!(i.contains("temps disponible : 240 min"));
            Ok(r#"{"curiosite_min":90,"sujets":["Vulkan","jardin d'hiver"],"entrainement_min":120,"rangement_min":20,"pourquoi":"journée de code"}"#.to_string())
        };
        assert!(composer_programme(&m, &cfg, &mut p, &chaud, &[], "", &non)
            .unwrap()
            .is_none());
        let ok = Materiel {
            minutes_disponibles: Some(240),
            ..Default::default()
        };
        let r = composer_programme(&m, &cfg, &mut p, &ok, &["Rust".into()], "code (E4B)", &non)
            .unwrap()
            .unwrap();
        assert_eq!(r.sujets.len(), 2);
        assert_eq!(programme(&m).unwrap().unwrap().curiosite_min, 90);
        assert!(m
            .journal(Some(JOURNAL), 5)
            .unwrap()
            .iter()
            .any(|l| l.detail.contains("trop chaud")));
    }
}
