//! Écoute : détection de parole (Silero VAD), découpage en extraits,
//! empreinte vocale, transcription, et détection d'interruption pendant
//! qu'Embryon parle (« barge-in »).
//!
//! L'écoute travaille sur de l'audio mono 16 kHz, d'où qu'il vienne (micro,
//! fichier) : c'est ce qui permet de la tester en CI sans carte son.

use std::collections::VecDeque;

use anyhow::{anyhow, Result};
use sherpa_onnx::{SileroVadModelConfig, VadModelConfig, VoiceActivityDetector};

use crate::config::VoiceConfig;
use crate::coupure::{Coupure, Geste, Voix};
use crate::dialogue::Speaker;
use crate::echo::{est_un_souffle, Echo, Origine};
use crate::stt::{path, Transcriber};
use crate::text::{est_acquiescement, is_stop_request};
use crate::tour;
use crate::voiceprint::{VoiceEncoder, VoicePrint};
use crate::SAMPLE_RATE;

/// Ce que l'écoute a perçu.
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// Début de parole.
    SpeechStart,
    /// Une voix pendant qu'Embryon parle : suspendre sa phrase, le temps d'en être sûr.
    Suspendre,
    /// Fausse alerte : reprendre la phrase.
    Reprendre,
    /// L'utilisateur parle pendant qu'Embryon parle : il faut se taire.
    BargeIn { score: Option<f32> },
    /// Longue phrase pas encore finie : tout ce qui en a été dit.
    EnCours { text: String },
    /// Extrait complet transcrit.
    Speech {
        text: String,
        speaker: Speaker,
        /// Score d'empreinte vocale (si une empreinte existe).
        score: Option<f32>,
        seconds: f32,
        /// L'extrait audio (16 kHz).
        audio: Vec<f32>,
        /// Commencé pendant qu'elle parlait, sans l'avoir coupée : peut-être son écho.
        pendant_lecture: bool,
    },
}

/// Début de phrase dont on attend la suite.
struct EnSuspens {
    texte: String,
    speaker: Speaker,
    score: Option<f32>,
    audio: Vec<f32>,
    pendant_lecture: bool,
    /// Position (en échantillons) où l'on cesse d'attendre.
    echeance: usize,
}

/// Embryon intervient pendant qu'il parle.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Intervention {
    Non,
    /// Sa voix se prépare ; position où l'on cesse de l'attendre.
    Annoncee(usize),
    /// Elle parle depuis cette position.
    Dite(usize),
}

/// Écoute en continu.
pub struct Listener {
    vad: VoiceActivityDetector,
    /// Second détecteur, réglé pour réagir vite : il ne sert qu'à couper la parole.
    rapide: VoiceActivityDetector,
    coupure: Coupure,
    /// La lecture a été coupée pendant la parole en cours : ce n'est pas un écho.
    coupee: bool,
    /// La parole en cours a commencé pendant qu'elle parlait.
    debut_en_lecture: bool,
    en_suspens: Option<EnSuspens>,
    /// Transcrire une longue phrase avant sa fin.
    suivre: bool,
    /// Son de la phrase en cours, et ce qui en est arrivé depuis la dernière transcription.
    phrase: Vec<f32>,
    depuis: usize,
    intervention: Intervention,
    stt: Transcriber,
    encoder: VoiceEncoder,
    print: Option<VoicePrint>,
    speaker_threshold: f32,
    barge_in: bool,
    barge_in_samples: usize,
    barge_in_threshold: f32,
    /// Derniers échantillons reçus (pour l'analyse d'une interruption).
    history: VecDeque<f32>,
    /// Nombre total d'échantillons reçus.
    pos: usize,
    in_speech: bool,
    barge_checked: bool,
    since_check: usize,
    /// Ce qu'elle joue et ce que le micro en capte.
    echo: Echo,
}

const WINDOW: i32 = 512;
/// Niveau (dB pleine échelle) au-dessus duquel une trame compte comme sonore.
const BARGE_GATE_DB: f32 = -45.0;

