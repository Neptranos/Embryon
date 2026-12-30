//! Ses propres sons reviennent-ils comme des paroles ? Enceintes et micro simulés, vrais
//! modèles d'écoute.
//!
//! `cargo run --release -p embryon-voice --example echo -- <dossier des modèles de voix>`
//! (avec `SANS=1` : sans la reconnaissance de son écho)
use embryon_voice::aec::EchoCanceller;
use embryon_voice::filtered::FilteredResampler as Resampler;
use embryon_voice::sons::{rendre, Geste, Note, Timbre};
use embryon_voice::{Heard, Listener, Synthesizer, VoiceConfig, SAMPLE_RATE};

fn hasard(g: &mut u32) -> f32 {
    *g ^= *g << 13;
    *g ^= *g >> 17;
    *g ^= *g << 5;
    *g as f32 / u32::MAX as f32
}

/// Un geste comme elle en invente : 2 à 5 notes, glissées, parfois en voyelles ou soufflées.
fn inventer(g: &mut u32) -> Geste {
    let notes = (0..2 + (hasard(g) * 4.0) as usize)
        .map(|_| {
            let hz = 180.0 + 700.0 * hasard(g);
            Note {
                hz,
                vers_hz: (hasard(g) < 0.6).then(|| hz * (0.6 + 0.9 * hasard(g))),
                duree: 0.15 + 0.5 * hasard(g),
                vibrato: 0.03 * hasard(g),
                attaque: 0.05,
                relache: 0.12,
                silence_apres: 0.1 * hasard(g),
                timbre: Timbre {
                    harmoniques: vec![1.0, 0.5 * hasard(g), 0.4 * hasard(g), 0.2 * hasard(g)],
                    souffle: 0.4 * hasard(g),
                    formants: if hasard(g) < 0.5 {
                        vec![
                            (300.0 + 500.0 * hasard(g), 1.0),
                            (900.0 + 1400.0 * hasard(g), 0.6),
                        ]
                    } else {
                        Vec::new()
                    },
                    ..Default::default()
                },
                ..Default::default()
            }
        })
        .collect();
    Geste {
        notes,
        echo: 0.5 * hasard(g),
    }
}

fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let v = VoiceConfig {
        models_dir: a[1].clone().into(),
        en_cours: true,
        ..Default::default()
    };
    let mut listener = Listener::load(&v, None)?;
    let mut voix = Synthesizer::load(&VoiceConfig {
        moteur: "supertonic".into(),
        ..v.clone()
    })?;
    voix.set_voice(6);
    let sr = SAMPLE_RATE as usize;
    let mut dites = Vec::new();
    // `DEBUT=1` : le premier mot de ce qu'il dit par-dessus un son est-il entendu ?
    let debuts = std::env::var_os("DEBUT").is_some();
    for t in if debuts {
        [
            "Attends, fais plutôt un résumé en une phrase.",
            "Fais plutôt un résumé en une phrase.",
            "Dis-moi quelle heure il est.",
        ]
    } else {
        [
            "Non, attends un peu.",
            "Oui, j'aime bien.",
            "Et toi, qu'est-ce que tu vois ?",
        ]
    } {
        let s = voix.speak(t)?;
        let mut son = Resampler::new(s.sample_rate, SAMPLE_RATE as u32).process(&s.samples, true);
        // `PAUSE=1` : « Attends », un silence, puis la suite.
        if std::env::var_os("PAUSE").is_some() {
            let a = voix.speak("Attends.")?;
            let mut v = Resampler::new(a.sample_rate, sr as u32).process(&a.samples, true);
            v.extend(vec![0.0; sr * 7 / 10]);
            v.append(&mut son);
            son = v;
        }
        dites.push(son);
    }
    for (force, gain, retard_ms) in [
        (0.0, 0.15, 60),
        (0.0, 0.15, 250),
        (0.0, 0.5, 60),
        (0.0, 0.5, 250),
        (0.6, 0.0, 60),
        (0.6, 0.15, 60),
        (0.6, 0.15, 250),
        (0.6, 0.5, 250),
        (0.2, 0.15, 250),
        (0.2, 0.5, 250),
        (0.2, 0.5, 60),
    ] {
        let parle = force > 0.0;
        if debuts && (!parle || (std::env::var_os("PAUSE").is_some() && gain != 0.15)) {
            continue;
        }
        let mut g = 7u32;
        let (mut paroles, mut coupures, mut textes) = (0, 0, Vec::new());
        let mut sons = 0;
        let mut aec = EchoCanceller::new();
        let (mut grave, mut salle) = (0.0f32, std::collections::VecDeque::from(vec![0.0f32; 4096]));
        let mut ligne = std::collections::VecDeque::from(vec![0.0f32; sr * retard_ms / 1000]);
        for n in 0..24 {
            let son = Resampler::new(24_000, SAMPLE_RATE as u32)
                .process(&rendre(&inventer(&mut g)), true);
            sons += 1;
            let il_dit: &[f32] = if parle { &dites[n % 3] } else { &[] };
            // Il commence pendant le son.
            let debut = sr / 2;
            let (mut lu, mut t, mut suspendue, mut arret) = (0, 0, false, false);
            let fin = son.len().max(debut + il_dit.len()) + 3 * sr;
            while t < fin {
                let joue = lu < son.len() && !arret;
                let pas = sr / 50;
                let rendu: Vec<f32> = (0..pas)
                    .map(|i| {
                        if suspendue || !joue {
                            0.0
                        } else {
                            son.get(lu + i).copied().unwrap_or(0.0)
                        }
                    })
                    .collect();
                if joue && !suspendue {
                    lu += pas;
                }
                let micro: Vec<f32> = rendu
                    .iter()
                    .enumerate()
                    .map(|(i, x)| {
                        ligne.push_back(*x);
                        let direct = ligne.pop_front().unwrap_or(0.0);
                        // Une vraie pièce : petites enceintes sans graves, murs qui renvoient.
                        let sans_graves = direct - grave;
                        grave += 0.12 * (direct - grave);
                        let murs: f32 = [(337, 0.45), (811, 0.35), (1507, 0.3), (2903, 0.25)]
                            .iter()
                            .map(|(d, f)| f * salle[salle.len() - d])
                            .sum();
                        salle.push_back(sans_graves + 0.7 * murs);
                        salle.pop_front();
                        let e = salle[salle.len() - 1] * gain;
                        let v = (t + i)
                            .checked_sub(debut)
                            .and_then(|k| il_dit.get(k))
                            .map_or(0.0, |x| x * force);
                        e + v + (hasard(&mut g) - 0.5) * 1e-3
                    })
                    .collect();
                aec.push_render(&rendu);
                if std::env::var_os("SANS").is_none() {
                    listener.entendre_brut(&rendu, &micro);
                }
                let net = aec.process_capture(&micro);
                t += pas;
                for h in listener.feed(&net, joue) {
                    match h {
                        Heard::Suspendre => suspendue = true,
                        Heard::Reprendre => {
                            suspendue = false;
                            arret = true;
                        }
                        Heard::BargeIn { .. } => {
                            coupures += 1;
                            suspendue = false;
                            arret = true;
                        }
                        Heard::Speech {
                            text,
                            pendant_lecture,
                            ..
                        } if !text.trim().is_empty() && !pendant_lecture => {
                            paroles += 1;
                            textes.push(text);
                        }
                        _ => {}
                    }
                }
            }
        }
        println!("voix {force}, gain {gain}, retard {retard_ms} ms : {sons} sons, {coupures} coupures, {paroles} paroles");
        let mut t = std::collections::BTreeMap::new();
        textes.iter().for_each(|x| *t.entry(x).or_insert(0) += 1);
        println!("  {t:?}");
    }
    Ok(())
}
