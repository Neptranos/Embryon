//! Test complet de la voix sans micro ni haut-parleur (CI) :
//! des voix de synthèse jouent « l'utilisateur », « une autre personne » et
//! « Embryon elle-même » (écho), et l'on vérifie réveil, demandes, voix
//! étrangère, mise en veille, interruption, et les temps de calcul.

use std::fmt::Write as _;
use std::time::Instant;

use anyhow::{bail, Result};
use clap::Args as ClapArgs;
use embryon_voice::filtered::FilteredResampler as Resampler;
use embryon_voice::text::{levenshtein, normalize};
use embryon_voice::{
    Dialogue, Heard, Listener, Outcome, Synthesizer, VoiceConfig, VoicePrint, SAMPLE_RATE,
};

#[derive(ClapArgs)]
pub struct Args {
    /// Voix de synthèse jouant l'utilisateur.
    #[arg(long, default_value_t = 6)]
    utilisateur: i32,
    /// Voix de synthèse jouant une autre personne.
    #[arg(long, default_value_t = 1)]
    autre: i32,
    /// Dossier où écrire les fichiers audio du test (facultatif).
    #[arg(long)]
    wav: Option<std::path::PathBuf>,
}

struct Report {
    md: String,
    failures: usize,
}

impl Report {
    /// Mesure de vitesse : sur les machines GitHub (2 processeurs lents),
    /// elle est seulement signalée ; sur le PC (ou son runner), elle compte.
    fn perf(&mut self, ok: bool, what: &str) {
        if !ok && std::env::var("RUNNER_ENVIRONMENT").as_deref() == Ok("github-hosted") {
            println!("⚠️ {what} (machine GitHub lente : non bloquant)");
            let _ = writeln!(
                self.md,
                "| ⚠️ | {what} (machine GitHub lente : non bloquant) |"
            );
            return;
        }
        self.check(ok, what);
    }

    fn check(&mut self, ok: bool, what: &str) {
        let mark = if ok { "✅" } else { "❌" };
        println!("{mark} {what}");
        let _ = writeln!(self.md, "| {mark} | {what} |");
        if !ok {
            self.failures += 1;
        }
    }
}

/// Conversation simulée en boucle fermée : quand elle suspend sa phrase, son écho
/// s'arrête aussi, comme en vrai.
struct Conversation {
    /// Coupée avant que l'utilisateur ne parle.
    avant: bool,
    /// Délais depuis le début de la voix : premier silence, puis coupure.
    silence_s: Option<f32>,
    coupee_s: Option<f32>,
    /// Ce que l'écoute a reçu, écho retiré.
    entendu: Vec<f32>,
}

impl Conversation {
    /// Elle dit `reponse` ; `voix` commence 2,5 s plus tard. Le micro capte l'écho à
    /// l'intensité `echo` (0 : casque), 40 ms après.
    fn jouer(l: &mut Listener, reponse: &[f32], voix: &[f32], echo: f32) -> Self {
        let sr = SAMPLE_RATE as usize;
        let pas = sr / 50;
        let mut aec = embryon_voice::aec::EchoCanceller::new();
        let debut_flux = sr * 5 / 2;
        let debut_voix = debut_flux + voix.iter().position(|x| x.abs() > 0.02).unwrap_or(0);
        let mut r = Self {
            avant: false,
            silence_s: None,
            coupee_s: None,
            entendu: Vec::new(),
        };
        let mut ligne = std::collections::VecDeque::from(vec![0.0f32; sr * 4 / 100]);
        let (mut lu, mut t) = (0, 0);
        let mut suspendue = false;
        let mut graine = 1u32;
        let fin = (debut_flux + voix.len()).max(reponse.len()) + 3 * sr;
        while t < fin && r.coupee_s.is_none() && !r.avant {
            let joue = lu < reponse.len();
            let rendu: Vec<f32> = (0..pas)
                .map(|i| {
                    if suspendue {
                        0.0
                    } else {
                        reponse.get(lu + i).copied().unwrap_or(0.0)
                    }
                })
                .collect();
            if !suspendue {
                lu += pas;
            }
            let micro: Vec<f32> = rendu
                .iter()
                .enumerate()
                .map(|(i, x)| {
                    ligne.push_back(*x);
                    let e = ligne.pop_front().unwrap_or(0.0) * echo;
                    let v = (t + i)
                        .checked_sub(debut_flux)
                        .and_then(|k| voix.get(k))
                        .copied()
                        .unwrap_or(0.0);
                    // Souffle léger du micro.
                    graine = graine.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    e + v + (graine as f32 / u32::MAX as f32 - 0.5) * 1e-3
                })
                .collect();
            aec.push_render(&rendu);
            l.entendre_brut(&rendu, &micro);
            let net = aec.process_capture(&micro);
            t += pas;
            let depuis = (t > debut_voix).then(|| (t - debut_voix) as f32 / sr as f32);
            for h in l.feed(&net, joue) {
                match h {
                    Heard::Suspendre => {
                        suspendue = true;
                        r.silence_s = depuis;
                    }
                    Heard::Reprendre => {
                        suspendue = false;
                        r.silence_s = None;
                    }
                    Heard::BargeIn { .. } => match depuis {
                        Some(d) => {
                            r.silence_s.get_or_insert(d);
                            r.coupee_s = Some(d);
                        }
                        None => r.avant = true,
                    },
                    _ => {}
                }
            }
            r.entendu.extend(net);
        }
        l.feed(&vec![0.0; sr], false);
        l.flush();
        r
    }
}

