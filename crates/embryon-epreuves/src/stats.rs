//! Séparer un vrai progrès du hasard.
//!
//! Deux passages du **même** examen se comparent épreuve par épreuve (données appariées) :
//! seules comptent celles dont le résultat change. Le test exact de McNemar dit si ce
//! changement peut venir du hasard. C'est bien plus sensible que comparer deux moyennes.

/// Quantile à 97,5 % de la loi normale (intervalle à 95 %).
const Z: f64 = 1.959_964;

/// Intervalle de Wilson à 95 % pour `ok` réussites sur `n`.
pub fn wilson(ok: usize, n: usize) -> (f64, f64) {
    if n == 0 {
        return (0.0, 1.0);
    }
    let (n, p) = (n as f64, ok as f64 / n as f64);
    let d = 1.0 + Z * Z / n;
    let c = p + Z * Z / (2.0 * n);
    let e = Z * (p * (1.0 - p) / n + Z * Z / (4.0 * n * n)).sqrt();
    (((c - e) / d).max(0.0), ((c + e) / d).min(1.0))
}

fn ln_factorielle(n: usize) -> f64 {
    (2..=n).map(|i| (i as f64).ln()).sum()
}

/// Test exact de McNemar (bilatéral) : `gagnees` épreuves passées de ratées à réussies,
/// `perdues` l'inverse. Renvoie la probabilité d'un écart au moins aussi grand par hasard.
pub fn mcnemar(gagnees: usize, perdues: usize) -> f64 {
    let n = gagnees + perdues;
    if n == 0 {
        return 1.0;
    }
    let k = gagnees.min(perdues);
    let ln_n = ln_factorielle(n);
    let queue: f64 = (0..=k)
        .map(|i| {
            (ln_n - ln_factorielle(i) - ln_factorielle(n - i) - n as f64 * std::f64::consts::LN_2)
                .exp()
        })
        .sum();
    (2.0 * queue).min(1.0)
}

/// Comparaison appariée de deux examens.
#[derive(Debug, Clone, PartialEq)]
pub struct Comparaison {
    pub n: usize,
    pub gagnees: usize,
    pub perdues: usize,
    /// Probabilité que l'écart vienne du hasard.
    pub p: f64,
    /// Écart (points, 0,05 = 5 points) et son intervalle à 95 %.
    pub ecart: f64,
    pub intervalle: (f64, f64),
}

/// Compare des résultats appariés (avant, après).
pub fn comparer(paires: &[(bool, bool)]) -> Comparaison {
    let n = paires.len();
    let gagnees = paires.iter().filter(|(a, b)| !a && *b).count();
    let perdues = paires.iter().filter(|(a, b)| *a && !b).count();
    let (g, d, m) = (gagnees as f64, perdues as f64, n.max(1) as f64);
    let ecart = (g - d) / m;
    // Variance de l'écart apparié ; +0,5 évite un intervalle nul quand rien ne change.
    let var = ((g + d + 0.5) - (g - d) * (g - d) / m).max(0.0) / (m * m);
    let e = Z * var.sqrt();
    Comparaison {
        n,
        gagnees,
        perdues,
        p: mcnemar(gagnees, perdues),
        ecart,
        intervalle: ((ecart - e).max(-1.0), (ecart + e).min(1.0)),
    }
}

/// Plus petit écart qu'un examen apparié de `n` épreuves détecte 8 fois sur 10 (seuil
/// 5 %), si une part `instables` des épreuves change de résultat entre deux versions.
pub fn ecart_detectable(n: usize, instables: f64) -> f64 {
    if n == 0 {
        return 1.0;
    }
    ((Z + 0.841_621) * (instables / n as f64).sqrt()).min(1.0)
}

/// Correction de Holm : garde le risque total sous 5 % quand on compare plusieurs familles.
/// Renvoie, dans l'ordre d'entrée, si chaque résultat est établi.
pub fn holm(p: &[f64]) -> Vec<bool> {
    let mut ordre: Vec<usize> = (0..p.len()).collect();
    ordre.sort_by(|&a, &b| p[a].total_cmp(&p[b]));
    let mut v = vec![false; p.len()];
    for (rang, &i) in ordre.iter().enumerate() {
        if p[i] > 0.05 / (p.len() - rang) as f64 {
            break;
        }
        v[i] = true;
    }
    v
}

