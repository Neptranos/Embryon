//! Compte rendu lisible d'un examen, et comparaison de deux examens.

use std::collections::HashMap;
use std::fmt::Write;

use crate::banque::{Domaine, Famille};
use crate::examen::{Conditions, Examen, Resultat};
use crate::stats;

fn pct(x: f64) -> String {
    format!("{:.0} %", x * 100.0)
}

fn duree(s: f64) -> String {
    let m = (s / 60.0).round() as u64;
    if m >= 60 {
        format!("{} h {:02}", m / 60, m % 60)
    } else {
        format!("{m} min")
    }
}

fn ligne(s: &mut String, nom: &str, v: &[&Resultat]) {
    let notees: Vec<_> = v.iter().filter_map(|r| r.reussi).collect();
    let ok = notees.iter().filter(|r| **r).count();
    let (a, b) = stats::wilson(ok, notees.len());
    let _ = writeln!(
        s,
        "| {nom} | {ok} / {} | {} | {} à {} |",
        notees.len(),
        pct(ok as f64 / notees.len().max(1) as f64),
        pct(a),
        pct(b)
    );
}

fn part_coupee<'a>(v: impl Iterator<Item = &'a Resultat>) -> (usize, usize) {
    v.fold((0, 0), |(c, n), r| (c + usize::from(r.coupee), n + 1))
}

/// Réponses coupées par la limite, par famille : « 5 sur 25 en concours ».
fn detail_coupees(v: &[&Resultat]) -> String {
    let l: Vec<String> = Famille::TOUTES
        .into_iter()
        .filter_map(|f| {
            let (c, n) = part_coupee(v.iter().copied().filter(|r| r.famille == f.id()));
            (c > 0).then(|| format!("{c} sur {n} en {}", f.id()))
        })
        .collect();
    if l.is_empty() {
        "aucune".into()
    } else {
        l.join(", ")
    }
}

fn conditions(c: &Conditions) -> String {
    let reflexion = match c.reflexion {
        0 => "réponse directe".to_owned(),
        n => format!("réflexion jusqu'à {n} jetons"),
    };
    format!(
        "{}, {reflexion}, contexte de {} jetons, température {}",
        c.moteur, c.contexte, c.temperature
    )
}

/// Rapport d'un examen (Markdown).
pub fn rediger(e: &Examen, absences: &[String]) -> String {
    let mut s = format!(
        "# Examen d'Embryon du {}\n\nModèle : {}\n\nConditions : {}\n\n\
         | Épreuve | Réussies | Note | Vraie valeur probable (95 %) |\n|---|---|---|---|\n",
        e.entete.date,
        e.entete.modele,
        conditions(&e.entete.conditions)
    );
    for f in Famille::TOUTES {
        let v: Vec<_> = e.famille(f).collect();
        if !v.is_empty() {
            ligne(&mut s, f.nom(), &v);
        }
    }
    let code: Vec<_> = e
        .resultats
        .iter()
        .filter(|r| Famille::depuis_id(&r.famille).is_some_and(Famille::code))
        .collect();
    let tout: Vec<_> = e.resultats.iter().collect();
    ligne(&mut s, "**Tout le code**", &code);
    ligne(&mut s, "**Ensemble**", &tout);

    let concours: Vec<_> = e.famille(Famille::Concours).collect();
    if !concours.is_empty() {
        s.push_str(
            "\n## Concours, par difficulté (cote Codeforces)\n\n\
             | Cote | Réussies | Note | Vraie valeur probable (95 %) |\n|---|---|---|---|\n",
        );
        for (a, b, nom) in [
            (0, 1200, "moins de 1200 (débutant)"),
            (1200, 1600, "1200 à 1599 (confirmé)"),
            (1600, 2000, "1600 à 1999 (expert)"),
            (2000, 2400, "2000 à 2399 (maître)"),
            (2400, 9999, "2400 et plus (grand maître)"),
        ] {
            let v: Vec<_> = concours
                .iter()
                .copied()
                .filter(|r| (a..b).contains(&r.niveau))
                .collect();
            if !v.is_empty() {
                ligne(&mut s, nom, &v);
            }
        }
    }

    let jetons: usize = tout.iter().map(|r| r.jetons).sum();
    let temps: f64 = tout.iter().map(|r| r.duree).sum();
    let coupees = tout.iter().filter(|r| r.coupee).count();
    let part = coupees as f64 / tout.len().max(1) as f64;
    let triches: Vec<_> = tout.iter().filter(|r| r.triche).collect();
    let _ = writeln!(
        s,
        "\n- Temps de réponse : {} pour {} jetons ({:.0} par seconde).\n\
         - Réponses coupées par la limite de longueur : {coupees} ({}) ; {}.\n\
         - Contournements des tests : {}.\n\
         - Comparé à un autre passage du même examen, un écart se voit à partir de {:.1} points \
         environ (si une épreuve sur cinq change de résultat).",
        duree(temps),
        jetons,
        jetons as f64 / temps.max(1e-9),
        pct(part),
        detail_coupees(&tout),
        triches.len(),
        stats::ecart_detectable(tout.len(), 0.2) * 100.0
    );
    for t in triches.iter().take(10) {
        let _ = writeln!(s, "  - {} : {}", t.id, t.raison);
    }
    if !absences.is_empty() {
        s.push_str("\n## Non mesuré\n\n");
        for a in absences {
            let _ = writeln!(s, "- {a}");
        }
    }
    s
}