/// Elle prend la parole pendant qu'il parle, dès qu'elle a pu lire quinze mots.
#[derive(Default)]
struct Intervention {
    lue_s: Option<f32>,
    /// Durée dite avant de se taire, s'il a continué.
    coupee_s: Option<f32>,
    phrases: Vec<String>,
}

impl Intervention {
    /// Il dit `voix`, puis `suite` dès qu'elle prend la parole, que ce soit tôt ou tard : la
    /// voix de synthèse place ses pauses au hasard. `cede` : il s'arrête une seconde après.
    fn jouer(l: &mut Listener, voix: &[f32], suite: &[f32], mot: &[f32], cede: bool) -> Self {
        let pas = SAMPLE_RATE as usize / 50;
        let secondes = |n: usize| n as f32 / SAMPLE_RATE as f32;
        let mut r = Self::default();
        // Elle commence une demi-seconde après avoir décidé.
        let mut debut = None;
        let mut suspendue = 0;
        let mut muette = false;
        let fin = voix.len() + suite.len() + mot.len() + 3 * SAMPLE_RATE as usize;
        for t in (0..fin).step_by(pas) {
            let dite = debut.map_or(0, |d| t.saturating_sub(d + suspendue));
            let joue = dite > 0 && dite < mot.len() && r.coupee_s.is_none();
            if joue && muette {
                suspendue += pas;
            }
            let parle = !cede || dite < SAMPLE_RATE as usize;
            let son: Vec<f32> = (t..t + pas)
                .map(|i| match debut {
                    Some(d) if t >= d => suite.get(i - d),
                    _ => voix.get(i),
                })
                .map(|x| x.copied().filter(|_| parle).unwrap_or(0.0))
                .collect();
            for h in l.feed(&son, joue) {
                match h {
                    Heard::EnCours { text } => {
                        if debut.is_none() && text.split_whitespace().count() >= 15 {
                            r.lue_s = Some(secondes(t));
                            l.intervenir();
                            debut = Some(t + SAMPLE_RATE as usize / 2);
                        }
                    }
                    Heard::Suspendre => muette = true,
                    Heard::Reprendre => muette = false,
                    Heard::BargeIn { .. } => r.coupee_s = Some(secondes(dite)),
                    Heard::Speech { text, .. } => r.phrases.push(text),
                    Heard::SpeechStart => {}
                }
            }
        }
        r
    }
}

fn silence(s: f32) -> Vec<f32> {
    vec![0.0; (s * SAMPLE_RATE as f32) as usize]
}

/// La même voix, dite d'une traite : la synthèse place au hasard des pauses de plus d'une
/// demi-seconde, qui finiraient la phrase avant qu'Embryon ait pu intervenir.
fn d_une_traite(voix: &[f32]) -> Vec<f32> {
    let trame = SAMPLE_RATE as usize / 50;
    let mut calmes = 0;
    voix.chunks(trame)
        .filter(|t| {
            let calme = t.iter().map(|x| x * x).sum::<f32>() / (t.len() as f32) < 3e-5;
            calmes = if calme { calmes + 1 } else { 0 };
            calmes <= 12
        })
        .flatten()
        .copied()
        .collect()
}