/// Trames de 20 ms dont le niveau dépasse `gate_db`, mises bout à bout.
pub fn voiced_frames(samples: &[f32], gate_db: f32) -> Vec<f32> {
    let frame = SAMPLE_RATE as usize / 50;
    let gate = 10f32.powf(gate_db / 10.0);
    samples
        .chunks(frame)
        .filter(|f| f.iter().map(|x| x * x).sum::<f32>() / f.len() as f32 > gate)
        .flatten()
        .copied()
        .collect()
}
/// De quoi retrouver le début du plus long extrait.
const HISTORY_S: usize = 24;
/// Le détecteur coupe souvent la première syllabe : ce qui la précède est repris (s).
const AVANT_S: f32 = 0.3;
/// Une phrase plus courte n'est pas transcrite avant sa fin (s).
const PHRASE_LONGUE_S: usize = 4;
/// Puis elle l'est de nouveau à ce rythme (s).
const RELIRE_S: usize = 3;
/// Il parle encore quand elle intervient : le temps qu'il l'entende avant qu'elle ne lui
/// laisse la parole (s).
const POLITESSE_S: f32 = 1.5;
/// Durée maximale d'un extrait ; une phrase plus longue est transcrite en plusieurs fois (s).
const MAX_S: f32 = 20.0;

impl Listener {
    pub fn load(cfg: &VoiceConfig, print: Option<VoicePrint>) -> Result<Self> {
        let vc = VadModelConfig {
            silero_vad: SileroVadModelConfig {
                model: Some(path(cfg.paths().vad())?),
                threshold: cfg.vad_threshold,
                min_silence_duration: 0.6,
                min_speech_duration: 0.25,
                max_speech_duration: MAX_S,
                window_size: WINDOW,
            },
            sample_rate: SAMPLE_RATE,
            num_threads: 1,
            ..Default::default()
        };
        let creer = |c: &VadModelConfig| {
            VoiceActivityDetector::create(c, 30.0)
                .ok_or_else(|| anyhow!("chargement du détecteur de parole impossible"))
        };
        let vad = creer(&vc)?;
        let mut vr = vc.clone();
        vr.silero_vad.min_silence_duration = 0.15;
        // « Attends ! » ne dure qu'un quart de seconde. Une fausse alerte ne coûte qu'une pause.
        vr.silero_vad.min_speech_duration = 0.06;
        vr.silero_vad.threshold = cfg.vad_threshold * 0.7;
        let rapide = creer(&vr)?;
        Ok(Self {
            vad,
            rapide,
            coupure: Coupure::default(),
            coupee: false,
            debut_en_lecture: false,
            en_suspens: None,
            suivre: cfg.en_cours,
            phrase: Vec::new(),
            depuis: 0,
            intervention: Intervention::Non,
            stt: Transcriber::load(cfg)?,
            encoder: VoiceEncoder::load(cfg)?,
            print,
            speaker_threshold: cfg.speaker_threshold,
            barge_in: cfg.barge_in,
            barge_in_samples: (cfg.barge_in_s * SAMPLE_RATE as f32) as usize,
            barge_in_threshold: cfg.barge_in_threshold,
            history: VecDeque::with_capacity(HISTORY_S * SAMPLE_RATE as usize),
            pos: 0,
            in_speech: false,
            barge_checked: false,
            since_check: 0,
            echo: Echo::default(),
        })
    }

    pub fn transcriber(&self) -> &Transcriber {
        &self.stt
    }

    pub fn encoder(&self) -> &VoiceEncoder {
        &self.encoder
    }

    pub fn set_voiceprint(&mut self, print: Option<VoicePrint>) {
        self.print = print;
    }

    pub fn take_voiceprint(&mut self) -> Option<VoicePrint> {
        self.print.take()
    }

    pub fn has_voiceprint(&self) -> bool {
        self.print.is_some()
    }

