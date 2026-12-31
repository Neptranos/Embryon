//! « Que sais-tu de moi ? » : aucun souvenir ne ressemble à une telle question, la recherche n'en
//! trouvait qu'un sur cinq (30/12). Une question large sur lui reçoit donc une vue d'ensemble.

use anyhow::Result;
use embryon_memory::{Memory, MemoryItem, MemoryKind};
use embryon_naissance as naissance;

use crate::contexte;

/// Souvenirs donnés pour une question large, ceux de la recherche compris.
const ENSEMBLE: usize = 12;
/// Souvenirs regardés, des plus récents aux plus anciens.
const REGARDES: i64 = 400;

const LUI: [&str; 8] = ["je", "j", "m", "me", "moi", "mon", "ma", "mes"];
const ELLE: [&str; 6] = ["tu", "t", "te", "toi", "ta", "tes"];
/// Débuts des mots qui interrogent sa mémoire, ou lui demandent de parler de lui.
const SAVOIR: [&str; 17] = [
    "sais", "sait", "savoir", "connai", "souvien", "souven", "rappel", "reten", "retien", "appri",
    "pense", "parle", "decri", "resum", "raconte", "memoire", "note",
];
/// Ce qui reste d'une question sans sujet précis.
const VAGUES: &str = "que qu quoi qui est es suis ce c ca cela de d du des sur a au l le la les un une \
    en et dis dit dire donne as ai ete avons vous nous il y tout tous toute toutes chose choses peu \
    bien encore deja maintenant jusqu ici alors donc bon ok hey salut coucou bonjour bonsoir \
    embryon s te plait stp peux peut pourrais veux quel quels quelle quelles est comme pour sujet \
    propos moment vraiment juste vie personne informations infos exactement plus autre autres";

/// Ce qu'une question demande à ses souvenirs sur lui.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Portee {
    /// Rien de plus que la recherche.
    Precise,
    /// Elle parle de lui : compléter si la recherche a peu trouvé.
    SurLui,
    /// Tout ce qu'elle sait de lui.
    Large,
}

fn portee(message: &str) -> Portee {
    let simple: String = message
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'â' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' => 'o',
            'ù' | 'û' => 'u',
            'ç' => 'c',
            c => c,
        })
        .collect();
    let mots: Vec<&str> = simple
        .split(|c: char| !c.is_alphanumeric())
        .filter(|m| !m.is_empty())
        .collect();
    let a = |liste: &[&str]| mots.iter().any(|m| liste.contains(m));
    let savoir = |m: &str| SAVOIR.iter().any(|s| m.starts_with(s));
    if !a(&LUI) || mots.len() > 40 {
        return Portee::Precise;
    }
    let interroge =
        mots.iter().any(|m| savoir(m)) && (a(&ELLE) || message.contains('?') || a(&["moi"]));
    let qui_suis_je = simple.contains("qui suis") || simple.contains("qui je suis");
    let vagues: Vec<&str> = VAGUES.split_whitespace().collect();
    let sans_sujet = mots
        .iter()
        .all(|m| LUI.contains(m) || ELLE.contains(m) || vagues.contains(m) || savoir(m));
    if (interroge || qui_suis_je) && sans_sujet {
        Portee::Large
    } else if interroge || contexte::question_sur_lui(message) {
        Portee::SurLui
    } else {
        Portee::Precise
    }
}

/// Complète ce que la recherche a trouvé, avec les souvenirs importants puis les plus récents.
/// `k` : ce que la recherche donne au plus.
pub fn completer(
    memory: &Memory,
    message: &str,
    mut trouves: Vec<MemoryItem>,
    k: usize,
) -> Result<Vec<MemoryItem>> {
    let voulus = match portee(message) {
        Portee::Large => ENSEMBLE.max(k),
        // La recherche a trouvé de quoi répondre : rien de plus à lire.
        Portee::SurLui if trouves.len() < 2 => k,
        _ => return Ok(trouves),
    };
    let mut autres: Vec<MemoryItem> = memory
        .list_memories(REGARDES)?
        .into_iter()
        .filter(|m| m.kind != MemoryKind::Humeur && !m.passe() && !naissance::d_elle(&m.content))
        .filter(|m| trouves.iter().all(|t| t.id != m.id))
        .collect();
    // Tri stable : à importance égale, les plus récents restent devant.
    autres.sort_by_key(|m| std::cmp::Reverse(m.importance));
    trouves.extend(
        autres
            .into_iter()
            .take(voulus.saturating_sub(trouves.len())),
    );
    Ok(trouves)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconnait_une_question_large() {
        for q in [
            "Que sais-tu de moi ?",
            "Qu'est-ce que tu sais sur moi ?",
            "Dis-moi tout ce que tu sais de moi.",
            "Qui suis-je ?",
            "Tu te souviens de moi ?",
            "tu me connais bien ?",
            "Décris-moi",
            "Parle-moi de moi.",
            "Qu'as-tu retenu de moi jusqu'ici ?",
            "Tu as appris quoi sur moi, Embryon ?",
        ] {
            assert_eq!(portee(q), Portee::Large, "{q}");
        }
        for q in [
            "Que sais-tu de mes goûts ?",
            "À quoi est-ce que je suis allergique ?",
            "Tu te souviens de mon chien ?",
        ] {
            assert_eq!(portee(q), Portee::SurLui, "{q}");
        }
        for q in [
            "Que sais-tu des volcans ?",
            "Qui es-tu ?",
            "Je sais.",
            "Je suis rentré du travail.",
            "Quelle heure est-il ?",
            "Raconte une histoire de pirates.",
        ] {
            assert_eq!(portee(q), Portee::Precise, "{q}");
        }
    }

    #[test]
    fn vue_d_ensemble_de_lui_seul() {
        let dir = tempfile::tempdir().unwrap();
        let (v, _) = embryon_memory::Vault::create(
            dir.path(),
            "mot de passe test",
            embryon_memory::KdfParams::insecure_for_tests(),
        )
        .unwrap();
        let m = Memory::open(&v).unwrap();
        let ajoute = |k, t: &str, i| m.add_memory(k, t, i, None, None).unwrap();
        let port = ajoute(MemoryKind::Fait, "L'utilisateur habite près du port", 5);
        let the = ajoute(MemoryKind::Preference, "L'utilisateur préfère le thé", 2);
        ajoute(MemoryKind::Humeur, "L'utilisateur est fatigué ce soir", 5);
        ajoute(
            MemoryKind::Fait,
            "Ma naissance, le 30/12/2026 : j'ai ouvert les yeux",
            5,
        );
        let ids = |q: &str| -> Vec<i64> {
            let v = completer(&m, q, Vec::new(), 6).unwrap();
            v.iter().map(|m| m.id).collect()
        };
        assert_eq!(ids("Que sais-tu de moi ?"), [port, the]);
        assert!(ids("Que sais-tu des volcans ?").is_empty());
        for n in 0..20 {
            ajoute(
                MemoryKind::Fait,
                &format!("L'utilisateur a l'objet numéro {n}"),
                3,
            );
        }
        assert_eq!(ids("Qui suis-je ?").len(), ENSEMBLE);
        assert_eq!(ids("Qui suis-je ?")[0], port);
        assert_eq!(ids("Quel est mon métier ?").len(), 6);
    }
}
