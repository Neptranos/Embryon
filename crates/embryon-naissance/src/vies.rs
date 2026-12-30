//! Les vies d'Embryon : une nouvelle naissance met la précédente de côté, entière, et on peut
//! y revenir. Elle n'est effacée que si Jérémie le demande ([`oublier`]).
//!
//! ```text
//! <home>/vies/2026-12-27_10-00-00/
//!   coffre/       mémoire, charte, empreinte vocale (chiffrés, même mot de passe)
//!   sauvegardes/  ses copies (sinon celles de la vie suivante les pousseraient dehors)
//!   experts/      ce qu'elle a appris (les experts personnels sont scellés par ce coffre)
//!   projets/      ce qu'elle a écrit
//! ```
//!
//! Restent en place, parce qu'ils font partie du monde qu'elle découvre : modèles, langages
//! installés, navigateur.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use embryon_core::Config;
use embryon_memory::{sauvegarde, Memory, Vault};

const NOM: &str = "%Y-%m-%d_%H-%M-%S";

/// Une vie mise de côté.
#[derive(Debug)]
pub struct MiseDeCote {
    /// Son dossier.
    pub dossier: PathBuf,
    /// Pourquoi la copie sur l'autre disque n'a pas pu se faire, le cas échéant.
    pub copie_manquante: Option<String>,
}

/// Dossier des vies mises de côté.
pub fn dossier(cfg: &Config) -> PathBuf {
    cfg.home.join("vies")
}

/// Vies mises de côté, de la plus ancienne à la plus récente.
pub fn lister(cfg: &Config) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dossier(cfg))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| Vault::exists(&p.join("coffre")))
        .collect();
    v.sort();
    v
}