/// Intervalle à 95 % d'une mesure calculée sur `groupes`, par rééchantillonnage : la mesure
/// est refaite 2 000 fois sur des questions retirées au sort dans chaque groupe. Sert aux
/// mesures sans formule simple (rapport de vitesses, moyenne de domaines). Le tirage est
/// toujours le même, donc le rapport aussi.
pub fn reechantillonner<T>(groupes: &[Vec<T>], mesure: impl Fn(&[Vec<&T>]) -> f64) -> (f64, f64) {
    const TIRAGES: usize = 2000;
    let mut etat = 0x9e37_79b9_7f4a_7c15u64;
    let mut hasard = |n: usize| {
        // SplitMix64.
        etat = etat.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = etat;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % n as u64) as usize
    };
    let mut v: Vec<f64> = (0..TIRAGES)
        .map(|_| {
            let tirage: Vec<Vec<&T>> = groupes
                .iter()
                .map(|g| (0..g.len()).map(|_| &g[hasard(g.len())]).collect())
                .collect();
            mesure(&tirage)
        })
        .filter(|x| x.is_finite())
        .collect();
    if v.is_empty() {
        return (f64::NEG_INFINITY, f64::INFINITY);
    }
    v.sort_by(f64::total_cmp);
    let rang = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
    (rang(0.025), rang(0.975))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valeurs_connues() {
        // Wilson 8/10 : (0,490 ; 0,943).
        let (a, b) = wilson(8, 10);
        assert!((a - 0.4902).abs() < 1e-3 && (b - 0.9433).abs() < 1e-3);
        // McNemar exact 10 contre 2 : p = 0,0386.
        assert!((mcnemar(10, 2) - 0.03857).abs() < 1e-4);
        assert_eq!(mcnemar(0, 0), 1.0);
        assert_eq!(mcnemar(5, 5), 1.0);
        // Grands nombres : pas de dépassement.
        assert!(mcnemar(1500, 900) < 1e-10);
    }

    #[test]
    fn une_epreuve_sur_80_ne_prouve_rien() {
        // Le banc de la nuit gardait une version pour 1 point de mieux sur 80 exercices.
        let mut v = vec![(true, true); 40];
        v.extend(vec![(false, false); 39]);
        v.push((false, true));
        assert_eq!(comparer(&v).p, 1.0);
        assert!(ecart_detectable(80, 0.2) > 0.13);
        assert!(ecart_detectable(900, 0.2) < 0.05);
    }

    #[test]
    fn comparaison() {
        let mut v = vec![(false, true); 30];
        v.extend(vec![(true, false); 5]);
        v.extend(vec![(true, true); 65]);
        let c = comparer(&v);
        assert!((c.ecart - 0.25).abs() < 1e-9 && c.p < 0.001);
        assert!(c.intervalle.0 > 0.1 && c.intervalle.1 < 0.4);
    }

    #[test]
    fn reechantillonnage() {
        // Moyenne de 100 valeurs 0/1 à moitié : écart type 0,05, donc environ 0,40 à 0,60.
        let g = vec![(0..100).map(|i| f64::from(i % 2)).collect::<Vec<_>>()];
        let moyenne = |g: &[Vec<&f64>]| g[0].iter().copied().sum::<f64>() / g[0].len() as f64;
        let (a, b) = reechantillonner(&g, moyenne);
        assert!(
            (a - 0.40).abs() < 0.03 && (b - 0.60).abs() < 0.03,
            "{a} {b}"
        );
        assert_eq!((a, b), reechantillonner(&g, moyenne));
    }

    #[test]
    fn correction_de_holm() {
        assert_eq!(holm(&[0.01, 0.04, 0.03]), vec![true, false, false]);
        assert_eq!(holm(&[0.001, 0.02, 0.04]), vec![true, true, true]);
    }
}
