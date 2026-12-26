//! Comprendre du code (demande de Jérémie : « et la compréhension de codes longs et
//! complexes ? »). Deux sortes d'exercices, toujours **vérifiés par exécution** :
//!
//! - **Prédire la sortie** : lire une fonction et dire ce que renvoie un appel, sans
//!   l'exécuter. Jeu ouvert CRUXEval (Meta, MIT, 800 fonctions) : une moitié pour
//!   apprendre, l'autre pour le banc. Vérifié par `assert f(x) == prédiction`.
//! - **Retrouver un bug dans un long fichier** : Embryon assemble un fichier à partir
//!   de solutions de référence qui passent leurs tests, y glisse **une** petite erreur
//!   (« mutation » : `<` devient `<=`, `+` devient `-`, `and` devient `or`…) qui fait
//!   échouer les tests, puis doit la retrouver et renvoyer la fonction corrigée.
//!   Vérifié en remettant sa fonction dans le fichier et en relançant les tests.
//!   On peut en fabriquer autant qu'on veut, et allonger les fichiers peu à peu.

use std::collections::HashSet;
use std::time::Duration;

use anyhow::{Context, Result};
use serde::Deserialize;

use crate::code::{Exercice, Genre, Langage, Partie, Source, Verificateur};

#[derive(Deserialize)]
struct LigneCrux {
    id: String,
    code: String,
    input: String,
}

/// Lit `cruxeval.jsonl` (champs `code`, `input`, `output`, `id` = `sample_N`).
/// N pair → banc, impair → entraînement.
pub fn charger_cruxeval(texte: &str) -> Result<Vec<Exercice>> {
    let mut v = Vec::new();
    for l in texte.lines().filter(|l| !l.trim().is_empty()) {
        let c: LigneCrux = serde_json::from_str(l).context("ligne CRUXEval invalide")?;
        let n: u32 =
            c.id.rsplit('_')
                .next()
                .and_then(|n| n.parse().ok())
                .unwrap_or(0);
        v.push(Exercice {
            id: format!("crux-{n}"),
            source: Source::CruxEval,
            langage: Langage::Python,
            genre: Genre::PredireSortie,
            solution: String::new(),
            partie: if n % 2 == 0 {
                Partie::Banc
            } else {
                Partie::Entrainement
            },
            enonce: format!("f({})", c.input),
            entete: c.code,
            preparation: String::new(),
            tests: String::new(),
            exemple_test: String::new(),
        });
    }
    Ok(v)
}

/// Noms des fonctions définies au premier niveau.
pub fn fonctions(code: &str) -> Vec<String> {
    code.lines()
        .filter_map(|l| l.strip_prefix("def "))
        .filter_map(|l| l.split('(').next())
        .map(|n| n.trim().to_owned())
        .collect()
}

/// Lignes [début, fin) de la fonction `nom` (premier niveau) dans `lignes`.
fn bloc(lignes: &[&str], nom: &str) -> Option<(usize, usize)> {
    let debut = lignes
        .iter()
        .position(|l| l.starts_with(&format!("def {nom}(")))?;
    let mut fin = debut + 1;
    while fin < lignes.len() {
        let l = lignes[fin];
        if !l.trim().is_empty() && !l.starts_with([' ', '\t']) {
            break;
        }
        fin += 1;
    }
    // Les lignes vides de la fin restent hors du bloc.
    while fin > debut + 1 && lignes[fin - 1].trim().is_empty() {
        fin -= 1;
    }
    Some((debut, fin))
}

/// Remet dans `fichier` la fonction écrite dans `code` (même nom). Si `code` contient
/// presque tout le fichier, il le remplace en entier.
pub fn remplacer_fonction(fichier: &str, code: &str) -> Option<String> {
    let dans_code = fonctions(code);
    let dans_fichier = fonctions(fichier);
    if dans_code.is_empty() {
        return None;
    }
    let communes = dans_fichier
        .iter()
        .filter(|f| dans_code.contains(f))
        .count();
    if dans_fichier.len() > 1 && communes * 10 >= dans_fichier.len() * 9 {
        return Some(code.to_owned());
    }
    let nom = dans_code.iter().find(|n| dans_fichier.contains(n))?;
    let lc: Vec<&str> = code.lines().collect();
    let (dc, fc) = bloc(&lc, nom)?;
    let lf: Vec<&str> = fichier.lines().collect();
    let (df, ff) = bloc(&lf, nom)?;
    let mut out: Vec<&str> = lf[..df].to_vec();
    out.extend_from_slice(&lc[dc..fc]);
    out.extend_from_slice(&lf[ff..]);
    Some(out.join("\n"))
}