    /// Qui parle dans cet extrait ?
    pub fn identify(&self, samples: &[f32]) -> (Speaker, Option<f32>) {
        let Some(print) = &self.print else {
            return (Speaker::Unknown, None);
        };
        match self.encoder.embed(samples) {
            Some(e) => {
                let s = print.score(&e);
                let who = if s >= self.speaker_threshold {
                    Speaker::Owner
                } else {
                    Speaker::Stranger
                };
                (who, Some(s))
            }
            // Trop court pour juger : on ne fait pas confiance.
            None => (Speaker::Stranger, None),
        }
    }

    /// Le même instant, avant [`feed`](Self::feed) : ce qui sort des haut-parleurs et ce que le
    /// micro capte, écho compris (16 kHz). Sans cela, ses propres sons peuvent passer pour des
    /// paroles.
    pub fn entendre_brut(&mut self, joue: &[f32], micro: &[f32]) {
        self.echo.jouer(joue);
        self.echo.capter(micro);
    }

    /// Traite un morceau d'audio mono 16 kHz.
    /// `joue` : une phrase d'Embryon sort du haut-parleur (même suspendue). Pendant
    /// qu'elle réfléchit en silence, tout ce qu'on entend est bien quelqu'un.
    pub fn feed(&mut self, samples: &[f32], joue: bool) -> Vec<Heard> {
        let mut out = Vec::new();
        self.history.extend(samples.iter().copied());
        let cap = HISTORY_S * SAMPLE_RATE as usize;
        while self.history.len() > cap {
            self.history.pop_front();
        }
        self.pos += samples.len();
        self.vad.accept_waveform(samples);

        let det = self.vad.detected();
        if det && !self.in_speech {
            tracing::debug!(
                "début de parole à {:.2} s",
                self.pos as f32 / SAMPLE_RATE as f32
            );
            out.push(Heard::SpeechStart);
            self.debut_en_lecture = joue;
            self.coupee = false;
        }
        if self.suivre {
            self.suivre_phrase(samples, det, joue, &mut out);
        }
        self.in_speech = det;
        self.suivre_intervention(joue);

        self.rapide.accept_waveform(samples);
        while self.rapide.front().is_some() {
            self.rapide.pop();
        }
        let polie = matches!(self.intervention, Intervention::Dite(d)
            if self.pos < self.fin_politesse(d));
        let geste = if polie {
            Geste::Rien
        } else {
            self.avancer_coupure(samples.len(), joue)
        };
        match geste {
            Geste::Rien => {}
            Geste::Suspendre => out.push(Heard::Suspendre),
            // Un mot si bref que le détecteur ne l'a pas gardé : c'était peut-être « stop ».
            Geste::Reprendre if joue && self.ordre_bref() => {
                tracing::info!(
                    "voix : ordre bref entendu sur ce qu'elle joue (« attends », « stop »)"
                );
                self.coupee = true;
                self.coupure.repartir();
                out.push(Heard::BargeIn { score: None });
            }
            Geste::Reprendre => out.push(Heard::Reprendre),
            Geste::Couper => {
                self.coupee = true;
                out.push(Heard::BargeIn { score: None });
            }
        }

        if let Some(score) = self.check_barge_in(samples.len(), joue && !polie) {
            self.coupee = true;
            self.coupure.repartir();
            out.push(Heard::BargeIn { score: Some(score) });
        }

        while let Some(seg) = self.vad.front() {
            let samples = self.avec_debut(seg.start(), seg.samples());
            let fin = usize::try_from(seg.start()).unwrap_or(0) + seg.samples().len();
            self.vad.pop();
            let debut = fin.saturating_sub(samples.len());
            let origine = self.echo.origine(debut, fin);
            if origine == Origine::Elle {
                tracing::info!("ses propres sons reviennent dans le micro : pas une parole");
                self.phrase.clear();
                continue;
            }
            // Ce n'est pas son écho : ce qu'il a dit pendant qu'elle jouait est pour elle.
            self.coupee |= origine == Origine::Autre;
            self.segment(&samples, joue, origine == Origine::Douteuse, &mut out);
        }
        // Plus rien n'est venu après une phrase en l'air : elle était finie.
        if !self.in_speech
            && self
                .en_suspens
                .as_ref()
                .is_some_and(|e| self.pos >= e.echeance)
        {
            out.extend(self.rendre_suspens());
        }
        out
    }

