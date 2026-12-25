//! Compte rendu lisible d'un examen, et comparaison de deux examens.

use std::collections::HashMap;
use std::fmt::Write;

use crate::banque::Famille;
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
    let triches: Vec<_> = tout.iter().filter(|r| r.triche).collect();
    let _ = writeln!(
        s,
        "\n- Temps de réponse : {} pour {} jetons ({:.0} par seconde).\n\
         - Réponses coupées par la limite de longueur : {coupees}.\n\
         - Contournements des tests : {}.\n\
         - Comparé à un autre passage du même examen, un écart se voit à partir de {:.1} points \
         environ (si une épreuve sur cinq change de résultat).",
        duree(temps),
        jetons,
        jetons as f64 / temps.max(1e-9),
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
        let (mut n, mut jetons, mut temps, mut coupees) = (0usize, 0usize, 0.0, 0usize);
        for r in v {
            n += 1;
            jetons += r.jetons;
            temps += r.duree;
            coupees += usize::from(r.coupee);
        }
        format!(
            "{:.0} s par question, {:.0} jetons par seconde, {} jetons par question, {coupees} \
             réponses coupées par la limite de longueur",
            temps / n.max(1) as f64,
            jetons as f64 / f64::max(temps, 1e-9),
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