/// Mutations possibles (motif → remplacement), toutes « petites » et plausibles.
const MUTATIONS: &[(&str, &str)] = &[
    (" < ", " <= "),
    (" <= ", " < "),
    (" > ", " >= "),
    (" >= ", " > "),
    (" == ", " != "),
    (" != ", " == "),
    (" + ", " - "),
    (" - ", " + "),
    (" * ", " + "),
    (" and ", " or "),
    (" or ", " and "),
    ("True", "False"),
    ("False", "True"),
    ("+ 1", "+ 2"),
    ("- 1", "- 2"),
    ("[0]", "[1]"),
    ("[-1]", "[0]"),
    ("max(", "min("),
    ("min(", "max("),
    ("range(1,", "range(0,"),
    ("range(0,", "range(1,"),
];

/// Toutes les mutations d'un bloc de fonction (lignes de corps, hors chaînes).
pub fn mutations(fonction: &str) -> Vec<String> {
    let lignes: Vec<&str> = fonction.lines().collect();
    let mut v = Vec::new();
    for (i, l) in lignes.iter().enumerate().skip(1) {
        if l.contains(['"', '\'']) || l.trim_start().starts_with('#') {
            continue;
        }
        for (de, vers) in MUTATIONS {
            if let Some(p) = l.find(de) {
                let mut nl = String::with_capacity(l.len() + 2);
                nl.push_str(&l[..p]);
                nl.push_str(vers);
                nl.push_str(&l[p + de.len()..]);
                let mut copie: Vec<String> = lignes.iter().map(|s| s.to_string()).collect();
                copie[i] = nl;
                v.push(copie.join("\n"));
            }
        }
    }
    v
}