    /// Embryon va intervenir : lui laisser le temps d'être entendue, et garder ce qu'il
    /// disait jusqu'à ce qu'elle ait fini.
    pub fn intervenir(&mut self) {
        self.intervention = Intervention::Annoncee(self.pos + 5 * SAMPLE_RATE as usize);
        // Ce qu'il est en train de dire est bien de lui, même s'il l'a commencé en la coupant.
        self.debut_en_lecture = false;
        self.coupee = false;
    }

    fn fin_politesse(&self, debut: usize) -> usize {
        debut + (POLITESSE_S * SAMPLE_RATE as f32) as usize
    }

    /// Quand elle intervient, il finit souvent son mot puis se tait, et le détecteur
    /// l'entend encore un moment : elle ne lui cède la parole que s'il y a eu du son depuis.
    fn parle_apres_politesse(&self) -> bool {
        let Intervention::Dite(d) = self.intervention else {
            return true;
        };
        let depuis = self.pos.saturating_sub(self.fin_politesse(d));
        let debut = self.history.len().saturating_sub(depuis);
        let recent: Vec<f32> = self.history.iter().skip(debut).copied().collect();
        voiced_frames(&recent, BARGE_GATE_DB).len() >= SAMPLE_RATE as usize / 20
    }

    fn suivre_intervention(&mut self, joue: bool) {
        self.intervention = match self.intervention {
            Intervention::Annoncee(_) if joue => Intervention::Dite(self.pos),
            Intervention::Dite(_) if joue && !self.coupee => return,
            Intervention::Annoncee(limite) if self.pos < limite => return,
            Intervention::Non => return,
            // Elle a fini, ou il a repris la parole : à lui de continuer, ou d'en rester là.
            Intervention::Annoncee(_) | Intervention::Dite(_) => {
                if let Some(e) = &mut self.en_suspens {
                    e.echeance = self.pos + 5 * SAMPLE_RATE as usize / 2;
                }
                Intervention::Non
            }
        };
    }

    /// Transcrit de temps en temps une phrase qui dure, sans attendre sa fin.
    fn suivre_phrase(&mut self, samples: &[f32], det: bool, joue: bool, out: &mut Vec<Heard>) {
        if !det {
            self.phrase.clear();
            self.depuis = 0;
            return;
        }
        if self.in_speech {
            self.phrase.extend_from_slice(samples);
        } else {
            // Le détecteur réagit un peu après le premier mot.
            let debut = self.history.len().saturating_sub(SAMPLE_RATE as usize / 2);
            self.phrase = self.history.iter().skip(debut).copied().collect();
        }
        self.depuis += samples.len();
        if joue
            || self.intervention != Intervention::Non
            || self.phrase.len() < PHRASE_LONGUE_S * SAMPLE_RATE as usize
            || self.depuis < RELIRE_S * SAMPLE_RATE as usize
        {
            return;
        }
        self.depuis = 0;
        if self.identify(&self.phrase).0 == Speaker::Stranger {
            return;
        }
        let t = self.stt.transcribe(&self.phrase);
        let text = match &self.en_suspens {
            Some(e) => tour::joindre(&e.texte, &t),
            None => t,
        };
        out.push(Heard::EnCours { text });
    }

    fn rendre_suspens(&mut self) -> Option<Heard> {
        let e = self.en_suspens.take()?;
        Some(Heard::Speech {
            seconds: e.audio.len() as f32 / SAMPLE_RATE as f32,
            text: e.texte,
            speaker: e.speaker,
            score: e.score,
            audio: e.audio,
            pendant_lecture: e.pendant_lecture,
        })
    }

    /// L'extrait, précédé de l'instant d'avant.
    fn avec_debut(&self, debut: i64, extrait: &[f32]) -> Vec<f32> {
        let premier = self.pos - self.history.len();
        let debut = usize::try_from(debut).unwrap_or(0);
        let avant = debut
            .saturating_sub((AVANT_S * SAMPLE_RATE as f32) as usize)
            .max(premier);
        let mut v = Vec::with_capacity(extrait.len() + debut.saturating_sub(avant));
        if debut + extrait.len() <= self.pos && avant < debut {
            v.extend(self.history.range(avant - premier..debut - premier));
        }
        v.extend_from_slice(extrait);
        v
    }