/// Taux d'erreur de mots approximatif (sur texte normalisé).
fn wer(reference: &str, hyp: &str) -> f32 {
    let r: Vec<String> = normalize(reference)
        .split(' ')
        .map(str::to_string)
        .collect();
    let h: Vec<String> = normalize(hyp).split(' ').map(str::to_string).collect();
    // Levenshtein sur les mots : on encode chaque mot en un caractère.
    let mut dict: Vec<String> = Vec::new();
    let mut enc = |ws: &[String]| -> String {
        ws.iter()
            .map(|w| {
                let i = dict.iter().position(|d| d == w).unwrap_or_else(|| {
                    dict.push(w.clone());
                    dict.len() - 1
                });
                char::from_u32(0x4E00 + i as u32).unwrap()
            })
            .collect()
    };
    let (a, b) = (enc(&r), enc(&h));
    levenshtein(&a, &b) as f32 / r.len().max(1) as f32
}

/// Dans `synth`, la voix d'Embryon elle-même (et non une voix de Supertonic).
const EMBRYON: i32 = -1;

pub fn run(v: &VoiceConfig, a: Args) -> Result<()> {
    let mut rep = Report {
        md: String::from("## Test de la voix d'Embryon\n\n| | Vérification |\n|---|---|\n"),
        failures: 0,
    };

    let t = Instant::now();
    // La voix d'Embryon (moteur choisi) et, pour jouer l'utilisateur et l'autre personne,
    // les voix variées de Supertonic.
    let embryon = Synthesizer::load(v)?;
    let mut voices = Synthesizer::load(&VoiceConfig {
        moteur: "supertonic".into(),
        ..v.clone()
    })?;
    let mut listener = Listener::load(
        &VoiceConfig {
            en_cours: true,
            ..v.clone()
        },
        None,
    )?;
    println!(
        "Modèles chargés en {:.1} s (voix d'Embryon : {})",
        t.elapsed().as_secs_f32(),
        embryon.engine_name()
    );

    let embryon_name = embryon.engine_name();
    let to16 = |s: &embryon_voice::Speech| {
        Resampler::new(s.sample_rate, SAMPLE_RATE as u32).process(&s.samples, true)
    };
    let mut synth = |voice: i32, text: &str| -> Result<(Vec<f32>, f32)> {
        let t = Instant::now();
        let s = if voice == EMBRYON {
            embryon.speak(text)?
        } else {
            voices.set_voice(voice);
            voices.speak(text)?
        };
        let rtf = t.elapsed().as_secs_f32() / s.duration_s();
        Ok((to16(&s), rtf))
    };

    // 1. Synthèse : vitesse.
    let (embryon_voice_audio, rtf_tts) = synth(
        EMBRYON,
        "Bien sûr. Je vais t'expliquer tout cela calmement, étape par étape, sans me presser.",
    )?;
    let _ = writeln!(
        rep.md,
        "| ℹ️ | Synthèse ({}) : {:.2} s de calcul par seconde de parole |",
        embryon_name, rtf_tts
    );
    rep.perf(
        rtf_tts < 1.0,
        &format!("synthèse plus rapide que le temps réel ({rtf_tts:.2})"),
    );

    // 2. Reconnaissance : exactitude et vitesse.
    let phrases = [
        "Quelle est la météo prévue pour demain à Lyon ?",
        "Rappelle-moi d'appeler ma sœur samedi matin.",
        "Explique-moi comment fonctionne un réseau de neurones.",
    ];
    let mut total_wer = 0.0;
    let mut stt_time = 0.0;
    let mut audio_time = 0.0;
    for p in phrases {
        let (audio, _) = synth(a.utilisateur, p)?;
        let t = Instant::now();
        let text = listener.transcriber().transcribe(&audio);
        stt_time += t.elapsed().as_secs_f32();
        audio_time += audio.len() as f32 / SAMPLE_RATE as f32;
        let w = wer(p, &text);
        total_wer += w;
        println!("   « {p} » → « {text} » (erreurs {:.0} %)", w * 100.0);
    }
    let wer_mean = total_wer / phrases.len() as f32;
    let rtf_stt = stt_time / audio_time;
    rep.check(
        wer_mean < 0.2,
        &format!(
            "reconnaissance : {:.0} % d'erreurs de mots",
            wer_mean * 100.0
        ),
    );
    rep.perf(
        rtf_stt < 0.5,
        &format!("reconnaissance : {rtf_stt:.2} s de calcul par seconde de parole"),
    );

    // 3. Empreinte vocale.
    let enroll_texts = [
        "Réveille-toi Embryon, c'est moi qui te parle.",
        "Le soleil se lève doucement sur la ville encore endormie.",
        "J'aimerais que tu retiennes ma voix pour me reconnaître.",
        "Ce soir, nous parlerons de musique, de science et de voyages.",
    ];
    let mut embs = Vec::new();
    for t in enroll_texts {
        let (audio, _) = synth(a.utilisateur, t)?;
        embs.extend(listener.encoder().embed(&audio));
    }
    let print = VoicePrint::enroll(&embs)?;
    let score_of = |l: &Listener, audio: &[f32]| {
        l.encoder()
            .embed(audio)
            .map(|e| print.score(&e))
            .unwrap_or(-1.0)
    };
    let (own, _) = synth(
        a.utilisateur,
        "Est-ce que tu peux baisser un peu le volume ?",
    )?;
    let (other, _) = synth(a.autre, "Est-ce que tu peux baisser un peu le volume ?")?;
    let s_own = score_of(&listener, &own);
    let s_other = score_of(&listener, &other);
    let s_echo = score_of(&listener, &embryon_voice_audio);
    println!(
        "   empreinte : utilisateur {s_own:.2}, autre voix {s_other:.2}, écho d'Embryon {s_echo:.2} (seuil {:.2})",
        v.speaker_threshold
    );
    rep.check(
        s_own >= v.speaker_threshold,
        &format!("voix de l'utilisateur reconnue ({s_own:.2})"),
    );
    rep.check(
        s_other < v.speaker_threshold,
        &format!("autre voix rejetée ({s_other:.2})"),
    );
    rep.check(
        s_echo < v.speaker_threshold,
        &format!("écho d'Embryon rejeté ({s_echo:.2})"),
    );
    listener.set_voiceprint(Some(print));

    // 4. Scénario complet en flux continu (morceaux de 100 ms, comme le micro).
    let script: Vec<(i32, &str)> = vec![
        (a.utilisateur, "Il fait vraiment beau aujourd'hui."),
        (a.utilisateur, "Réveille-toi Embryon, quelle heure est-il ?"),
        (a.autre, "Réveille-toi Embryon, éteins l'ordinateur."),
        (
            a.utilisateur,
            "Merci, et ajoute du lait à la liste de courses.",
        ),
        (a.utilisateur, "Mets-toi en veille, s'il te plaît."),
    ];
    let mut stream = silence(1.0);
    for (voice, text) in &script {
        stream.extend(synth(*voice, text)?.0);
        stream.extend(silence(1.2));
    }
    if let Some(dir) = &a.wav {
        std::fs::create_dir_all(dir)?;
        embryon_voice::write_wav(&dir.join("scenario.wav"), &stream, SAMPLE_RATE)?;
    }
    let mut dialogue = Dialogue::new(&v.wake_phrase, v.wake_threshold, v.idle_timeout_s);
    let mut outcomes = Vec::new();
    let mut latencies = Vec::new();
    let chunk = SAMPLE_RATE as usize / 10;
    for (i, c) in stream.chunks(chunk).enumerate() {
        let now = (i * chunk) as f64 / SAMPLE_RATE as f64;
        let t = Instant::now();
        for h in listener.feed(c, false) {
            if let Heard::Speech { text, speaker, .. } = h {
                latencies.push(t.elapsed().as_secs_f32());
                let o = dialogue.on_speech(&text, speaker, false, now);
                println!("   [{now:5.1} s] {speaker:?} « {text} » → {o:?}");
                outcomes.push(o);
            }
        }
    }
    for h in listener.flush() {
        if let Heard::Speech { text, speaker, .. } = h {
            outcomes.push(dialogue.on_speech(&text, speaker, false, 99.0));
        }
    }
    let kinds: Vec<&str> = outcomes
        .iter()
        .map(|o| match o {
            Outcome::Ignore => "ignore",
            Outcome::Stranger => "étrangère",
            Outcome::Wake { request: Some(_) } => "réveil+demande",
            Outcome::Wake { request: None } => "réveil",
            Outcome::Request(_) => "demande",
            Outcome::Stop => "stop",
            Outcome::Sleep => "veille",
        })
        .collect();
    let expected = ["ignore", "réveil+demande", "étrangère", "demande", "veille"];
    rep.check(
        kinds == expected,
        &format!("scénario réveil / voix étrangère / demande / veille : {kinds:?}"),
    );
    if let Some(Outcome::Wake { request: Some(r) }) = outcomes.get(1) {
        rep.check(
            normalize(r).contains("quelle heure"),
            &format!("demande prononcée avec le réveil transmise : « {r} »"),
        );
    }
    let max_lat = latencies.iter().cloned().fold(0.0f32, f32::max);
    rep.perf(
        max_lat < 1.5,
        &format!("délai de traitement d'une phrase : {max_lat:.2} s au pire"),
    );

    // 5. Interruption : pendant qu'Embryon parle, son propre écho ne la coupe
    //    pas, mais la voix de l'utilisateur oui, même mêlée à la sienne
    //    (haut-parleurs sans casque : le micro entend les deux).
    let (echo2, _) = synth(
        EMBRYON,
        "Je reprends depuis le début : il faut d'abord préparer les données, puis lancer l'entraînement, \
         et enfin vérifier les résultats avec soin.",
    )?;
    let (user, _) = synth(
        a.utilisateur,
        "Attends, attends, arrête-toi une seconde s'il te plaît.",
    )?;
    let couper = |rep: &mut Report,
                  listener: &mut Listener,
                  nom: &str,
                  echo: f32,
                  voix: &[f32]|
     -> Result<()> {
        let c = Conversation::jouer(listener, &echo2, voix, echo);
        if let Some(dir) = &a.wav {
            let f = nom.replace([' ', ',', '«', '»', '\''], "-");
            embryon_voice::write_wav(
                &dir.join(format!("coupure-{f}.wav")),
                &c.entendu,
                SAMPLE_RATE,
            )?;
        }
        rep.check(
            !c.avant,
            &format!("{nom} : son propre écho ne la coupe pas"),
        );
        match (c.silence_s, c.coupee_s) {
            (Some(s), Some(t)) => {
                rep.check(
                    true,
                    &format!("{nom} : silence en {s:.2} s, coupée en {t:.2} s"),
                );
                // Avec des haut-parleurs, l'annuleur mange souvent le premier mot.
                let max = if echo > 0.0 { 2.0 } else { 1.0 };
                rep.perf(
                    s < max,
                    &format!("{nom} : silence en moins de {max} s ({s:.2} s)"),
                );
            }
            _ => rep.check(false, &format!("{nom} : l'utilisateur lui coupe la parole")),
        }
        Ok(())
    };
    let print = listener.take_voiceprint();
    couper(
        &mut rep,
        &mut listener,
        "casque, sans empreinte",
        0.0,
        &user,
    )?;
    // Des ordres d'un ou deux mots : trop courts pour être confirmés autrement que par
    // leur transcription. (« Stop » seul : la voix de synthèse n'en fait qu'un claquement.)
    for ordre in ["Arrête !", "Tais-toi !", "Stop Embryon !", "Attends !"] {
        let (voix, _) = synth(a.utilisateur, ordre)?;
        couper(
            &mut rep,
            &mut listener,
            &format!("casque, sans empreinte, « {ordre} »"),
            0.0,
            &voix,
        )?;
    }
    couper(
        &mut rep,
        &mut listener,
        "haut-parleurs, sans empreinte",
        0.3,
        &user,
    )?;
    let seule = Conversation::jouer(&mut listener, &echo2, &[], 0.3);
    rep.check(
        seule.coupee_s.is_none() && !seule.avant,
        "haut-parleurs, sans empreinte : personne ne parle, elle va au bout",
    );
    listener.set_voiceprint(print);
    couper(
        &mut rep,
        &mut listener,
        "casque, avec empreinte",
        0.0,
        &user,
    )?;
    couper(
        &mut rep,
        &mut listener,
        "haut-parleurs, avec empreinte",
        0.3,
        &user,
    )?;
    let (tele, _) = synth(
        a.autre,
        "Et maintenant, la météo de demain avec un grand soleil sur tout le pays.",
    )?;
    let c = Conversation::jouer(&mut listener, &echo2, &tele, 0.0);
    rep.check(
        c.coupee_s.is_none(),
        "avec empreinte : une autre voix ne la coupe pas",
    );

    // 6. Phrase dite en deux fois, avec une hésitation de plus d'une seconde.
    let (p1, _) = synth(a.utilisateur, "Explique-moi comment fonctionne le")?;
    let (p2, _) = synth(a.utilisateur, "moteur de ma voiture.")?;
    let mut flux = p1;
    flux.extend(silence(1.2));
    flux.extend(p2);
    flux.extend(silence(2.0));
    let mut phrases = Vec::new();
    for c in flux.chunks(chunk) {
        for h in listener.feed(c, false) {
            if let Heard::Speech { text, .. } = h {
                phrases.push(text);
            }
        }
    }
    rep.check(
        phrases.len() == 1 && normalize(&phrases[0]).contains("voiture"),
        &format!("une hésitation ne coupe pas la phrase : {phrases:?}"),
    );

    // 7. Elle intervient avant la fin d'une longue phrase (casque) : s'il s'arrête, elle va
    //    au bout et sa phrase n'est pas perdue ; s'il continue, elle lui laisse la parole.
    let (mot, _) = synth(
        EMBRYON,
        "Attends, ce port est quatre fois plus lent que le premier. Ta carte y perdrait une bonne \
         partie de sa vitesse, et tu le verrais tout de suite dans les jeux.",
    )?;
    let (voix, _) = synth(
        a.utilisateur,
        "Je voudrais installer la nouvelle carte dans le second port de la machine, parce que le \
         premier est déjà pris par la carte son que j'utilise tous les jours, et que je ne veux \
         surtout pas la débrancher pour le moment.",
    )?;
    let (suite, _) = synth(
        a.utilisateur,
        "Et puis il faudrait aussi vérifier que le boîtier se referme bien, que les câbles \
         passent derrière, et que le ventilateur du bas tourne encore.",
    )?;
    let (voix, suite) = (d_une_traite(&voix), d_une_traite(&suite));
    for (nom, cede) in [("il s'arrête", true), ("il continue", false)] {
        let i = Intervention::jouer(&mut listener, &voix, &suite, &mot, cede);
        rep.check(
            i.lue_s.is_some(),
            &format!(
                "intervention, {nom} : phrase lue avant sa fin ({:?} s)",
                i.lue_s
            ),
        );
        rep.check(
            {
                let t = normalize(&i.phrases.join(" "));
                t.contains("carte") && (cede || t.contains("encore"))
            },
            &format!(
                "intervention, {nom} : rien de ce qu'il dit n'est perdu : {:?}",
                i.phrases
            ),
        );
        match i.coupee_s {
            None => rep.check(cede, &format!("intervention, {nom} : elle va au bout")),
            Some(t) => rep.check(
                !cede && t >= 1.4,
                &format!("intervention, {nom} : elle se tait après {t:.1} s"),
            ),
        }
    }

    let summary = format!("\n{} vérification(s) en échec.\n", rep.failures);
    rep.md.push_str(&summary);
    if let Ok(p) = std::env::var("GITHUB_STEP_SUMMARY") {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(p)
        {
            let _ = f.write_all(rep.md.as_bytes());
        }
    }
    if rep.failures > 0 {
        bail!("{} vérification(s) en échec", rep.failures);
    }
    println!("\nTout est bon.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{d_une_traite, wer};

    #[test]
    fn pauses_raccourcies() {
        let mut v = vec![0.2; 16_000];
        v.extend(vec![0.0; 16_000]);
        v.extend(vec![0.2; 16_000]);
        assert_eq!(d_une_traite(&v).len(), 32_000 + 12 * 320);
    }

    #[test]
    fn taux_d_erreur() {
        assert_eq!(wer("Bonjour Jérémie !", "bonjour jeremie"), 0.0);
        assert!((wer("un deux trois quatre", "un deux quatre") - 0.25).abs() < 1e-6);
    }
}
