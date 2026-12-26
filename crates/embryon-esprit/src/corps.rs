//! Ce que Jérémie a dit de sa lumière et de ses gestes.
//!
//! L'avatar tient ces deux carnets dans le coffre (`embryon-avatar` : `apprentissage` et
//! `geste`). Ils sont lus à chaque choix d'état d'esprit, donc toujours à jour, sans copie.

use serde::Deserialize;

use crate::facteurs::couper;

#[derive(Deserialize)]
struct Lumiere {
    essais: Vec<Reglage>,
}

#[derive(Deserialize)]
struct Reglage {
    quand: i64,
    reglage: String,
    #[serde(default)]
    contexte: String,
    #[serde(default)]
    avis: Option<String>,
}

#[derive(Deserialize)]
struct Gestes {
    gestes: std::collections::BTreeMap<String, Geste>,
}

#[derive(Deserialize)]
struct Geste {
    #[serde(default)]
    sens: String,
    #[serde(default)]
    avis: Vec<String>,
    #[serde(default)]
    dernier: i64,
}

/// Les `max` réactions les plus récentes, une par ligne (vide s'il n'y en a pas).
pub fn reactions(lumiere: Option<&str>, gestes: Option<&str>, max: usize) -> String {
    let mut v: Vec<(i64, String)> = Vec::new();
    if let Some(l) = lumiere.and_then(|j| serde_json::from_str::<Lumiere>(j).ok()) {
        for e in l.essais {
            if let Some(a) = e.avis {
                let c = if e.contexte.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", e.contexte)
                };
                v.push((e.quand, format!("lumière « {} »{c} : « {a} »", e.reglage)));
            }
        }
    }
    if let Some(g) = gestes.and_then(|j| serde_json::from_str::<Gestes>(j).ok()) {
        for (nom, g) in g.gestes {
            if let Some(a) = g.avis.last() {
                let sens = if g.sens.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", g.sens)
                };
                v.push((g.dernier, format!("geste « {nom} »{sens} : « {a} »")));
            }
        }
    }
    v.sort_by_key(|(q, _)| std::cmp::Reverse(*q));
    v.iter()
        .take(max)
        .map(|(_, t)| format!("- {}\n", couper(t, 200)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use embryon_avatar::apprentissage::{Carnet, Essai};
    use embryon_avatar::geste::{Geste, Repertoire};

    /// Avec les vrais carnets de l'avatar : un changement de format se verrait ici.
    #[test]
    fn lit_les_carnets_de_l_avatar() {
        let essai = |quand, reglage: &str| Essai {
            quand,
            reglage: reglage.into(),
            pourquoi: String::new(),
            contexte: "calme, soir".into(),
            avis: None,
        };
        let mut c = Carnet::default();
        c.noter(essai(1_000, "couleur bleu"));
        assert!(c.avis("j'aime bien ta lumière", 1_010));
        c.noter(essai(2_000, "sans avis"));
        let mut r = Repertoire::default();
        let (g, _) = Geste::lire(r#"[{"x":1,"duree_s":0.4}]"#).unwrap();
        r.garder("coucou", g, "saluer");
        r.fait("coucou", 1_500);
        assert!(r.avis("trop mignon", 1_510, 120));

        let t = reactions(Some(&c.vers_json()), Some(&r.vers_json()), 4);
        let l: Vec<_> = t.lines().collect();
        assert_eq!(l.len(), 2, "{t}");
        assert!(l[0].contains("coucou") && l[0].contains("trop mignon"));
        assert!(l[1].contains("couleur bleu") && l[1].contains("j'aime bien"));
        assert_eq!(reactions(None, Some("abîmé"), 4), "");
    }
}