    /// Un extrait de parole est complet : le transcrire, et décider si la phrase est finie.
    /// `douteux` : c'est peut-être son propre son.
    fn segment(&mut self, samples: &[f32], joue: bool, douteux: bool, out: &mut Vec<Heard>) {
        self.phrase.clear();
        let (speaker, score) = self.identify(samples);
        let secondes = samples.len() as f32 / SAMPLE_RATE as f32;
        let suspendue = joue && self.coupure.est_suspendue();
        // Une voix étrangère n'est même pas transcrite (vie privée, temps de calcul), sauf
        // un mot très court dit pendant qu'elle parle : peut-être « stop », trop bref pour
        // reconnaître qui parle, et se taire pour rien ne coûte rien.
        let transcrire = speaker != Speaker::Stranger || (suspendue && secondes < 2.0);
        let text = if transcrire {
            self.stt.transcribe(samples)
        } else {
            String::new()
        };
        if douteux && transcrire && est_un_souffle(&text) {
            return;
        }
        if joue && is_stop_request(&text) {
            tracing::info!("voix : ordre d'arrêt entendu (« attends », « stop »)");
            self.coupure.repartir();
            self.coupee = true;
            out.push(Heard::BargeIn { score });
            return;
        }
        // « Oui », « d'accord » : il l'écoute, il ne lui prend pas la parole.
        if joue && est_acquiescement(&text) {
            return;
        }
        // Quelques mots dits haut-parleur muet : ce n'est pas un écho, c'est à elle.
        if suspendue && speaker != Speaker::Stranger && !text.trim().is_empty() {
            self.coupure.repartir();
            self.coupee = true;
            out.push(Heard::BargeIn { score });
        }
        let pendant_lecture = self.debut_en_lecture && !self.coupee;
        if speaker == Speaker::Stranger {
            out.push(Heard::Speech {
                text: String::new(),
                speaker,
                score,
                seconds: secondes,
                audio: samples.to_vec(),
                pendant_lecture,
            });
            return;
        }
        // Son écho pendant qu'elle intervient : la phrase de Jérémie attend toujours.
        if pendant_lecture && self.intervention != Intervention::Non {
            return;
        }
        let mut e = match self.en_suspens.take() {
            Some(mut e) if !pendant_lecture => {
                e.texte = tour::joindre(&e.texte, &text);
                e.audio.extend_from_slice(samples);
                e
            }
            autre => {
                self.en_suspens = autre;
                out.extend(self.rendre_suspens());
                EnSuspens {
                    texte: text,
                    speaker,
                    score,
                    audio: samples.to_vec(),
                    pendant_lecture,
                    echeance: 0,
                }
            }
        };
        // Coupé par la durée maximale, pas par un silence : la suite arrive.
        let mut attente = if secondes >= MAX_S - 0.5 {
            1.5
        } else {
            tour::attente(&e.texte)
        };
        if pendant_lecture {
            attente = 0.0;
        }
        if self.intervention != Intervention::Non {
            // Elle lui répond déjà : cette phrase attend qu'elle ait fini.
            e.echeance = usize::MAX;
            self.en_suspens = Some(e);
            return;
        }
        e.echeance = self.pos + (attente * SAMPLE_RATE as f32) as usize;
        self.en_suspens = Some(e);
        if attente == 0.0 {
            out.extend(self.rendre_suspens());
        }
    }

    /// Les deux dernières secondes contiennent-elles un ordre de se taire ?
    fn ordre_bref(&self) -> bool {
        // Un mot isolé est souvent mal transcrit : cadré autrement, il passe.
        let sr = SAMPLE_RATE as usize;
        [(sr * 2, 0), (sr * 3 / 2, sr / 2), (sr * 8 / 5, sr * 3 / 2)]
            .into_iter()
            .any(|(garde, marge)| {
                let debut = self.history.len().saturating_sub(garde);
                let mut son = vec![0.0; marge];
                son.extend(self.history.iter().skip(debut));
                son.resize(son.len() + marge, 0.0);
                is_stop_request(&self.stt.transcribe(&son))
            })
    }