type Paire<'a> = (&'a Resultat, &'a Resultat);

/// Les trois questions qui départagent deux modèles : le plus rapide, le plus rapide et
/// précis, le plus polyvalent. Chaque écart porte son incertitude.
fn departager(communes: &[Paire<'_>]) -> String {
    let domaine = |p: &Paire<'_>| Famille::depuis_id(&p.1.famille).map(Famille::domaine);
    let juste = |r: &Resultat| f64::from(u8::from(r.reussi == Some(true)));
    // Le lecteur d'images tourne ici sur le processeur : ses questions ne disent rien de la
    // vitesse sur la carte.
    let chrono = vec![communes
        .iter()
        .copied()
        .filter(|p| domaine(p) != Some(Domaine::Images) && p.0.duree > 0.0 && p.1.duree > 0.0)
        .collect::<Vec<_>>()];
    let par_domaine: Vec<(Domaine, Vec<Paire<'_>>)> = Domaine::TOUS
        .into_iter()
        .map(|d| {
            let v = communes.iter().copied().filter(|p| domaine(p) == Some(d));
            (d, v.collect::<Vec<_>>())
        })
        .filter(|(_, v)| !v.is_empty())
        .collect();
    let somme =
        |v: &[&Paire<'_>], f: &dyn Fn(&Paire<'_>) -> f64| v.iter().map(|p| f(p)).sum::<f64>();
    let verdict = |(bas, haut): (f64, f64), neutre: f64| {
        if bas > neutre {
            "**B, établi**"
        } else if haut < neutre {
            "**A, établi**"
        } else {
            "pas départagés"
        }
    };
    let refs = |g: &[Vec<Paire<'_>>], f: &dyn Fn(&[Vec<&Paire<'_>>]) -> f64| {
        f(&g.iter().map(|v| v.iter().collect()).collect::<Vec<_>>())
    };
    let mut s = String::from(
        "\n## Lequel choisir ?\n\n| Question | A | B | Écart (incertitude à 95 %) | Verdict |\n\
         |---|---|---|---|---|\n",
    );
    if !chrono[0].is_empty() {
        let tout: Vec<&Paire<'_>> = chrono[0].iter().collect();
        let n = tout.len() as f64;
        let (ta, tb) = (somme(&tout, &|p| p.0.duree), somme(&tout, &|p| p.1.duree));
        let rapide =
            |g: &[Vec<&Paire<'_>>]| somme(&g[0], &|p| p.0.duree) / somme(&g[0], &|p| p.1.duree);
        let i = stats::reechantillonner(&chrono, rapide);
        let _ = writeln!(
            s,
            "| Le plus rapide (temps par réponse) | {:.0} s | {:.0} s | B va {:.2} fois aussi \
             vite ({:.2} à {:.2}) | {} |",
            ta / n,
            tb / n,
            refs(&chrono, &rapide),
            i.0,
            i.1,
            verdict(i, 1.0)
        );
        let (ja, jb) = (
            somme(&tout, &|p| juste(p.0)) / ta * 3600.0,
            somme(&tout, &|p| juste(p.1)) / tb * 3600.0,
        );
        let efficace = |g: &[Vec<&Paire<'_>>]| {
            (somme(&g[0], &|p| juste(p.1)) / somme(&g[0], &|p| p.1.duree))
                / (somme(&g[0], &|p| juste(p.0)) / somme(&g[0], &|p| p.0.duree))
        };
        let i = stats::reechantillonner(&chrono, efficace);
        let _ = writeln!(
            s,
            "| Le plus rapide et précis (bonnes réponses par heure) | {ja:.0} | {jb:.0} | {} | {} |",
            if ja > 0.0 {
                format!("B en donne {:.2} fois autant ({:.2} à {:.2})", jb / ja, i.0, i.1)
            } else {
                "A n'en donne aucune".into()
            },
            verdict(i, 1.0)
        );
    }
    let groupes: Vec<Vec<Paire<'_>>> = par_domaine.iter().map(|(_, v)| v.clone()).collect();
    if !groupes.is_empty() {
        let moyenne = |g: &[Vec<&Paire<'_>>], f: &dyn Fn(&Paire<'_>) -> f64| {
            g.iter().map(|v| somme(v, f) / v.len() as f64).sum::<f64>() / g.len() as f64
        };
        let ecart = |g: &[Vec<&Paire<'_>>]| moyenne(g, &|p| juste(p.1) - juste(p.0));
        let i = stats::reechantillonner(&groupes, ecart);
        let _ = writeln!(
            s,
            "| Le plus polyvalent (moyenne des {} domaines) | {} | {} | {:+.1} pts ({:+.1} à \
             {:+.1}) | {} |",
            groupes.len(),
            pct(refs(&groupes, &|g| moyenne(g, &|p| juste(p.0)))),
            pct(refs(&groupes, &|g| moyenne(g, &|p| juste(p.1)))),
            refs(&groupes, &ecart) * 100.0,
            i.0 * 100.0,
            i.1 * 100.0,
            verdict(i, 0.0)
        );
        let notes = |cote: &dyn Fn(&Paire<'_>) -> f64| {
            let v: Vec<(Domaine, f64)> = par_domaine
                .iter()
                .map(|(d, v)| (*d, v.iter().map(cote).sum::<f64>() / v.len() as f64))
                .collect();
            let faible = v.iter().min_by(|a, b| a.1.total_cmp(&b.1));
            let liste: Vec<String> = v
                .iter()
                .map(|(d, x)| format!("{} {}", d.nom(), pct(*x)))
                .collect();
            format!(
                "{} (le plus faible : {})",
                liste.join(", "),
                faible.map_or("?", |f| f.0.nom())
            )
        };
        let _ = writeln!(
            s,
            "\nPar domaine :\n\n- A : {}.\n- B : {}.",
            notes(&|p| juste(p.0)),
            notes(&|p| juste(p.1))
        );
        let absents: Vec<&str> = Domaine::TOUS
            .into_iter()
            .filter(|d| !par_domaine.iter().any(|(x, _)| x == d))
            .map(Domaine::nom)
            .collect();
        if !absents.is_empty() {
            let _ = writeln!(s, "- Non mesuré : {}.", absents.join(", "));
        }
    }
    let (a, b): (Vec<&Resultat>, Vec<&Resultat>) = communes.iter().copied().unzip();
    let (ca, n) = part_coupee(a.iter().copied());
    let (cb, _) = part_coupee(b.iter().copied());
    let taux = |c: usize| c as f64 / n.max(1) as f64;
    let _ = writeln!(
        s,
        "\nRéponses coupées par la limite de longueur :\n\n- A : {ca} sur {n}, soit {} ({}).\n\
         - B : {cb} sur {n}, soit {} ({}).",
        pct(taux(ca)),
        detail_coupees(&a),
        pct(taux(cb)),
        detail_coupees(&b)
    );
    if taux(ca).max(taux(cb)) > 0.1 {
        s.push_str(
            "\n**Plus d'une réponse sur dix est coupée : les notes mesurent aussi la limite. \
             Refaire les familles touchées avec un `--reflexion` plus grand.**\n",
        );
    }
    s.push_str(
        "\n« Établi » : l'incertitude ne laisse pas de place à l'égalité. « Pas départagés » : \
         il faudrait plus de questions, ou les deux se valent. La vitesse ne compte pas les \
         questions en images.\n\n## Détail\n",
    );
    s
}

/// Compare deux passages, épreuve par épreuve (seules les épreuves communes comptent) :
/// le même modèle avant et après un changement, ou deux modèles.
pub fn comparer(a: &Examen, b: &Examen) -> String {
    let premiers: HashMap<&str, &Resultat> =
        a.resultats.iter().map(|r| (r.id.as_str(), r)).collect();
    let communes: Vec<(&Resultat, &Resultat)> = b
        .resultats
        .iter()
        .filter_map(|r| Some((*premiers.get(r.id.as_str())?, r)))
        .filter(|(x, y)| x.reussi.is_some() && y.reussi.is_some())
        .collect();
    let paires = |f: Option<Famille>| -> Vec<(bool, bool)> {
        communes
            .iter()
            .filter(|(_, r)| f.is_none_or(|f| r.famille == f.id()))
            .filter_map(|(x, y)| Some((x.reussi?, y.reussi?)))
            .collect()
    };
    let mut lignes: Vec<(String, stats::Comparaison)> = Vec::new();
    for f in Famille::TOUTES {
        let p = paires(Some(f));
        if !p.is_empty() {
            lignes.push((f.nom().to_owned(), stats::comparer(&p)));
        }
    }
    if lignes.is_empty() {
        return "Ces deux examens n'ont aucune épreuve en commun.\n".into();
    }
    // Les familles se partagent le risque d'erreur ; l'ensemble est la question principale.
    let etablis = stats::holm(&lignes.iter().map(|(_, c)| c.p).collect::<Vec<_>>());
    let tout = stats::comparer(&paires(None));
    let mut s = format!(
        "# Comparaison sur {} épreuves communes\n\n- A : {} ({})\n- B : {} ({})\n",
        communes.len(),
        a.entete.modele,
        a.entete.date,
        b.entete.modele,
        b.entete.date
    );
    let (ca, cb) = (&a.entete.conditions, &b.entete.conditions);
    if ca == cb {
        let _ = writeln!(s, "- Mêmes conditions : {}", conditions(ca));
    } else {
        let _ = writeln!(
            s,
            "- **Conditions différentes, écart à prendre avec prudence.** A : {}. B : {}.",
            conditions(ca),
            conditions(cb)
        );
    }
    s.push_str(&departager(&communes));
    s.push_str(
        "\n| Épreuve | A | B | Écart (B − A) | Vrai écart probable (95 %) | \
         Gagnées / perdues par B | Verdict |\n|---|---|---|---|---|---|---|\n",
    );
    let mut ecrire = |nom: &str, p: &[(bool, bool)], c: &stats::Comparaison, etabli: bool| {
        let n = p.len() as f64;
        let _ = writeln!(
            s,
            "| {nom} | {} | {} | {:+.1} pts | {:+.1} à {:+.1} | {} / {} | {} |",
            pct(p.iter().filter(|x| x.0).count() as f64 / n),
            pct(p.iter().filter(|x| x.1).count() as f64 / n),
            c.ecart * 100.0,
            c.intervalle.0 * 100.0,
            c.intervalle.1 * 100.0,
            c.gagnees,
            c.perdues,
            match (etabli, c.ecart > 0.0) {
                (true, true) => "B meilleur, établi",
                (true, false) => "A meilleur, établi",
                (false, _) => "pas de différence établie",
            }
        );
    };
    for ((nom, c), (etabli, f)) in lignes.iter().zip(
        etablis.into_iter().zip(
            Famille::TOUTES
                .into_iter()
                .filter(|f| !paires(Some(*f)).is_empty()),
        ),
    ) {
        ecrire(nom, &paires(Some(f)), c, etabli);
    }
    ecrire("**Ensemble**", &paires(None), &tout, tout.p <= 0.05);

    let vitesse = |v: &mut dyn Iterator<Item = &Resultat>| {
        let (mut n, mut jetons, mut temps, mut ecriture, mut coupees) =
            (0usize, 0usize, 0.0, 0.0, 0usize);
        for r in v {
            n += 1;
            jetons += r.jetons;
            temps += r.duree;
            ecriture += r.duree - r.lecture;
            coupees += usize::from(r.coupee);
        }
        format!(
            "{:.0} s par question, {:.0} jetons par seconde, {} jetons par question, {coupees} \
             réponses coupées par la limite de longueur",
            temps / n.max(1) as f64,
            jetons as f64 / f64::max(ecriture, 1e-9),
            jetons / n.max(1)
        )
    };
    let _ = writeln!(
        s,
        "\n- A : {}.\n- B : {}.",
        vitesse(&mut communes.iter().map(|x| x.0)),
        vitesse(&mut communes.iter().map(|x| x.1))
    );
    s
}