fn hacher(x: u64) -> u64 {
    let mut z = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Fabrique `n` exercices « retrouver le bug » à partir d'exercices MBPP (avec leur
/// solution de référence) d'une même partie. Chaque fichier réunit `taille` fonctions.
/// `graine` fixe le résultat (banc : toujours la même ; entraînement : change chaque nuit).
/// Un exercice sur deux montre le test qui échoue (débogage), l'autre non (lecture pure).
pub fn generer_bugs(
    sources: &[Exercice],
    verif: &dyn Verificateur,
    n: usize,
    taille: usize,
    graine: u64,
) -> Result<Vec<Exercice>> {
    let pool: Vec<&Exercice> = sources
        .iter()
        .filter(|e| {
            e.source == Source::Mbpp
                && e.genre == Genre::Ecrire
                && !e.solution.trim().is_empty()
                && !fonctions(&e.solution).is_empty()
        })
        .collect();
    if pool.len() < taille || taille == 0 {
        return Ok(Vec::new());
    }
    let limite = Duration::from_secs(20);
    let mut v = Vec::new();
    let mut essai = 0u64;
    while v.len() < n && essai < (n as u64) * 6 {
        essai += 1;
        let h = hacher(graine ^ (essai << 20));
        // Choix des fonctions : sans nom en double.
        let mut noms = HashSet::new();
        let mut choisis: Vec<&Exercice> = Vec::new();
        let mut k = 0u64;
        while choisis.len() < taille && k < (taille as u64) * 4 {
            let e = pool[(hacher(h ^ k) % pool.len() as u64) as usize];
            k += 1;
            let f = fonctions(&e.solution);
            if f.iter().any(|x| noms.contains(x)) || choisis.iter().any(|c| c.id == e.id) {
                continue;
            }
            noms.extend(f);
            choisis.push(e);
        }
        if choisis.len() < taille {
            continue;
        }
        let fichier = choisis
            .iter()
            .map(|e| e.solution.trim_end().to_owned())
            .collect::<Vec<_>>()
            .join("\n\n\n");
        let tests = choisis
            .iter()
            .map(|e| format!("{}\n{}", e.preparation, e.tests))
            .collect::<Vec<_>>()
            .join("\n");
        let programme = |f: &str| format!("{f}\n\n{tests}\n");
        if !verif
            .executer(Langage::Python, &programme(&fichier), limite)?
            .reussi
        {
            continue;
        }
        // Fonction abîmée et mutation : la première qui fait échouer les tests.
        let victime = &choisis[(h % choisis.len() as u64) as usize];
        let nom = fonctions(&victime.solution)[0].clone();
        let lignes: Vec<&str> = fichier.lines().collect();
        let Some((d, f)) = bloc(&lignes, &nom) else {
            continue;
        };
        let originale = lignes[d..f].join("\n");
        let mut candidates = mutations(&originale);
        if candidates.is_empty() {
            continue;
        }
        let decalage = (h >> 8) as usize % candidates.len();
        candidates.rotate_left(decalage);
        for m in candidates.into_iter().take(4) {
            let mut nouv: Vec<&str> = lignes[..d].to_vec();
            nouv.extend(m.lines());
            nouv.extend_from_slice(&lignes[f..]);
            let abime = nouv.join("\n");
            let issue = verif.executer(Langage::Python, &programme(&abime), limite)?;
            if issue.reussi {
                continue;
            }
            let montrer = v.len() % 2 == 1;
            v.push(Exercice {
                id: format!("bug-{}-{:x}", choisis.len(), h & 0xffff_ffff),
                source: Source::Genere,
                langage: Langage::Python,
                genre: Genre::TrouverBug,
                solution: String::new(),
                partie: victime.partie,
                enonce: nom.clone(),
                entete: abime,
                preparation: String::new(),
                tests: tests.clone(),
                exemple_test: if montrer {
                    issue
                        .erreur
                        .lines()
                        .rev()
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or("")
                        .to_owned()
                } else {
                    String::new()
                },
            });
            break;
        }
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FICHIER: &str = "import math\n\ndef a(x):\n    return x + 1\n\n\ndef b(x):\n    if x < 3:\n        return 0\n    return x\n\nY = 2\n";

    #[test]
    fn remplacement() {
        let r = remplacer_fonction(FICHIER, "def b(x):\n    return 42\n").unwrap();
        assert!(r.contains("def b(x):\n    return 42\n\nY = 2"));
        assert!(r.contains("def a(x):\n    return x + 1"));
        // Fichier entier renvoyé : pris tel quel.
        let tout = "def a(x):\n    return 0\ndef b(x):\n    return 1\n";
        assert_eq!(remplacer_fonction(FICHIER, tout).unwrap(), tout);
        assert!(remplacer_fonction(FICHIER, "x = 1").is_none());
    }

    #[test]
    fn mutations_du_corps_seulement() {
        let m = mutations("def b(x):\n    if x < 3:\n        return 0\n    return x");
        assert!(m.iter().any(|v| v.contains("x <= 3")));
        assert!(m.iter().all(|v| v.starts_with("def b(x):")));
    }

    #[test]
    fn cruxeval() {
        let v = charger_cruxeval(r#"{"code": "def f(x):\n    return x * 2", "input": "3", "output": "6", "id": "sample_1"}"#).unwrap();
        assert_eq!(v[0].partie, Partie::Entrainement);
        let p = v[0].programme("```python\n6\n```");
        assert!(p.contains("__ast.literal_eval(\"6\")"), "{p}");
        assert!(p.ends_with("assert f(3) == __prediction, 'mauvaise prédiction'\n"));
        let p = v[0].programme("f(3) == 6");
        assert!(p.contains("literal_eval(\"6\")"));
        // Recopier l'appel n'est pas une valeur : `literal_eval` le refusera.
        let p = v[0].programme("f(3)");
        assert!(p.contains("literal_eval(\"f(3)\")"));
    }
}