    fn avancer_coupure(&mut self, ajout: usize, joue: bool) -> Geste {
        if !self.barge_in {
            return Geste::Rien;
        }
        let recent = self.pos.saturating_sub(SAMPLE_RATE as usize / 5);
        let parole = self.rapide.detected()
            && self.parle_apres_politesse()
            && !(joue && self.echo.origine(recent, self.pos) == Origine::Elle);
        let mut c = std::mem::take(&mut self.coupure);
        let g = c.avancer(ajout as f32 / SAMPLE_RATE as f32, joue, parole, || {
            let Some(p) = &self.print else {
                return Voix::Inconnue;
            };
            // Les trames sonores des dernières secondes : haut-parleur muet, c'est lui seul.
            let recent: Vec<f32> = self.history.iter().copied().collect();
            let debut = recent.len().saturating_sub(SAMPLE_RATE as usize * 3 / 2);
            let sonores = voiced_frames(&recent[debut..], BARGE_GATE_DB);
            let Some(e) = self.encoder.embed(&sonores) else {
                return Voix::TropCourte;
            };
            let score = p.score(&e);
            tracing::debug!("voix entendue haut-parleur muet : ressemblance {score:.2}");
            if score >= self.barge_in_threshold {
                Voix::Jeremie
            } else {
                Voix::Autre
            }
        });
        self.coupure = c;
        if g != Geste::Rien {
            tracing::debug!(
                "coupure : {g:?} à {:.2} s",
                self.pos as f32 / SAMPLE_RATE as f32
            );
        }
        g
    }

    /// Interruption : pendant qu'Embryon parle, toutes les 0,25 s, on garde
    /// les trames sonores des 1,5 dernières secondes (l'écho, déjà retiré par
    /// l'annuleur, n'en laisse presque pas) et on les compare à l'empreinte.
    /// Indépendant de la détection de parole, que l'annulation d'écho
    /// perturbe quand les deux voix se chevauchent.
    fn check_barge_in(&mut self, added: usize, speaking: bool) -> Option<f32> {
        if !speaking {
            self.barge_checked = false;
            self.since_check = 0;
            return None;
        }
        if !self.barge_in || self.barge_checked || self.print.is_none() {
            return None;
        }
        self.since_check += added;
        if self.since_check < SAMPLE_RATE as usize / 4 {
            return None;
        }
        self.since_check = 0;
        let mut take = self.history.len().min(SAMPLE_RATE as usize * 3 / 2);
        if let Intervention::Dite(d) = self.intervention {
            // Il parlait quand elle est intervenue : seul compte ce qu'il dit après coup.
            take = take.min(self.pos - self.fin_politesse(d));
        }
        let recent: Vec<f32> = self
            .history
            .iter()
            .skip(self.history.len() - take)
            .copied()
            .collect();
        let voiced = voiced_frames(&recent, BARGE_GATE_DB);
        if voiced.len() < self.barge_in_samples {
            return None;
        }
        let score = match (&self.print, self.encoder.embed(&voiced)) {
            (Some(p), Some(e)) => p.score(&e),
            _ => return None,
        };
        tracing::debug!(
            "interruption ? ressemblance {score:.2} à {:.2} s",
            self.pos as f32 / SAMPLE_RATE as f32
        );
        if score >= self.barge_in_threshold {
            self.barge_checked = true;
            return Some(score);
        }
        None
    }

    /// Fin du flux (fichier) : traite la parole en cours.
    pub fn flush(&mut self) -> Vec<Heard> {
        self.vad.flush();
        let mut out = Vec::new();
        while let Some(seg) = self.vad.front() {
            let samples = self.avec_debut(seg.start(), seg.samples());
            self.vad.pop();
            self.segment(&samples, false, false, &mut out);
        }
        out.extend(self.rendre_suspens());
        self.in_speech = false;
        out
    }
}