/// Ce qui appartient à une vie : (emplacement actuel, nom une fois mis de côté).
fn morceaux(cfg: &Config) -> [(PathBuf, &'static str); 4] {
    let coffre = cfg.vault_dir();
    [
        (sauvegarde::dossier(&coffre), "sauvegardes"),
        (cfg.training.adapters_dir.clone(), "experts"),
        (cfg.home.join("projets"), "projets"),
        // En dernier : tant qu'il est là, la vie actuelle est toujours en place.
        (coffre, "coffre"),
    ]
}

/// Déplace tout ou rien : un échec remet en place ce qui avait bougé.
fn deplacer(liste: &[(PathBuf, PathBuf)]) -> Result<()> {
    for (i, (de, vers)) in liste.iter().enumerate() {
        if let Err(e) = std::fs::rename(de, vers) {
            for (de, vers) in liste[..i].iter().rev() {
                if let Err(e) = std::fs::rename(vers, de) {
                    tracing::error!("{} à remettre en place : {e}", vers.display());
                }
            }
            return Err(e).with_context(|| {
                format!(
                    "{} ne peut pas être déplacé (Embryon ou un autre programme s'en sert ?)",
                    de.display()
                )
            });
        }
    }
    Ok(())
}

/// Met la vie actuelle de côté et laisse la place à un coffre neuf. Le coffre et la mémoire
/// ouverts prouvent que le mot de passe a été donné ; ils sont refermés ici. Une sauvegarde
/// relue en entier est faite d'abord : si elle échoue, rien ne bouge.
pub fn mettre_de_cote(cfg: &Config, coffre: Vault, memoire: Memory) -> Result<MiseDeCote> {
    let place = cfg.vault_dir();
    if coffre.dir() != place {
        bail!("ce coffre n'est pas celui d'Embryon");
    }
    let copie = memoire
        .sauvegarder(&place)
        .context("sauvegarde avant la nouvelle naissance : rien n'a été changé")?;
    drop(memoire);
    drop(coffre);

    let nom = chrono::Local::now().format(NOM).to_string();
    let copie_manquante = cfg
        .memory
        .copie_sauvegardes
        .as_deref()
        .and_then(|d| copier_ailleurs(&copie, d, &nom).err())
        .map(|e| format!("{e:#}"));

    let vie = dossier(cfg).join(&nom);
    if vie.exists() {
        bail!("{} existe déjà", vie.display());
    }
    std::fs::create_dir_all(&vie).with_context(|| format!("création de {}", vie.display()))?;
    let liste: Vec<_> = morceaux(cfg)
        .into_iter()
        .filter(|(de, _)| de.exists())
        .map(|(de, nom)| (de, vie.join(nom)))
        .collect();
    if let Err(e) = deplacer(&liste) {
        // Vide, sauf si une remise en place a échoué : remove_dir n'efface qu'un dossier vide.
        let _ = std::fs::remove_dir(&vie);
        return Err(e);
    }
    // Ce que la carte sait entraîner est une mesure du PC, pas un souvenir.
    let temoin = cfg.temoin_lora_coeur();
    if let Some(f) = temoin.file_name() {
        let ancien = vie.join("experts").join(f);
        if ancien.is_file() {
            let r = std::fs::create_dir_all(&cfg.training.adapters_dir)
                .and_then(|()| std::fs::copy(&ancien, &temoin));
            if let Err(e) = r {
                tracing::warn!("témoin d'entraînement non repris : {e}");
            }
        }
    }
    Ok(MiseDeCote {
        dossier: vie,
        copie_manquante,
    })
}

/// Copie la dernière sauvegarde (deux fichiers chiffrés) dans `destination/Embryon/vies/<nom>`,
/// hors du ménage des copies courantes.
fn copier_ailleurs(source: &Path, destination: &Path, nom: &str) -> Result<()> {
    if !destination.is_dir() {
        bail!("{} est introuvable", destination.display());
    }
    let vers = sauvegarde::dossier_copies(destination)
        .join("vies")
        .join(nom);
    std::fs::create_dir_all(&vers)?;
    for e in std::fs::read_dir(source)? {
        let e = e?;
        let fini = vers.join(e.file_name());
        // En .tmp d'abord : Proton Drive n'envoie pas ces fichiers-là.
        let mut tmp = fini.clone().into_os_string();
        tmp.push(".tmp");
        let n = std::fs::copy(e.path(), &tmp)?;
        if n != e.metadata()?.len() {
            bail!("copie incomplète de {}", e.path().display());
        }
        std::fs::rename(&tmp, &fini)?;
    }
    Ok(())
}

/// Efface pour de bon les souvenirs d'une vie mise de côté : son coffre et ses sauvegardes. Ses
/// experts et ses projets restent dans son dossier, rendu s'il existe encore. Refuse tant
/// qu'une autre vie n'est pas en place, et tout ce qui n'est pas une vie mise de côté.
pub fn oublier(cfg: &Config, vie: &Path) -> Result<Option<PathBuf>> {
    if !Vault::exists(&cfg.vault_dir()) {
        bail!("aucune autre mémoire en place : rien n'est effacé");
    }
    if !lister(cfg).iter().any(|p| p == vie) {
        bail!("{} n'est pas une vie mise de côté", vie.display());
    }
    // Les sauvegardes d'abord : tant que le coffre est là, la vie reste dans la liste et
    // l'effacement peut être repris.
    for nom in ["sauvegardes", "coffre"] {
        let d = vie.join(nom);
        if d.exists() {
            std::fs::remove_dir_all(&d)
                .with_context(|| format!("{} n'est pas entièrement effacé", d.display()))?;
        }
    }
    // N'efface qu'un dossier vide.
    let _ = std::fs::remove_dir(vie);
    Ok(vie.exists().then(|| vie.to_path_buf()))
}

/// Revient à une vie mise de côté. La vie actuelle doit déjà avoir laissé la place
/// ([`mettre_de_cote`]) : rien n'est jamais écrasé.
pub fn reprendre(cfg: &Config, vie: &Path) -> Result<()> {
    if !Vault::exists(&vie.join("coffre")) {
        bail!("{} n'est pas une vie mise de côté", vie.display());
    }
    if Vault::exists(&cfg.vault_dir()) {
        bail!("mets d'abord la vie actuelle de côté");
    }
    // Un dossier d'experts qui ne contient que le témoin recopié ne gêne pas.
    let experts = &cfg.training.adapters_dir;
    let temoin = cfg.temoin_lora_coeur();
    if vie.join("experts").is_dir() && temoin.is_file() {
        let seul = std::fs::read_dir(experts)?.count() == 1;
        if seul {
            std::fs::remove_file(&temoin)?;
            std::fs::remove_dir(experts)?;
        }
    }
    let liste: Vec<_> = morceaux(cfg)
        .into_iter()
        .map(|(vers, nom)| (vie.join(nom), vers))
        .filter(|(de, _)| de.exists())
        .collect();
    if let Some((_, vers)) = liste.iter().find(|(_, vers)| vers.exists()) {
        bail!("{} occupe déjà la place", vers.display());
    }
    deplacer(&liste)?;
    let _ = std::fs::remove_dir(vie);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use embryon_memory::{KdfParams, MemoryKind};

    const MDP: &str = "mot de passe test";

    fn config(d: &Path) -> Config {
        let mut cfg = Config {
            home: d.to_path_buf(),
            ..Config::default()
        };
        cfg.training.adapters_dir = d.join("experts");
        cfg
    }

    fn creer(cfg: &Config, souvenir: &str) -> (Vault, Memory) {
        let (v, _) = Vault::create(&cfg.vault_dir(), MDP, KdfParams::insecure_for_tests()).unwrap();
        let m = Memory::open(&v).unwrap();
        m.add_memory(MemoryKind::Fait, souvenir, 3, None, None)
            .unwrap();
        (v, m)
    }

    fn souvenir(cfg: &Config) -> String {
        let v = Vault::open(&cfg.vault_dir(), MDP).unwrap();
        let m = Memory::open(&v).unwrap();
        m.list_memories(1).unwrap()[0].content.clone()
    }

    #[test]
    fn de_cote_puis_retour() {
        let d = tempfile::tempdir().unwrap();
        let ailleurs = d.path().join("proton");
        std::fs::create_dir_all(&ailleurs).unwrap();
        let mut cfg = config(&d.path().join("home"));
        cfg.memory.copie_sauvegardes = Some(ailleurs.clone());
        std::fs::create_dir_all(&cfg.training.adapters_dir).unwrap();
        std::fs::write(cfg.temoin_lora_coeur(), "oui").unwrap();
        std::fs::write(cfg.training.adapters_dir.join("registre.json"), "{}").unwrap();

        let (v, m) = creer(&cfg, "première vie");
        let vie = mettre_de_cote(&cfg, v, m).unwrap();
        assert_eq!(vie.copie_manquante, None);
        assert!(!cfg.vault_dir().exists());
        assert!(cfg.temoin_lora_coeur().is_file());
        assert!(!cfg.training.adapters_dir.join("registre.json").exists());
        assert_eq!(lister(&cfg), std::slice::from_ref(&vie.dossier));
        let nom = vie.dossier.file_name().unwrap();
        let copie = ailleurs.join("Embryon").join("vies").join(nom);
        assert!(Vault::open(&copie, MDP).is_ok());

        // Nouvelle vie, puis retour à la première sans perdre la deuxième.
        let (v, m) = creer(&cfg, "deuxième vie");
        assert!(reprendre(&cfg, &vie.dossier).is_err(), "place occupée");
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let deux = mettre_de_cote(&cfg, v, m).unwrap();
        reprendre(&cfg, &vie.dossier).unwrap();
        assert_eq!(souvenir(&cfg), "première vie");
        assert!(cfg.training.adapters_dir.join("registre.json").is_file());
        assert_eq!(lister(&cfg), [deux.dossier]);
    }

    #[test]
    fn oublier_n_efface_que_les_souvenirs() {
        let d = tempfile::tempdir().unwrap();
        let cfg = config(d.path());
        let modeles = d.path().join("modeles");
        std::fs::create_dir_all(&modeles).unwrap();
        std::fs::create_dir_all(cfg.home.join("projets/jeu")).unwrap();
        let (v, m) = creer(&cfg, "essais");
        let vie = mettre_de_cote(&cfg, v, m).unwrap().dossier;
        assert!(oublier(&cfg, &vie).is_err(), "aucune autre vie en place");
        assert_eq!(lister(&cfg), std::slice::from_ref(&vie));

        drop(creer(&cfg, "neuve"));
        for autre in [cfg.home.clone(), modeles.clone(), cfg.vault_dir()] {
            assert!(oublier(&cfg, &autre).is_err());
        }
        assert_eq!(oublier(&cfg, &vie).unwrap(), Some(vie.clone()));
        assert!(!vie.join("coffre").exists() && !vie.join("sauvegardes").exists());
        assert!(vie.join("projets/jeu").is_dir() && modeles.is_dir());
        assert!(lister(&cfg).is_empty());
        assert_eq!(souvenir(&cfg), "neuve");
    }

    #[test]
    fn copie_impossible_signalee_sans_bloquer() {
        let d = tempfile::tempdir().unwrap();
        let mut cfg = config(d.path());
        cfg.memory.copie_sauvegardes = Some(d.path().join("absent"));
        let (v, m) = creer(&cfg, "x");
        let vie = mettre_de_cote(&cfg, v, m).unwrap();
        assert!(vie.copie_manquante.unwrap().contains("introuvable"));
        assert!(Vault::exists(&vie.dossier.join("coffre")));
    }

    #[test]
    fn un_echec_remet_tout_en_place() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a"), d.path().join("b"));
        std::fs::write(&a, "a").unwrap();
        let r = deplacer(&[
            (a.clone(), b.clone()),
            (d.path().join("rien"), d.path().join("c")),
        ]);
        assert!(r.is_err());
        assert!(a.is_file() && !b.exists());
    }
}
