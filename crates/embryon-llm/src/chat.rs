//! Discussion avec un modèle : session, réflexion, outils, images.
//!
//! Le format dépend de la famille du modèle (voir [`crate::Famille`]). Celui de Gemma 4 :
//! l'API C de llama.cpp ne connaît pas le modèle Jinja de Gemma 4 ; on écrit donc
//! le format nous-mêmes (repris du modèle officiel `google-gemma-4-31B-it.jinja`) :
//!
//! ```text
//! <bos><|turn>system\n{système}<turn|>\n
//! <|turn>user\n{message}<turn|>\n
//! <|turn>model\n<|channel>thought\n<channel|>{réponse}<turn|>\n
//! ```
//!
//! Le canal « thought » vide désactive le mode réflexion : le modèle répond directement.
//! Seuls les grands modèles (26B, 31B) l'attendent ; le modèle de conversation officiel des
//! petits (E2B, E4B) ne l'écrit pas. On regarde donc ce que dit le fichier GGUF : si le format
//! diffère de celui de l'entraînement, les experts répondent à côté.
//! La session garde le cache KV d'un tour à l'autre, donc seul le nouveau
//! message est lu à chaque tour.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use llama_cpp_2::context::session::{LlamaStateSeqFlags, SeqState};
use llama_cpp_2::context::LlamaContext;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::{LlamaLoraAdapter, LlamaModel};
use llama_cpp_2::mtmd::{
    mtmd_default_marker, MtmdBitmap, MtmdContext, MtmdContextParams, MtmdInputText,
};
use llama_cpp_2::sampling::LlamaSampler;
use llama_cpp_2::token::data::LlamaTokenData;
use llama_cpp_2::token::LlamaToken;
use serde::Serialize;

use crate::chaleur::Travail;
use crate::engine::{Model, SessionOptions};
use crate::format::{Famille, Reflexion};
use crate::predire::Predicteur;
use crate::tools::{ToolCall, ToolSpec};
use crate::utf8::Utf8Buffer;

const TURN_OPEN: &str = "<|turn>";
const TURN_CLOSE: &str = "<turn|>";
const EMPTY_THOUGHT: &str = "<|channel>thought\n<channel|>";
/// Place minimale à garder pour la réponse, en tokens.
const RESERVE_MIN: usize = 256;

/// Lecture d'une pensée de fond arrêtée parce que Jérémie écrit.
#[derive(Debug, thiserror::Error)]
#[error("lecture arrêtée")]
struct LectureArretee;

/// Le message n'entre plus dans le contexte : à l'appelant de résumer puis de reprendre.
#[derive(Debug, Clone, thiserror::Error)]
#[error("contexte plein ({voulu} tokens pour {n_ctx})")]
pub struct ContextePlein {
    /// Tokens qu'il aurait fallu.
    pub voulu: usize,
    /// Taille du contexte.
    pub n_ctx: usize,
}

/// Rôle d'un message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Consignes générales.
    System,
    /// L'utilisateur.
    User,
    /// Embryon.
    Assistant,
}

/// Un message de conversation.
#[derive(Debug, Clone)]
pub struct Turn {
    /// Qui parle.
    pub role: Role,
    /// Le texte.
    pub content: String,
}

impl Turn {
    /// Texte à écrire dans l'invite. Seules nos consignes (système) gardent leurs marques.
    pub(crate) fn contenu(&self) -> std::borrow::Cow<'_, str> {
        match self.role {
            Role::System => self.content.trim().into(),
            _ => crate::format::neutre(self.content.trim()),
        }
    }
}

/// Rend une conversation complète au format Gemma 4 (sans BOS : il est ajouté
/// à la tokenisation). Si `add_generation_prompt`, termine par l'ouverture du
/// tour du modèle.
pub fn render_gemma4(turns: &[Turn], add_generation_prompt: bool) -> String {
    let mut out = String::new();
    for t in turns {
        let role = match t.role {
            Role::System => "system",
            Role::User => "user",
            Role::Assistant => "model",
        };
        out.push_str(TURN_OPEN);
        out.push_str(role);
        out.push('\n');
        out.push_str(&t.contenu());
        out.push_str(TURN_CLOSE);
        out.push('\n');
    }
    if add_generation_prompt {
        out.push_str(TURN_OPEN);
        out.push_str("model\n");
        out.push_str(EMPTY_THOUGHT);
    }
    out
}

/// Statistiques d'une réponse.
#[derive(Debug, Clone, Default, Serialize)]
pub struct GenStats {
    /// Tokens du message lu.
    pub prompt_tokens: usize,
    /// Tokens générés.
    pub gen_tokens: usize,
    /// Vitesse de lecture (tokens/s).
    pub prompt_tps: f64,
    /// Vitesse de génération (tokens/s).
    pub gen_tps: f64,
    /// Tokens occupés dans le contexte après la réponse.
    pub ctx_used: usize,
    /// Réponse coupée par la limite de longueur (ou par la fin du contexte).
    pub tronquee: bool,
    /// La coupure est tombée au milieu d'un appel d'outil : il est perdu.
    pub appel_coupe: bool,
    /// Réponse arrêtée à la demande de l'utilisateur.
    pub interrompue: bool,
    /// Tokens de réflexion, jamais montrés.
    pub pensees: usize,
    /// Texte écrit puis effacé, parce que le modèle l'a refermé comme une réflexion (octets).
    pub efface: usize,
    /// Réponse arrêtée parce qu'elle répétait sans fin le même passage. Elle ne compte pas
    /// comme tronquée : la continuer repartirait en boucle.
    pub repetee: bool,
    /// Il tournait en rond : arrêté, il a dit où il bloquait
    /// ([`arreter_les_doutes`](ChatSession::arreter_les_doutes)). Jamais comptée tronquée.
    pub doute: bool,
}

/// Comment fermer une réflexion qui a épuisé son budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FinReflexion {
    /// Tout de suite, même au milieu d'un mot. Gemma 26B continuait alors parfois son
    /// brouillon dans la réponse (« 1) and j < len(liste2) », RX 6900 XT, 29/12).
    Nette,
    /// À la fin de la ligne en cours.
    Ligne,
    /// À la fin de la ligne, après une phrase qui annonce la réponse.
    #[default]
    Phrase,
}

/// Part d'un mot face à l'autre dans ce que le modèle s'apprête à écrire. `None` si les deux lui
/// viennent à peine à l'esprit : son avis ne voudrait rien dire.
fn part(candidats: &[LlamaTokenData], un: &[LlamaToken], autre: &[LlamaToken]) -> Option<f32> {
    let max = (candidats.iter().map(LlamaTokenData::logit)).fold(f32::NEG_INFINITY, f32::max);
    let (mut tout, mut o, mut n) = (0.0, 0.0, 0.0);
    for c in candidats {
        let p = (c.logit() - max).exp();
        tout += p;
        if un.contains(&c.id()) {
            o += p;
        } else if autre.contains(&c.id()) {
            n += p;
        }
    }
    (o + n > 0.05 * tout).then_some(o / (o + n))
}

/// Dernière phrase d'une réflexion arrêtée : la réponse repart du début.
const TRANSITION: &str =
    "J'ai assez réfléchi. J'écris maintenant ma réponse complète, depuis le début.\n";
/// Tokens de plus que le budget pour finir la ligne en cours.
const FIN_DE_LIGNE: usize = 64;
/// Tokens pour dire où il bloque, après avoir tourné en rond.
const AVEU_MAX: usize = 512;
/// Réflexions ouvertes dans une même réponse, avant de devoir écrire.
const OUVERTURES_MAX: usize = 3;

/// État complet d'une conversation (cache KV compris), gardé en mémoire vive le
/// temps de libérer la carte graphique (création d'image) puis restauré.
pub struct EtatSession {
    data: Vec<u8>,
    n_past: i32,
    occupe: usize,
    close_pending: bool,
    entre_tours: bool,
}

impl EtatSession {
    /// Taille en octets.
    pub fn taille(&self) -> usize {
        self.data.len()
    }
}

/// Une conversation en cours avec un modèle.
pub struct ChatSession<'m> {
    /// Petit modèle qui devine les tokens. Détruit avant `ctx`, vers lequel il pointe.
    predicteur: Option<Predicteur<'m>>,
    ctx: LlamaContext<'m>,
    opts: SessionOptions,
    model: &'m LlamaModel,
    sampler: LlamaSampler,
    system: String,
    n_ctx: usize,
    n_batch: usize,
    /// Position du prochain token.
    n_past: i32,
    /// Tokens présents dans le contexte. Avec Qwen4, une image occupe plus de tokens qu'elle
    /// n'avance la position : c'est ce compte-ci qui dit la place restante.
    occupe: usize,
    /// Le dernier tour du modèle n'a pas encore été refermé dans le cache.
    close_pending: bool,
    /// Outils déclarés dans l'invite système.
    outils: Vec<ToolSpec>,
    /// Outils ajoutés en cours de route, à annoncer avec le prochain message.
    annonce: String,
    /// Appel d'outil écrit par le modèle et pas encore traité.
    pending_call: Option<ToolCall>,
    /// Pourquoi le dernier appel d'outil n'a pas pu être lu.
    appel_illisible: Option<String>,
    /// Famille du modèle : format de conversation.
    famille: Famille,
    /// Signal d'arrêt, regardé à chaque token écrit.
    stop: Option<Arc<AtomicBool>>,
    /// Échanges rejoués avant le premier message (reprise après un résumé).
    amorce: Vec<Turn>,
    /// Tokens de réflexion permis par réponse (0 = réflexion coupée).
    reflexion: usize,
    /// Limite plus basse pour les prochaines réponses, selon la demande.
    plafond: usize,
    /// Répondre directement au prochain message, même si la réflexion est permise.
    direct: bool,
    fin_reflexion: FinReflexion,
    /// Hésitations permises dans une réponse avant de l'arrêter ; `None` : sans limite.
    doutes_max: Option<usize>,
    /// Finir son tour sans rien dire est permis.
    silence_permis: bool,
    /// Rien n'a encore été dit à Jérémie dans ce tour.
    reponse_due: bool,
    /// La génération en cours continue un texte déjà commencé : ses premières lignes vides
    /// comptent.
    suite: bool,
    /// Le contexte s'arrête entre deux tours (invite lue d'avance) : rien à refermer.
    entre_tours: bool,
    /// Début d'un message pas encore envoyé, déjà lu dans le cache après `n_past`.
    avance: Vec<LlamaToken>,
    /// Couches à fenêtre glissante telles qu'elles étaient à `n_past`, avant l'avance :
    /// elles seules ne savent pas revenir loin en arrière. Les couches récurrentes, elles, ne
    /// reviennent jamais en arrière et ont aussi besoin de ce repère.
    repere: Option<SeqState>,
    /// Couches récurrentes à la fin de l'avance (modèles hybrides, comme Qwen4).
    repere_avance: Option<SeqState>,
    /// Largeur de cette fenêtre (0 : le modèle n'en a pas).
    fenetre: i32,
    /// Le modèle a des couches récurrentes.
    recurrent: bool,
    /// Invite et outils déjà lus une fois : les remettre est immédiat, les relire prend des
    /// secondes (nouvelle discussion, résumé, conversation rouverte).
    tete: Option<Tete>,
    /// [`Self::tete`] vient d'être lue : à garder pour la prochaine fois.
    tete_neuve: bool,
    /// Travail à part en cours : son invite ne remplace pas [`Self::tete`].
    a_part: bool,
    /// Lecture faite d'avance : personne n'attend, elle s'étale pour ne pas chauffer la carte.
    d_avance: bool,
    /// Le prochain message est une note du programme, au milieu d'un long texte.
    enchaine: bool,
    /// Voir `sans_attente`.
    seule: bool,
    /// Voir [`Self::passer_a`] : cette lecture s'arrête au signal, et ce qui en est déjà lu.
    interruptible: bool,
    tete_en_cours: Option<Tete>,
    /// Voir `garder_libre` : octets à laisser, dernier regard, et s'il était déjà sous le seuil.
    a_garder: usize,
    place_vue: Instant,
    place_basse: bool,
    /// Un expert est actif : ce qu'il lit ne vaut que pour lui.
    expert: bool,
}

/// Le début d'un contexte neuf, tel que le modèle l'a lu.
struct Tete {
    tokens: Vec<LlamaToken>,
    etat: SeqState,
}

/// En dessous, relire coûte moins que garder.
const TETE_MIN: usize = 512;

impl<'e> Model<'e> {
    /// Charge un adaptateur LoRA (« expert ») pour ce modèle. À faire avant
    /// d'ouvrir une session.
    pub fn load_lora(&mut self, path: &std::path::Path) -> Result<LlamaLoraAdapter> {
        self.model
            .lora_adapter_init(path)
            .with_context(|| format!("chargement de l'adaptateur LoRA {}", path.display()))
    }

    /// Ouvre une conversation.
    pub fn chat(
        &self,
        opts: &SessionOptions,
        system: &str,
        temperature: f32,
    ) -> Result<ChatSession<'_>> {
        let ctx = self.new_context(opts)?;
        let famille = self.famille();
        let sampler = echantillonneur(temperature, famille);
        Ok(ChatSession {
            predicteur: None,
            ctx,
            opts: opts.clone(),
            model: &self.model,
            sampler,
            system: system.to_owned(),
            n_ctx: opts.n_ctx as usize,
            n_batch: self.taille_lot(opts) as usize,
            n_past: 0,
            occupe: 0,
            close_pending: false,
            outils: Vec::new(),
            annonce: String::new(),
            pending_call: None,
            appel_illisible: None,
            stop: None,
            amorce: Vec::new(),
            reflexion: 0,
            plafond: usize::MAX,
            direct: false,
            fin_reflexion: FinReflexion::default(),
            doutes_max: None,
            silence_permis: false,
            reponse_due: true,
            suite: false,
            entre_tours: false,
            famille,
            avance: Vec::new(),
            repere: None,
            repere_avance: None,
            fenetre: fenetre_glissante(&self.model),
            recurrent: self.model.is_hybrid() || self.model.is_recurrent(),
            tete: None,
            tete_neuve: false,
            a_part: false,
            d_avance: false,
            enchaine: false,
            seule: false,
            interruptible: false,
            tete_en_cours: None,
            a_garder: 0,
            place_vue: Instant::now(),
            place_basse: false,
            expert: false,
        })
    }
}

fn fenetre_glissante(m: &LlamaModel) -> i32 {
    m.meta_val_str("general.architecture")
        .and_then(|a| m.meta_val_str(&format!("{a}.attention.sliding_window")))
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

fn echantillonneur(temperature: f32, famille: Famille) -> LlamaSampler {
    if temperature <= 0.0 {
        LlamaSampler::greedy()
    } else {
        LlamaSampler::chain_simple([
            LlamaSampler::top_k(famille.top_k()),
            LlamaSampler::top_p(0.95, 1),
            LlamaSampler::temp(temperature),
            LlamaSampler::dist(AU_HASARD),
        ])
    }
}

/// `LLAMA_DEFAULT_SEED` : llama.cpp tire une graine neuve, aussi à chaque remise à zéro. Une
/// graine fixe y revenait au départ : la même question donnait toujours la même réponse.
const AU_HASARD: u32 = u32::MAX;

impl<'m> ChatSession<'m> {
    /// Branche l'assistant du modèle, qui devine les tokens pour écrire plus vite.
    pub fn accelerer(&mut self, assistant: Model<'m>) -> Result<()> {
        // SAFETY: `predicteur` est déclaré avant `ctx`, donc détruit avant lui, et `ctx` ne
        // quitte jamais la session.
        self.predicteur = Some(unsafe {
            Predicteur::brancher(self.model, assistant, &mut self.ctx, &self.opts)?
        });
        Ok(())
    }

    /// Débranche l'assistant et rend sa mémoire.
    pub fn ralentir(&mut self) {
        self.predicteur = None;
    }

    /// Débranche l'assistant s'il ne reste pas `besoin` octets libres sur la carte, avant un
    /// travail qui en prendra davantage.
    pub fn faire_place(&mut self, besoin: usize) {
        if !self.acceleree() {
            return;
        }
        // llama.cpp est déjà démarré : on ne fait que le retrouver.
        let libre = crate::Engine::new(false)
            .ok()
            .and_then(|e| e.gpu_free_memory());
        if libre.is_some_and(|l| l < besoin) {
            tracing::info!("carte presque pleine : assistant débranché");
            self.ralentir();
        }
    }

    /// Pendant qu'elle écrit aussi, l'assistant est rendu si la carte passe sous `besoin` octets
    /// libres deux regards de suite : un programme qu'il ouvre passe d'abord.
    pub fn garder_libre(&mut self, besoin: usize) {
        self.a_garder = besoin;
    }

    fn regarder_la_place(&mut self) -> Result<()> {
        if self.a_garder == 0
            || self.predicteur.is_none()
            || self.place_vue.elapsed() < Duration::from_secs(2)
        {
            return Ok(());
        }
        self.place_vue = Instant::now();
        let libre = crate::Engine::new(false)
            .ok()
            .and_then(|e| e.gpu_free_memory());
        if libre.is_none_or(|l| l >= self.a_garder) {
            self.place_basse = false;
        } else if !std::mem::replace(&mut self.place_basse, true) {
            // Une pointe peut-être : le prochain regard le dira.
        } else {
            tracing::info!("carte presque pleine pendant qu'elle écrit : assistant débranché");
            if let Some(p) = self.predicteur.as_mut() {
                p.retirer(&mut self.ctx, self.n_past)?;
            }
            self.ralentir();
            self.place_basse = false;
        }
        Ok(())
    }

    /// L'assistant est branché.
    pub fn acceleree(&self) -> bool {
        self.predicteur.is_some()
    }

    /// Devinettes de la dernière réponse, pour le journal : justes, faites, et si l'assistant a
    /// cessé de deviner parce qu'il se trompait trop.
    pub fn devinettes(&self) -> String {
        match &self.predicteur {
            Some(p) => p.compte(),
            None => "sans assistant".into(),
        }
    }

    /// Part des devinettes justes de la dernière réponse.
    pub fn devinettes_justes(&self) -> Option<f32> {
        self.predicteur.as_ref().and_then(Predicteur::reussite)
    }

    /// Ajoute à la conversation un token qu'elle vient d'écrire. Rend l'index des
    /// probabilités du suivant.
    fn ecrire(&mut self, tok: LlamaToken, batch: &mut LlamaBatch<'_>) -> Result<i32> {
        crate::chaleur::souffler(self.stop.as_deref(), Travail::Ecriture);
        self.regarder_la_place()?;
        let idx = match self.predicteur.as_mut() {
            Some(p) => {
                let place = self.occupe + 2 < self.n_ctx;
                p.avancer(&mut self.ctx, batch, tok, self.n_past, place)?
            }
            None => {
                batch.clear();
                batch.add(tok, self.n_past, &[0], true)?;
                self.ctx.decode(batch).context("génération")?;
                0
            }
        };
        self.n_past += 1;
        self.occupe += 1;
        Ok(idx)
    }

    /// Signal d'arrêt : une fois levé, la réponse en cours s'arrête au token suivant.
    pub fn set_stop(&mut self, stop: Option<Arc<AtomicBool>>) {
        self.stop = stop;
    }

    /// Repart d'un contexte vide avec une nouvelle invite, ses outils et des échanges
    /// déjà passés (relus avec le prochain message). `reflexion` : tokens de réflexion
    /// permis par réponse, 0 pour répondre directement.
    pub fn preparer(
        &mut self,
        systeme: &str,
        outils: &[ToolSpec],
        amorce: Vec<Turn>,
        reflexion: usize,
    ) {
        self.reset();
        self.system = systeme.to_owned();
        self.outils = outils.to_vec();
        self.amorce = amorce;
        self.reflexion = reflexion;
    }

    /// Réfléchir ou non avant de répondre au prochain message (sans effet si la session
    /// a été préparée sans réflexion).
    pub fn set_direct(&mut self, direct: bool) {
        self.direct = direct;
    }

    /// Ce qu'on attend des prochaines réponses. `silence` : n'avoir rien à dire est permis.
    /// `deja_dit` : elle a déjà parlé dans ce tour, elle peut le finir sans un mot de plus.
    pub fn attendre_reponse(&mut self, silence: bool, deja_dit: bool) {
        self.silence_permis = silence;
        self.reponse_due = !silence && !deja_dit;
    }

    /// Comment fermer une réflexion trop longue (pour les comparer).
    pub fn fermer_reflexion(&mut self, fin: FinReflexion) {
        self.fin_reflexion = fin;
    }

    /// Au-delà de `max` hésitations dans une réponse, le modèle s'arrête et dit où il bloque.
    /// Éteint au départ.
    pub fn arreter_les_doutes(&mut self, max: Option<usize>) {
        self.doutes_max = max;
    }

    /// Réflexion permise aux prochaines réponses, en tokens, dans la limite donnée à
    /// [`preparer`](Self::preparer).
    pub fn plafonner_reflexion(&mut self, tokens: usize) {
        self.plafond = tokens;
    }

    /// Nombre de tokens d'un texte.
    pub fn compter(&self, texte: &str) -> usize {
        self.model
            .vocab()
            .tokenize(texte.as_bytes(), false, true)
            .len()
    }

    /// Taille du contexte, en tokens.
    pub fn n_ctx(&self) -> usize {
        self.n_ctx
    }

    /// Travail à part dans le **même** contexte (coup d'œil, tâche de fond, relecture) :
    /// la conversation est mise de côté en mémoire vive, puis remise en place. Un second
    /// contexte ne tiendrait pas sur la carte à côté du premier.
    ///
    /// Si elle ne peut pas être remise en place, le contexte reste vide (`ctx_used() == 0`) :
    /// l'appelant la reconstruit avec [`Self::preparer`].
    pub fn a_part<T>(
        &mut self,
        systeme: &str,
        outils: &[ToolSpec],
        temperature: f32,
        stop: Option<Arc<AtomicBool>>,
        travail: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let etat = (self.n_past > 0).then(|| self.sauver());
        let system = std::mem::take(&mut self.system);
        let anciens_outils = std::mem::take(&mut self.outils);
        let amorce = std::mem::take(&mut self.amorce);
        let reflexion = self.reflexion;
        let ancien_stop = std::mem::replace(&mut self.stop, stop);
        let sampler = std::mem::replace(
            &mut self.sampler,
            echantillonneur(temperature, self.famille),
        );
        self.preparer(systeme, outils, Vec::new(), 0);

        let dedans = std::mem::replace(&mut self.a_part, true);
        let r = travail(self);
        self.a_part = dedans;

        self.reset();
        self.system = system;
        self.outils = anciens_outils;
        self.amorce = amorce;
        self.reflexion = reflexion;
        self.stop = ancien_stop;
        self.sampler = sampler;
        if let Some(e) = etat {
            if let Err(err) = self.restaurer(&e) {
                tracing::warn!("conversation à relire : {err:#}");
                self.reset();
            }
        }
        r
    }

    /// Active un adaptateur LoRA avec l'intensité donnée (1.0 = normale).
    pub fn set_lora(&mut self, adapter: &mut LlamaLoraAdapter, scale: f32) -> Result<()> {
        self.ctx
            .lora_adapter_set(adapter, scale)
            .context("activation de l'adaptateur LoRA")?;
        self.expert = true;
        Ok(())
    }

    /// Désactive tout adaptateur LoRA (le modèle de base répond seul).
    pub fn clear_lora(&mut self, adapter: &mut LlamaLoraAdapter) -> Result<()> {
        self.ctx
            .lora_adapter_remove(adapter)
            .context("retrait de l'adaptateur LoRA")?;
        self.expert = false;
        Ok(())
    }

    /// Copie l'état de la conversation (à restaurer dans une session ouverte avec le
    /// même modèle, la même invite système et les mêmes outils).
    pub fn sauver(&mut self) -> EtatSession {
        self.oublier_avance();
        let taille = self.ctx.state_size();
        let mut data = vec![0u8; taille];
        let n = self.ctx.copy_state_data(&mut data);
        data.truncate(n);
        EtatSession {
            data,
            n_past: self.n_past,
            occupe: self.occupe,
            close_pending: self.close_pending,
            entre_tours: self.entre_tours,
        }
    }

    /// Restaure un état copié par [`sauver`](Self::sauver).
    pub fn restaurer(&mut self, etat: &EtatSession) -> Result<()> {
        if etat.n_past == 0 {
            return Ok(());
        }
        self.oublier_avance();
        // SAFETY : données produites par `copy_state_data` pour ce même modèle.
        let lu = unsafe { self.ctx.set_state_data(&etat.data) };
        if lu == 0 {
            bail!("état de la conversation illisible");
        }
        self.n_past = etat.n_past;
        self.occupe = etat.occupe;
        self.close_pending = etat.close_pending;
        self.entre_tours = etat.entre_tours;
        self.pending_call = None;
        self.appel_illisible = None;
        Ok(())
    }

    /// Rend une conversation déjà écrite (invite système de la session + `history`,
    /// qui finit par un message de l'utilisateur) et génère la réponse suivante.
    /// La session est remise à zéro avant.
    pub fn ask_conversation(&mut self, history: &[Turn], max_tokens: usize) -> Result<String> {
        self.reset();
        let text = self.conversation_text(history);
        Ok(self.eval_text(text, max_tokens, |_| {})?.0)
    }

    fn conversation_text(&self, history: &[Turn]) -> String {
        let mut turns = self.famille.entete(&self.system, &[], 0);
        turns.extend(history.iter().cloned());
        self.rendre(&turns)
    }

    /// Réflexion demandée pour la réponse à venir.
    fn volonte(&self) -> Reflexion {
        Reflexion {
            budget: self.reflexion,
            direct: self.direct,
        }
    }

    /// Conversation suivie de l'ouverture de la réponse, au format attendu par ce modèle.
    fn rendre(&self, turns: &[Turn]) -> String {
        self.famille.tours(turns) + &self.famille.ouvrir_reponse(self.volonte())
    }

    /// Perte moyenne par token (log-vraisemblance négative, en nats) de `answer` comme
    /// réponse du modèle à `history`, fin de tour comprise. Sert au banc de tests :
    /// plus elle est basse, plus le modèle (avec son expert) trouve cette réponse
    /// naturelle. La session est remise à zéro avant et après.
    ///
    /// La session doit être ouverte avec `toutes_sorties`.
    pub fn perte(&mut self, history: &[Turn], answer: &str) -> Result<f64> {
        if !self.opts.toutes_sorties {
            bail!("session ouverte sans toutes les sorties");
        }
        self.reset();
        let vocab = self.model.vocab();
        let prompt = vocab.tokenize(self.conversation_text(history).as_bytes(), true, true);
        let suite = vocab.tokenize(
            format!("{}{}", answer.trim(), self.famille.fin_tour()).as_bytes(),
            false,
            true,
        );
        if suite.is_empty() {
            bail!("réponse vide");
        }
        let tous: Vec<_> = prompt.iter().chain(suite.iter()).copied().collect();
        if tous.len() > self.n_ctx {
            bail!(
                "exemple trop long ({} tokens, contexte {})",
                tous.len(),
                self.n_ctx
            );
        }
        // Le logit à la position p prédit le token p + 1 : on en a besoin de la
        // dernière position du prompt jusqu'à l'avant-dernière de la réponse.
        let premier = prompt.len() - 1;
        let mut total = 0.0f64;
        let mut batch = LlamaBatch::new(self.n_batch, 1);
        for (c, morceau) in tous.chunks(self.n_batch).enumerate() {
            batch.clear();
            let debut = c * self.n_batch;
            let mut voulus = Vec::new();
            for (i, &tok) in morceau.iter().enumerate() {
                let pos = debut + i;
                let logits = pos >= premier && pos + 1 < tous.len();
                batch.add(tok, pos as i32, &[0], logits)?;
                if logits {
                    voulus.push((i as i32, tous[pos + 1]));
                }
            }
            self.ctx
                .decode(&mut batch)
                .context("lecture pour la perte")?;
            for (i, cible) in voulus {
                let l = self.ctx.logits_ith(i);
                let max = l.iter().copied().fold(f32::NEG_INFINITY, f32::max) as f64;
                let somme: f64 = l.iter().map(|&x| (x as f64 - max).exp()).sum();
                let lp = l[cible.0 as usize] as f64 - max - somme.ln();
                total -= lp;
            }
        }
        self.reset();
        Ok(total / suite.len() as f64)
    }

    /// Oublie la conversation (vide le cache KV).
    pub fn reset(&mut self) {
        if let Some(p) = self.predicteur.as_mut() {
            p.commencer();
        }
        self.ctx.clear_kv_cache();
        self.avance.clear();
        self.repere = None;
        self.repere_avance = None;
        self.n_past = 0;
        self.occupe = 0;
        self.close_pending = false;
        self.entre_tours = false;
        self.pending_call = None;
        self.appel_illisible = None;
        // Un contexte neuf déclare tous ses outils en tête.
        self.annonce.clear();
        self.sampler.reset();
    }

    /// Ajoute des outils à une conversation commencée, sans la relire : ils sont annoncés par
    /// un tour du système avant le prochain message.
    pub fn ajouter_outils(&mut self, consignes: &str, outils: &[ToolSpec]) {
        self.outils.extend(outils.iter().cloned());
        if self.n_past > 0 {
            let tours = self.famille.entete(consignes, outils, 0);
            self.annonce.push_str(&self.famille.tours(&tours));
        }
    }

    /// Un nouveau message arrive alors qu'un appel d'outil attendait sa réponse :
    /// on referme le tour du modèle.
    fn abandon_tool_call(&mut self) {
        if std::mem::take(&mut self.entre_tours) {
            return;
        }
        if self.pending_call.take().is_some() || (self.n_past > 0 && !self.close_pending) {
            self.close_pending = true;
        }
    }

    /// Appel d'outil demandé par le modèle à la fin de la dernière réponse : la
    /// réponse est alors incomplète et doit être poursuivie par
    /// [`tool_response`](Self::tool_response).
    pub fn take_tool_call(&mut self) -> Option<ToolCall> {
        self.pending_call.take()
    }

    /// Pourquoi l'appel d'outil qu'il vient d'écrire est perdu, s'il l'est.
    pub fn prendre_appel_illisible(&mut self) -> Option<String> {
        self.appel_illisible.take()
    }

    /// Donne au modèle le résultat d'un outil (et éventuellement des images, par
    /// exemple une capture d'écran) ; il poursuit sa réponse dans le même tour.
    pub fn tool_response(
        &mut self,
        name: &str,
        response: &serde_json::Value,
        images: Option<(&mut Vision, &[ImageInput<'_>])>,
        max_tokens: usize,
        on_text: impl FnMut(&str),
    ) -> Result<(String, GenStats)> {
        match images {
            Some((vision, imgs)) if !imgs.is_empty() => {
                let bitmaps = load_bitmaps(vision, imgs)?;
                let marques = format!("{}\n", mtmd_default_marker()).repeat(imgs.len());
                let text = self
                    .famille
                    .resultat_outil(name, response, &marques, self.volonte());
                self.eval_multimodal(vision, text, &bitmaps, max_tokens, on_text)
            }
            _ => {
                let text = self
                    .famille
                    .resultat_outil(name, response, "", self.volonte());
                self.eval_text(text, max_tokens, on_text)
            }
        }
    }

    /// Donne le résultat d'un outil, puis un nouveau message ([`ask`](Self::ask)) : pour des
    /// outils qui viennent d'être ajoutés, par exemple.
    pub fn ask_apres_outil(
        &mut self,
        nom: &str,
        resultat: &serde_json::Value,
        user: &str,
        max_tokens: usize,
        on_text: impl FnMut(&str),
    ) -> Result<(String, GenStats)> {
        let clos = self.famille.resultat_clos(nom, resultat);
        self.pending_call = None;
        self.appel_illisible = None;
        self.close_pending = true;
        let text = clos + &self.turn_text(user);
        self.eval_text(text, max_tokens, on_text)
    }

    /// Tokens occupés dans le contexte.
    pub fn ctx_used(&self) -> usize {
        self.occupe
    }

    /// Construit le texte du tour de l'utilisateur (fermeture du tour précédent,
    /// invite système au premier tour, ouverture du tour du modèle).
    fn turn_text(&mut self, user: &str) -> String {
        let mut text = String::new();
        if self.close_pending {
            text.push_str(self.famille.fin_tour());
            text.push('\n');
        }
        let mut turns = if self.n_past == 0 {
            self.tours_de_tete()
        } else {
            Vec::new()
        };
        turns.push(Turn {
            role: Role::User,
            content: user.to_owned(),
        });
        text.push_str(&std::mem::take(&mut self.annonce));
        text.push_str(&self.rendre(&turns));
        text
    }

    /// Ce qui ouvre un contexte neuf : invite système, outils, échanges à rejouer.
    fn tours_de_tete(&self) -> Vec<Turn> {
        let mut turns = self
            .famille
            .entete(&self.system, &self.outils, self.reflexion);
        turns.extend(self.amorce.iter().cloned());
        turns
    }

    /// Lit d'avance l'invite, les outils et les échanges à rejouer, pour que la première
    /// réponse n'attende pas. Sans effet si le contexte est déjà commencé.
    pub fn prechauffer(&mut self) -> Result<()> {
        if self.n_past > 0 {
            return Ok(());
        }
        let turns = self.tours_de_tete();
        if turns.is_empty() {
            return Ok(());
        }
        let text = self.famille.tours(&turns);
        let tokens = self.model.vocab().tokenize(text.as_bytes(), true, true);
        self.check_room(tokens.len())?;
        self.oublier_avance();
        // Rien n'est écrit juste après : l'invite seule peut être reprise en entier.
        let deja = self.lire_tete(&tokens, true)?;
        self.n_past = deja as i32;
        self.occupe = deja;
        self.lire(&tokens[deja..])?;
        self.entre_tours = true;
        Ok(())
    }

    /// Juste après avoir remis un contexte de départ déjà lu : la carte n'a encore rien calculé, et
    /// prépare ses programmes au premier passage. Une réponse de quelques mots, jetée, le fait
    /// maintenant : la vraie première réponse n'attend pas. Sans effet si la conversation est commencée.
    pub fn echauffer(&mut self) -> Result<()> {
        let intact = |s: &Self| {
            (s.tete.as_ref()).is_some_and(|t| t.tokens.len() as i32 == s.n_past) && s.n_past > 0
        };
        if !intact(self) {
            return Ok(());
        }
        let r = self.ask("Bonjour", 12, |_| {});
        self.reset();
        self.prechauffer()?;
        r.map(|_| ())
    }

    /// Comme [`Self::prechauffer`], pendant un silence : étalé pour ne pas chauffer la carte, et
    /// arrêté par `stop`. Faux si interrompu : le contexte est alors vide.
    pub fn prechauffer_au_calme(&mut self, stop: &Arc<AtomicBool>) -> Result<bool> {
        let dedans = std::mem::replace(&mut self.a_part, true);
        let ancien = self.stop.replace(Arc::clone(stop));
        let r = self.prechauffer();
        self.stop = ancien;
        self.a_part = dedans;
        if r.is_err() {
            self.reset();
        }
        match r {
            Err(e) if e.is::<LectureArretee>() => Ok(false),
            r => r.map(|()| true),
        }
    }

    /// Change d'invite, d'outils et d'échanges à rejouer, sans faire attendre : si `stop` se lève,
    /// la conversation d'avant est remise telle quelle (faux), et ce qui est déjà lu de la
    /// nouvelle invite sert à la fois suivante.
    pub fn passer_a(
        &mut self,
        systeme: &str,
        outils: &[ToolSpec],
        amorce: Vec<Turn>,
        reflexion: usize,
        stop: &Arc<AtomicBool>,
    ) -> Result<bool> {
        let etat = (self.n_past > 0).then(|| self.sauver());
        let avant = (
            std::mem::take(&mut self.system),
            std::mem::take(&mut self.outils),
            std::mem::take(&mut self.amorce),
            self.reflexion,
            std::mem::take(&mut self.annonce),
            self.tete.take(),
        );
        self.preparer(systeme, outils, amorce, reflexion);
        let ancien = self.stop.replace(Arc::clone(stop));
        self.interruptible = true;
        let r = self.lire_nouvelle_tete().and_then(|()| self.prechauffer());
        self.interruptible = false;
        self.stop = ancien;
        match r {
            Ok(()) => {
                self.tete_en_cours = None;
                return Ok(true);
            }
            Err(e) if !e.is::<LectureArretee>() => {
                self.reset();
                return Err(e);
            }
            Err(_) => {}
        }
        // Lue en entier mais pas ses échanges : elle resservira aussi.
        if let Some(t) = self.tete.take() {
            self.tete_en_cours = Some(t);
        }
        self.reset();
        (
            self.system,
            self.outils,
            self.amorce,
            self.reflexion,
            self.annonce,
            self.tete,
        ) = avant;
        if let Some(e) = etat {
            if let Err(e) = self.restaurer(&e) {
                self.reset();
                return Err(e);
            }
        }
        Ok(false)
    }

    /// Lit l'invite et les outils en reprenant ce qu'un essai interrompu en avait lu. Le contexte
    /// finit vide : la suite les remet d'un coup.
    fn lire_nouvelle_tete(&mut self) -> Result<()> {
        let texte = self.texte_de_tete();
        let tokens = self.model.vocab().tokenize(texte.as_bytes(), true, true);
        self.check_room(tokens.len())?;
        let mut lus = 0;
        if let Some(t) = self.tete_en_cours.take() {
            if tokens.starts_with(&t.tokens) && self.ctx.state_seq_set(&t.etat, 0).is_ok() {
                lus = t.tokens.len();
            } else {
                self.ctx.clear_kv_cache();
            }
        }
        let r = if lus < tokens.len() {
            self.lire_a(&tokens[lus..], lus as i32).map(|_| ())
        } else {
            Ok(())
        };
        let fait = (self.ctx.kv_cache_seq_pos_max(0) + 1).max(0) as usize;
        let garde = (self.ctx)
            .state_seq_get(0, LlamaStateSeqFlags::empty())
            .ok()
            .filter(|_| fait > 0 && fait <= tokens.len())
            .map(|etat| Tete {
                tokens: tokens[..fait].to_vec(),
                etat,
            });
        self.ctx.clear_kv_cache();
        if let Err(e) = r {
            self.tete_en_cours = garde;
            return Err(e);
        }
        self.tete = garde;
        self.tete_neuve = self.tete.is_some();
        Ok(())
    }

    /// L'invite et les outils tels que le modèle vient de les lire, en octets, pour les
    /// remettre au prochain lancement ([`Self::rendre_tete`]). `None` : rien de neuf.
    pub fn tete_a_garder(&mut self) -> Option<Vec<u8>> {
        if !std::mem::take(&mut self.tete_neuve) {
            return None;
        }
        let t = self.tete.as_ref()?;
        let mut v = Vec::with_capacity(4 + 4 * t.tokens.len() + t.etat.byte_len());
        v.extend_from_slice(&(t.tokens.len() as u32).to_le_bytes());
        for x in &t.tokens {
            v.extend_from_slice(&x.0.to_le_bytes());
        }
        v.extend_from_slice(t.etat.as_bytes());
        Some(v)
    }

    /// L'invite et les outils en place sont-ils déjà lus ?
    pub fn tete_prete(&self) -> bool {
        let texte = self.texte_de_tete();
        self.tete
            .as_ref()
            .is_some_and(|t| t.tokens == self.model.vocab().tokenize(texte.as_bytes(), true, true))
    }

    fn texte_de_tete(&self) -> String {
        self.famille.tours(
            &self
                .famille
                .entete(&self.system, &self.outils, self.reflexion),
        )
    }

    /// Rend ce qu'a donné [`Self::tete_a_garder`], avec le même programme et le même modèle.
    /// Ne sert que si l'invite et les outils sont restés les mêmes, au token près.
    pub fn rendre_tete(&mut self, octets: &[u8]) -> bool {
        let Some((n, reste)) = octets.split_first_chunk::<4>() else {
            return false;
        };
        let Some((tokens, etat)) = reste.split_at_checked(u32::from_le_bytes(*n) as usize * 4)
        else {
            return false;
        };
        self.tete = Some(Tete {
            tokens: tokens
                .chunks_exact(4)
                .map(|c| LlamaToken(i32::from_le_bytes([c[0], c[1], c[2], c[3]])))
                .collect(),
            etat: SeqState::from_bytes(etat.to_vec(), LlamaStateSeqFlags::empty()),
        });
        true
    }

    /// Fait entrer des tokens dans le contexte. Rend l'index du dernier dans son lot.
    fn lire(&mut self, tokens: &[LlamaToken]) -> Result<i32> {
        self.oublier_avance();
        let deja = if self.n_past == 0 {
            self.lire_tete(tokens, false)?
        } else {
            0
        };
        self.n_past += deja as i32;
        self.occupe += deja;
        let tokens = &tokens[deja..];
        let dernier = self.lire_a(tokens, self.n_past)?;
        self.n_past += tokens.len() as i32;
        self.occupe += tokens.len();
        Ok(dernier)
    }

    /// Contexte vide : remet l'invite et les outils tels qu'ils ont déjà été lus, ou les lit et
    /// en garde une copie. Rend le nombre de tokens faits ; il en reste toujours à lire, sauf
    /// avec `seule`.
    fn lire_tete(&mut self, tokens: &[LlamaToken], seule: bool) -> Result<usize> {
        let assez = |n: usize| tokens.len() > n || seule && tokens.len() == n;
        if self.expert {
            return Ok(0);
        }
        if let Some(t) = &self.tete {
            let n = t.tokens.len();
            if assez(n) && tokens.starts_with(&t.tokens) {
                if self.ctx.state_seq_set(&t.etat, 0).is_ok() {
                    return Ok(n);
                }
                self.ctx.clear_kv_cache();
                self.tete = None;
            }
        }
        if self.a_part {
            return Ok(0);
        }
        let texte = self.texte_de_tete();
        let tete = self.model.vocab().tokenize(texte.as_bytes(), true, true);
        let n = tete.len();
        if n < TETE_MIN || !assez(n) || !tokens.starts_with(&tete) {
            return Ok(0);
        }
        self.lire_a(&tete, 0)?;
        self.tete = self
            .ctx
            .state_seq_get(0, LlamaStateSeqFlags::empty())
            .ok()
            .map(|etat| Tete { tokens: tete, etat });
        self.tete_neuve = self.tete.is_some();
        Ok(n)
    }

    /// Lit des tokens à partir de `pos`, sans avancer la conversation.
    fn lire_a(&mut self, tokens: &[LlamaToken], mut pos: i32) -> Result<i32> {
        let mut batch = LlamaBatch::new(self.n_batch, 1);
        // Entre deux morceaux d'un long texte, il lit déjà : une note courte peut s'étaler (moins
        // d'une seconde), au lieu de faire bondir une carte chaude d'avoir écrit.
        let note = std::mem::take(&mut self.enchaine) && tokens.len() <= self.n_batch;
        let mut travail = if note {
            Travail::Avance(usize::MAX)
        } else if (self.d_avance || self.seule || (self.a_part && self.stop.is_some()))
            && !crate::chaleur::pressee()
        {
            Travail::Avance(tokens.len())
        } else {
            Travail::Lecture(tokens.len())
        };
        crate::chaleur::noter_lecture(if note {
            Travail::Avance(tokens.len())
        } else {
            travail
        });
        for chunk in tokens.chunks(self.n_batch) {
            // Une pensée de fond laisse la place tout de suite : son contexte est jeté après.
            if (self.a_part || self.interruptible)
                && (self.stop.as_ref()).is_some_and(|s| s.load(Ordering::SeqCst))
            {
                return Err(LectureArretee.into());
            }
            batch.clear();
            let last = chunk.len() - 1;
            for (i, &tok) in chunk.iter().enumerate() {
                batch.add(tok, pos, &[0], i == last)?;
                pos += 1;
            }
            if crate::chaleur::ralentit() {
                self.ctx.synchronize();
            }
            crate::chaleur::souffler(self.stop.as_deref(), travail);
            travail = Travail::Suite;
            self.ctx.decode(&mut batch).context("lecture du message")?;
        }
        Ok(batch.n_tokens() - 1)
    }

    /// Ne garde du cache que la conversation et les `garder` premiers tokens de l'avance.
    /// Si les couches à fenêtre glissante ont déjà perdu ce qui précède, l'avance entière
    /// est abandonnée et ces couches reprennent leur repère.
    fn reculer(&mut self, garder: usize) {
        let garder = garder.min(self.avance.len());
        let pos = self.n_past + garder as i32;
        let retire = self.ctx.clear_kv_cache_seq(Some(0), Some(pos as u32), None);
        let intact = matches!(retire, Ok(true))
            && (self.fenetre == 0
                || pos == 0
                // Vide (-1), ou commençant trop tard : la fenêtre a déjà glissé plus loin.
                || (0..=(pos - self.fenetre).max(0)).contains(&self.ctx.kv_cache_seq_pos_min(0)));
        if intact {
            self.avance.truncate(garder);
            return;
        }
        if garder == self.avance.len() && Self::remettre(&mut self.ctx, &self.repere_avance, pos) {
            return;
        }
        self.avance.clear();
        let remis = Self::remettre(&mut self.ctx, &self.repere, self.n_past);
        if !remis {
            tracing::warn!("message lu d'avance impossible à retirer : conversation à relire");
            self.reset();
        }
    }

    /// Remet les couches qui ne reviennent pas en arrière telles qu'elles étaient à `pos`, et
    /// retire des autres ce qui suit.
    fn remettre(ctx: &mut LlamaContext<'_>, repere: &Option<SeqState>, pos: i32) -> bool {
        repere.as_ref().is_some_and(|r| {
            ctx.state_seq_set(r, 0).is_ok()
                && matches!(
                    ctx.clear_kv_cache_seq(Some(0), Some(pos as u32), None),
                    Ok(true)
                )
        })
    }

    fn oublier_avance(&mut self) {
        if !self.avance.is_empty() {
            self.reculer(0);
        }
        self.repere = None;
        self.repere_avance = None;
    }

    /// Garde de l'avance ce que `tokens` a en commun avec elle. Rend le nombre de tokens
    /// déjà lus (au moins un reste à lire).
    fn reprendre_avance(&mut self, tokens: &[LlamaToken]) -> usize {
        if self.avance.is_empty() {
            return 0;
        }
        self.reculer(communs(&self.avance, tokens).min(tokens.len().saturating_sub(1)));
        let n = self.avance.len();
        self.n_past += n as i32;
        self.occupe += n;
        self.avance.clear();
        self.repere = None;
        self.repere_avance = None;
        n
    }

    /// Lit le début d'un message que l'utilisateur n'a pas fini, puis demande au modèle s'il
    /// veut intervenir (`consigne`). La conversation n'en garde aucune trace ; le début lu
    /// reste prêt pour [`ask`](Self::ask), qui ne relit alors que la suite.
    ///
    /// `None` : interrompu, ou plus assez de place.
    pub fn sonder(
        &mut self,
        debut: &str,
        consigne: &str,
        max_tokens: usize,
        stop: &AtomicBool,
    ) -> Result<Option<String>> {
        self.d_avance = true;
        let r = self.sonder_avec(debut, consigne, max_tokens, stop, |s, question| {
            s.avis(question, max_tokens, stop)
        });
        self.d_avance = false;
        r
    }

    /// Personne n'attend ce qu'elle lit maintenant (elle agit d'elle-même, ou range) : la lecture
    /// s'étale sans rien afficher. Un message qui arrive lui rend sa vitesse (`chaleur::presser`).
    pub fn sans_attente(&mut self, seule: bool) {
        self.seule = seule;
    }

    /// Voir `enchaine`.
    pub fn enchainer(&mut self) {
        self.enchaine = true;
    }

    /// Lit d'avance un début de message, sans rien demander au modèle : comme
    /// [`sonder`](Self::sonder), il reste prêt pour [`ask`](Self::ask).
    pub fn lire_d_avance(&mut self, debut: &str, stop: &AtomicBool) -> Result<()> {
        self.d_avance = true;
        let r = self.sonder_avec(debut, "", 0, stop, |_, _| Ok(None::<()>));
        self.d_avance = false;
        r.map(|_| ())
    }

    /// Lit `message` d'avance et demande au modèle, par `consigne`, de choisir entre deux mots.
    /// Rend la part du premier face au second (0 à 1) sans rien écrire : un seul calcul. Comme
    /// avec [`sonder`](Self::sonder), la conversation n'en garde rien et le message reste lu.
    ///
    /// `None` : interrompu, plus assez de place, ou le modèle ne pense à aucun des deux.
    pub fn juger(
        &mut self,
        message: &str,
        consigne: &str,
        mots: (&str, &str),
        stop: &AtomicBool,
    ) -> Result<Option<f32>> {
        self.sonder_avec(message, consigne, 1, stop, |s, question| {
            let idx = s.lire_a(question, s.n_past + s.avance.len() as i32)?;
            let vocab = s.model.vocab();
            // Avec ou sans majuscule.
            let premiers = |mot: &str| -> Vec<LlamaToken> {
                let mut c = mot.chars();
                let grand: String = c
                    .next()
                    .map(|c| c.to_uppercase())
                    .into_iter()
                    .flatten()
                    .collect();
                [mot.to_owned(), grand + c.as_str()]
                    .iter()
                    .filter_map(|m| vocab.tokenize(m.as_bytes(), false, false).first().copied())
                    .collect()
            };
            let v: Vec<_> = s.ctx.candidates_ith(idx).collect();
            Ok(part(&v, &premiers(mots.0), &premiers(mots.1)))
        })
    }

    /// Le travail commun de [`sonder`](Self::sonder) et [`juger`](Self::juger) : `lire` reçoit
    /// la question à lire après l'avance.
    fn sonder_avec<T>(
        &mut self,
        debut: &str,
        consigne: &str,
        max_tokens: usize,
        stop: &AtomicBool,
        lire: impl FnOnce(&mut Self, &[LlamaToken]) -> Result<Option<T>>,
    ) -> Result<Option<T>> {
        if self.n_past == 0 {
            self.prechauffer()?;
        }
        let fin = format!("{}\n", self.famille.fin_tour());
        let fermeture = if self.n_past > 0 && !self.entre_tours {
            fin.as_str()
        } else {
            ""
        };
        let tour = |content: String| {
            self.famille.tours(&[Turn {
                role: Role::User,
                content,
            }])
        };
        let ouvert = tour(debut.to_owned());
        let ouvert = ouvert.strip_suffix(&fin).unwrap_or(&ouvert);
        let vocab = self.model.vocab();
        let premier = self.n_past == 0;
        let mut lus = vocab.tokenize(format!("{fermeture}{ouvert}").as_bytes(), premier, true);
        // La suite du message peut se coller au dernier mot et en changer le découpage.
        lus.pop();
        let texte = format!(
            "{fermeture}{}{}",
            tour(format!("{}\n\n{consigne}", debut.trim())),
            self.famille.ouvrir_reponse(Reflexion {
                budget: 0,
                direct: true,
            })
        );
        let tout = vocab.tokenize(texte.as_bytes(), premier, true);
        let n = communs(&lus, &tout);
        lus.truncate(n);
        if self.occupe + tout.len() + max_tokens + RESERVE_MIN > self.n_ctx {
            return Ok(None);
        }

        if self.avance.is_empty() {
            self.repere = if (self.fenetre > 0 || self.recurrent) && self.n_past > 0 {
                self.ctx
                    .state_seq_get(0, LlamaStateSeqFlags::PARTIAL_ONLY)
                    .ok()
            } else {
                None
            };
        } else {
            let avant = self.n_past;
            self.reculer(communs(&self.avance, &lus));
            if self.n_past != avant {
                return Ok(None);
            }
        }
        for morceau in lus[self.avance.len()..].chunks(self.n_batch) {
            if stop.load(Ordering::SeqCst) {
                return Ok(None);
            }
            self.lire_a(morceau, self.n_past + self.avance.len() as i32)?;
            self.avance.extend_from_slice(morceau);
        }
        self.repere_avance = if self.recurrent {
            self.ctx
                .state_seq_get(0, LlamaStateSeqFlags::PARTIAL_ONLY)
                .ok()
        } else {
            None
        };
        let r = lire(self, &tout[n..]);
        self.reculer(self.avance.len());
        r
    }

    /// La réponse courte de [`sonder`](Self::sonder), écrite après l'avance.
    fn avis(
        &mut self,
        question: &[LlamaToken],
        max_tokens: usize,
        stop: &AtomicBool,
    ) -> Result<Option<String>> {
        let vocab = self.model.vocab();
        let mut pos = self.n_past + self.avance.len() as i32;
        let mut idx = self.lire_a(question, pos)?;
        pos += question.len() as i32;
        let mut choix = LlamaSampler::greedy();
        let mut utf8 = Utf8Buffer::default();
        let mut avis = String::new();
        let mut batch = LlamaBatch::new(1, 1);
        for _ in 0..max_tokens {
            if stop.load(Ordering::SeqCst) {
                return Ok(None);
            }
            let tok = choix.sample(&self.ctx, idx);
            if vocab.is_eog(tok) || vocab.is_control(tok) {
                break;
            }
            // Un outil ou une réflexion : ces marques ne comptent pas comme jetons de contrôle,
            // et l'appel, coupé par la limite, passerait pour une phrase à dire.
            let brut = vocab.token_to_piece(tok, true, None);
            if [self.famille.appel().0, self.famille.pensee().0]
                .iter()
                .any(|m| brut == m.as_bytes())
            {
                break;
            }
            avis.push_str(&utf8.push(&vocab.token_to_piece(tok, false, None)));
            batch.clear();
            batch.add(tok, pos, &[0], true)?;
            pos += 1;
            crate::chaleur::souffler(Some(stop), Travail::Ecriture);
            self.ctx.decode(&mut batch).context("avis")?;
            idx = 0;
        }
        avis.push_str(&utf8.flush());
        Ok(Some(avis.trim().to_owned()))
    }

    fn check_room(&self, incoming: usize) -> Result<()> {
        let voulu = self.occupe + incoming + RESERVE_MIN;
        if voulu > self.n_ctx {
            return Err(ContextePlein {
                voulu,
                n_ctx: self.n_ctx,
            }
            .into());
        }
        Ok(())
    }

    /// Envoie un message et appelle `on_text` à chaque morceau de réponse.
    /// Un morceau vide signifie « efface ce qui a été affiché » : le modèle avait
    /// commencé par réfléchir à voix haute.
    /// Renvoie la réponse complète et ses statistiques.
    pub fn ask(
        &mut self,
        user: &str,
        max_tokens: usize,
        on_text: impl FnMut(&str),
    ) -> Result<(String, GenStats)> {
        self.abandon_tool_call();
        let text = self.turn_text(user);
        self.eval_text(text, max_tokens, on_text)
    }

    /// Reprend une réponse coupée faute de place : `user` est reposé dans un contexte neuf,
    /// et le modèle continue `debut` au mot près, sans réfléchir de nouveau. Ne rend que la
    /// suite.
    pub fn continuer(
        &mut self,
        user: &str,
        debut: &str,
        max_tokens: usize,
        on_text: impl FnMut(&str),
    ) -> Result<(String, GenStats)> {
        self.abandon_tool_call();
        let direct = std::mem::replace(&mut self.direct, true);
        let text = self.turn_text(user) + debut;
        self.direct = direct;
        self.suite = true;
        let r = self.eval_text(text, max_tokens, on_text);
        self.suite = false;
        r
    }

    /// Continue la dernière réponse, coupée par sa limite de longueur alors qu'il reste de la
    /// place dans le contexte. `None` s'il n'en reste pas assez.
    pub fn poursuivre(
        &mut self,
        max_tokens: usize,
        on_text: impl FnMut(&str),
    ) -> Result<Option<(String, GenStats)>> {
        if !self.close_pending || self.occupe + RESERVE_MIN > self.n_ctx {
            return Ok(None);
        }
        self.suite = true;
        let r = self.generate(0, 0.0, -1, max_tokens, on_text);
        self.suite = false;
        r.map(Some)
    }

    /// Lit un texte brut (au format du modèle) puis génère la suite.
    fn eval_text(
        &mut self,
        text: String,
        max_tokens: usize,
        on_text: impl FnMut(&str),
    ) -> Result<(String, GenStats)> {
        let tokens = self
            .model
            .vocab()
            .tokenize(text.as_bytes(), self.n_past == 0, true);
        let avant = self.n_past;
        let lus = self.reprendre_avance(&tokens);
        if self.n_past != avant + lus as i32 {
            bail!("conversation à relire");
        }
        self.check_room(tokens.len() - lus)?;

        // Lecture du message (de ce qui n'en a pas été lu d'avance).
        let t0 = Instant::now();
        let dernier = match self.lire(&tokens[lus..]) {
            Ok(d) => d,
            Err(e) if e.is::<LectureArretee>() => {
                return Ok((
                    String::new(),
                    GenStats {
                        interrompue: true,
                        ..GenStats::default()
                    },
                ))
            }
            Err(e) => return Err(e),
        };
        // La carte rend la main avant d'avoir fini : sans attendre, la fin de la lecture serait
        // comptée dans l'écriture, et une réponse courte paraîtrait lente.
        self.ctx.synchronize();
        let prompt_s = t0.elapsed().as_secs_f64();
        self.generate(tokens.len(), prompt_s, dernier, max_tokens, on_text)
    }

    /// Comme [`ask`](Self::ask), avec des images jointes au message (lues grâce au
    /// projecteur `mmproj` du modèle).
    pub fn ask_with_images(
        &mut self,
        vision: &mut Vision,
        images: &[ImageInput<'_>],
        user: &str,
        max_tokens: usize,
        on_text: impl FnMut(&str),
    ) -> Result<(String, GenStats)> {
        self.abandon_tool_call();
        let bitmaps = load_bitmaps(vision, images)?;
        let mut content = String::new();
        for _ in images {
            content.push_str(mtmd_default_marker());
            content.push('\n');
        }
        // Une fausse marque d'image dans le message décalerait les vraies.
        content.push_str(&user.replace(mtmd_default_marker(), "(image)"));
        let text = self.turn_text(&content);
        self.eval_multimodal(vision, text, &bitmaps, max_tokens, on_text)
    }

    /// Lit un texte contenant des marqueurs d'images, puis génère la suite.
    fn eval_multimodal(
        &mut self,
        vision: &mut Vision,
        text: String,
        bitmaps: &[MtmdBitmap],
        max_tokens: usize,
        on_text: impl FnMut(&str),
    ) -> Result<(String, GenStats)> {
        self.oublier_avance();
        let refs: Vec<&MtmdBitmap> = bitmaps.iter().collect();
        let chunks = vision
            .ctx
            .tokenize(
                MtmdInputText {
                    text,
                    add_special: self.n_past == 0,
                    parse_special: true,
                },
                &refs,
            )
            .map_err(|e| anyhow::anyhow!("préparation de l'image : {e}"))?;
        let n_in = chunks.total_tokens();
        self.check_room(n_in)?;

        let t0 = Instant::now();
        // llama.cpp fait tous les lots d'une image : la dose se choisit une fois, avant.
        let travail = if self.seule {
            Travail::Avance(n_in)
        } else {
            Travail::Lecture(n_in)
        };
        crate::chaleur::noter_lecture(travail);
        crate::chaleur::souffler(self.stop.as_deref(), travail);
        self.n_past = chunks
            .eval_chunks(
                &mut vision.ctx,
                &mut self.ctx,
                self.n_past,
                0,
                self.n_batch as i32,
                true,
            )
            .map_err(|e| anyhow::anyhow!("lecture de l'image : {e}"))?;
        self.occupe += n_in;
        self.ctx.synchronize();
        let prompt_s = t0.elapsed().as_secs_f64();
        self.generate(n_in, prompt_s, -1, max_tokens, on_text)
    }

    fn finit_le_tour(&self, tok: LlamaToken) -> bool {
        let vocab = self.model.vocab();
        vocab.is_eog(tok)
            || vocab.token_to_piece(tok, true, None) == self.famille.fin_tour().as_bytes()
    }

    /// Tire le prochain token parmi ceux qui n'ouvrent pas de réflexion et, sauf si `finir`, ne
    /// finissent pas le tour.
    fn tirer_pour_repondre(&mut self, idx: i32, finir: bool) -> Option<LlamaToken> {
        let mut choix = self.ctx.token_data_array_ith(idx);
        let vocab = self.model.vocab();
        let marque = |m: &str| vocab.tokenize(m.as_bytes(), false, true).first().copied();
        let fin = marque(self.famille.fin_tour());
        let pensee = marque(self.famille.pensee().0);
        choix.data.retain(|t| {
            Some(t.id()) != pensee && (finir || !vocab.is_eog(t.id()) && Some(t.id()) != fin)
        });
        self.sampler.apply(&mut choix);
        choix.selected_token()
    }

    fn generate(
        &mut self,
        prompt_tokens: usize,
        prompt_s: f64,
        first_logits_idx: i32,
        max_tokens: usize,
        mut on_text: impl FnMut(&str),
    ) -> Result<(String, GenStats)> {
        let vocab = self.model.vocab();
        let mut batch = LlamaBatch::new(2, 1);
        if let Some(p) = self.predicteur.as_mut() {
            p.commencer();
        }
        let mut utf8 = Utf8Buffer::default();
        let mut answer = String::new();
        let mut gen = 0usize;
        let mut last_idx = first_logits_idx;
        let mut depuis = Instant::now();
        // Appel d'outil en cours d'écriture (texte brut, jetons spéciaux compris).
        let mut call: Option<(Utf8Buffer, String)> = None;
        let mut called = false;
        let mut max_tokens = max_tokens.min((self.n_ctx - 1).saturating_sub(self.occupe));
        let (pensee_ouvre, pensee_ferme) = self.famille.pensee();
        let (appel_ouvre, appel_ferme) = self.famille.appel();
        let mut dans_pensee = !self.suite && self.famille.commence_en_pensee(self.volonte());
        let mut pensees = 0usize;
        let mut efface = 0usize;
        // Jeton de fin de réflexion, imposé quand le budget est épuisé.
        let fin_pensee = vocab
            .tokenize(pensee_ferme.as_bytes(), false, true)
            .first()
            .copied();
        let budget = self
            .famille
            .budget_pensee(self.volonte(), max_tokens)
            .min(self.plafond.max(64));
        // Ses dernières pensées, pour voir si elles se répètent.
        let mut rumine = String::new();
        let mut boucle = false;
        // Réflexions refermées d'office parce qu'il finissait son tour dedans.
        let mut refermees = 0;
        // Fois où il a ouvert sa réflexion.
        let mut ouvertures = 0;
        // Fins de tour écartées parce que rien n'était encore dit.
        let mut retenues = 0;
        // Tokens imposés pour fermer une réflexion trop longue.
        let mut a_imposer: std::collections::VecDeque<LlamaToken> = Default::default();
        let mut brouillon_ouvert = false;
        let mut debut_de_ligne = true;
        let mut repetee = false;
        // Il tourne en rond, depuis ce nombre de tokens ; puis l'aveu est écrit.
        let mut perdu: Option<usize> = None;
        let mut doute = false;
        let mut finie = false;
        let mut interrompue = false;
        let t1 = Instant::now();
        while gen < max_tokens {
            if self.stop.as_ref().is_some_and(|s| s.load(Ordering::SeqCst)) {
                interrompue = true;
                break;
            }
            if let Some(f) = fin_pensee
                .filter(|_| dans_pensee && a_imposer.is_empty() && (boucle || pensees >= budget))
            {
                let nette = self.fin_reflexion == FinReflexion::Nette;
                if nette || boucle || debut_de_ligne || pensees >= budget + FIN_DE_LIGNE {
                    if self.fin_reflexion == FinReflexion::Phrase {
                        // Hors d'un bloc de code resté ouvert, sinon il l'y continuerait.
                        let bloc = if brouillon_ouvert { "```\n" } else { "" };
                        let ligne = if debut_de_ligne { "" } else { "\n" };
                        let texte = format!("{ligne}{bloc}\n{TRANSITION}");
                        a_imposer.extend(vocab.tokenize(texte.as_bytes(), false, false));
                    }
                    a_imposer.push_back(f);
                }
            }
            if let Some(depuis) = perdu.filter(|_| !doute && !dans_pensee && call.is_none()) {
                if answer.ends_with('\n') || gen >= depuis + FIN_DE_LIGNE {
                    tracing::info!("réponse arrêtée après {gen} tokens : elle tourne en rond");
                    let bloc = if answer.matches("```").count() % 2 == 1 {
                        // Le bloc est inachevé : le dire, il ne doit pas passer pour la réponse.
                        "\n[…]\n```"
                    } else {
                        ""
                    };
                    let texte = format!("{bloc}\n\n{}", crate::doutes::aveu(&answer));
                    a_imposer.extend(vocab.tokenize(texte.as_bytes(), false, false));
                    max_tokens = max_tokens.min(gen + a_imposer.len() + AVEU_MAX);
                    doute = true;
                }
            }
            let tok = match a_imposer.pop_front() {
                Some(t) => t,
                None => self.sampler.sample(&self.ctx, last_idx),
            };
            // Il finit parfois son tour sans avoir fermé sa réflexion : rien ne serait montré.
            // On la ferme à sa place, une fois, et il écrit sa réponse avec elle sous les yeux.
            let tok = match fin_pensee {
                Some(f)
                    if dans_pensee
                        && refermees <= OUVERTURES_MAX
                        && !self.silence_permis
                        && call.is_none()
                        && self.finit_le_tour(tok) =>
                {
                    tracing::info!("tour fini pendant la réflexion ({pensees} tokens) : fermée");
                    refermees += 1;
                    f
                }
                // Il vient de réfléchir, ou d'effacer son texte en fermant une réflexion jamais
                // ouverte, et s'arrête sans rien dire : tirer autre chose.
                _ if (pensees > 0 || efface > 0)
                    && !dans_pensee
                    && retenues < 8
                    && self.reponse_due
                    && !self.suite
                    && call.is_none()
                    && answer.trim().is_empty()
                    && self.finit_le_tour(tok) =>
                {
                    retenues += 1;
                    self.tirer_pour_repondre(last_idx, false).unwrap_or(tok)
                }
                // Il rouvre sans cesse sa réflexion : rien n'était montré jusqu'à la limite.
                _ if !dans_pensee
                    && call.is_none()
                    && ouvertures >= OUVERTURES_MAX
                    && vocab.token_to_piece(tok, true, None) == pensee_ouvre.as_bytes() =>
                {
                    self.tirer_pour_repondre(last_idx, !answer.trim().is_empty())
                        .unwrap_or(tok)
                }
                _ => tok,
            };
            self.sampler.accept(tok);
            gen += 1;

            let special = vocab.token_to_piece(tok, true, None);
            if let Some((buf, raw)) = call.as_mut() {
                if special == appel_ferme.as_bytes() {
                    raw.push_str(&buf.flush());
                    match self.famille.lire_appel(raw, &self.outils) {
                        Ok(c) => {
                            self.pending_call = Some(c);
                            called = true;
                        }
                        Err(e) => {
                            // Sans son texte : il peut contenir ses mots.
                            tracing::warn!("appel d'outil illisible, ignoré");
                            self.appel_illisible = Some(format!("{e:#}"));
                        }
                    }
                    // Le jeton de fermeture entre dans le cache ; la réponse de
                    // l'outil suivra dans le même tour.
                    self.ecrire(tok, &mut batch)?;
                    break;
                }
                if vocab.is_eog(tok) {
                    finie = true;
                    break;
                }
                let piece = buf.push(&special);
                raw.push_str(&piece);
                if gen % 32 == 0 && sans_fin(raw, &self.outils)
                    || gen % 64 == 0 && repete_sans_fin(raw)
                {
                    tracing::warn!("appel d'outil arrêté après {gen} tokens : il se répète");
                    repetee = true;
                }
            } else if special == appel_ouvre.as_bytes() {
                call = Some((Utf8Buffer::default(), String::new()));
            } else if vocab.is_eog(tok) || special == self.famille.fin_tour().as_bytes() {
                // Fin du tour : le jeton de fermeture sera ajouté au prochain message.
                finie = true;
                break;
            } else if special == pensee_ouvre.as_bytes() {
                dans_pensee = true;
                ouvertures += 1;
            } else if special == pensee_ferme.as_bytes() {
                // Le modèle a réfléchi « à voix haute » malgré le canal de réflexion vide :
                // tout ce qui précède était sa réflexion, pas la réponse. On l'efface
                // (`on_text("")` demande à l'affichage d'effacer ce qui a été montré).
                dans_pensee = false;
                boucle = false;
                rumine.clear();
                let _ = utf8.flush();
                if !answer.is_empty() {
                    efface += answer.len();
                    answer.clear();
                    on_text("");
                }
            } else if dans_pensee {
                // Réflexion : comptée, jamais montrée.
                pensees += 1;
                rumine.push_str(&String::from_utf8_lossy(&special));
                debut_de_ligne = rumine.ends_with('\n');
                brouillon_ouvert = rumine.matches("```").count() % 2 == 1;
                if pensees % 32 == 0 && tourne_en_rond(&rumine) {
                    tracing::info!("réflexion arrêtée après {pensees} tokens : elle se répète");
                    boucle = true;
                }
            } else if !vocab.is_control(tok) {
                let mut piece = utf8.push(&vocab.token_to_piece(tok, false, None));
                if answer.is_empty() && !self.suite {
                    // Lignes vides entre la réflexion et la réponse.
                    piece = piece.trim_start_matches('\n').to_owned();
                }
                if !piece.is_empty() {
                    on_text(&piece);
                    answer.push_str(&piece);
                }
                if gen % 64 == 0 && repete_sans_fin(&answer) {
                    tracing::warn!("réponse arrêtée après {gen} tokens : elle se répète sans fin");
                    repetee = true;
                }
                if gen % 32 == 0 && perdu.is_none() {
                    perdu = self
                        .doutes_max
                        .filter(|m| crate::doutes::doutes(&answer) > *m)
                        .map(|_| gen);
                }
            }

            last_idx = self.ecrire(tok, &mut batch)?;
            if gen % 512 == 0 {
                let vitesse = 512.0 / depuis.elapsed().as_secs_f64();
                depuis = Instant::now();
                tracing::info!(
                    "écriture à {} tokens de contexte : {vitesse:.0} tokens/s ; {}",
                    self.n_past,
                    self.predicteur
                        .as_mut()
                        .map_or("sans assistant".into(), Predicteur::morceau)
                );
            }
            if gen % 1024 == 0 {
                // Sans aucun texte : de quoi comprendre une réponse qui n'en finit pas.
                tracing::info!(
                    "toujours en train d'écrire : {gen} tokens, dont {pensees} de réflexion en \
                     {ouvertures} fois, {} octets montrés, appel d'outil : {}",
                    answer.len(),
                    call.is_some()
                );
            }
            if repetee {
                break;
            }
        }
        if let Some(p) = self.predicteur.as_mut() {
            p.retirer(&mut self.ctx, self.n_past)?;
        }
        let rest = utf8.flush();
        if !rest.is_empty() {
            on_text(&rest);
            answer.push_str(&rest);
        }
        // Après un appel d'outil, le tour du modèle reste ouvert.
        self.close_pending = !called;
        let tronquee = !finie && !called && !interrompue && !repetee && !doute;
        let gen_s = t1.elapsed().as_secs_f64();

        Ok((
            answer,
            GenStats {
                prompt_tokens,
                gen_tokens: gen,
                prompt_tps: prompt_tokens as f64 / prompt_s.max(1e-9),
                gen_tps: gen as f64 / gen_s.max(1e-9),
                ctx_used: self.occupe,
                tronquee,
                appel_coupe: (tronquee || repetee) && call.is_some(),
                interrompue,
                pensees,
                efface,
                repetee,
                doute,
            },
        ))
    }
}

/// Un texte dont la fin est déjà deux fois plus haut : il n'avance plus.
fn tourne_en_rond(texte: &str) -> bool {
    let Some((debut, _)) = texte.char_indices().rev().nth(59) else {
        return false;
    };
    let fin = &texte[debut..];
    fin.split_whitespace().count() >= 4 && texte.matches(fin).count() >= 3
}

/// Un appel qui dépasse la taille de son outil, ou s'y répète mot pour mot, n'en finira pas. Sur le
/// PC (31/12) : un son de pluie, 6 100 tokens et 95 s, et le message suivant sans réponse.
fn sans_fin(appel: &str, outils: &[ToolSpec]) -> bool {
    let nom = (appel.trim_start().strip_prefix("call:"))
        .and_then(|a| a.split_once('{'))
        .map(|(n, _)| n.trim());
    outils
        .iter()
        .find(|o| Some(o.name.as_str()) == nom)
        .and_then(|o| o.taille_max)
        .is_some_and(|max| appel.len() > max || se_repete(appel, max / 2, 200))
}

/// La réponse finit-elle par le même passage, répété exactement à la suite sur 6 000 octets ?
/// Un refrain, un tableau, du code ou « écris 50 fois cette phrase » restent en dessous.
fn repete_sans_fin(texte: &str) -> bool {
    se_repete(texte, 6000, 1500)
}

/// Le même passage, de `motif_max` octets au plus, répété exactement jusqu'à la fin sur `longueur`
/// octets ?
fn se_repete(texte: &str, longueur: usize, motif_max: usize) -> bool {
    let t = texte.as_bytes();
    let Some(debut) = t.len().checked_sub(longueur + motif_max) else {
        return false;
    };
    let t = &t[debut..];
    let repere = &t[t.len() - 64..];
    // La répétition la plus proche de la fin donne la longueur du motif.
    let avant = &t[t.len() - 64 - motif_max..t.len() - 1];
    let Some(i) = avant.windows(64).rposition(|f| f == repere) else {
        return false;
    };
    let motif = avant.len() + 1 - 64 - i;
    (motif_max..t.len()).all(|i| t[i] == t[i - motif])
}

/// Longueur du début commun à deux suites de tokens.
fn communs(a: &[LlamaToken], b: &[LlamaToken]) -> usize {
    a.iter().zip(b).take_while(|(x, y)| x == y).count()
}

fn load_bitmaps(vision: &Vision, images: &[ImageInput<'_>]) -> Result<Vec<MtmdBitmap>> {
    let mut bitmaps = Vec::new();
    for img in images {
        let bitmap = match img {
            ImageInput::Path(path) => {
                let p = path
                    .to_str()
                    .ok_or_else(|| anyhow::anyhow!("chemin non UTF-8 : {}", path.display()))?;
                MtmdBitmap::from_file(&vision.ctx, p, false)
                    .map_err(|e| anyhow::anyhow!("image illisible {} : {e}", path.display()))?
            }
            ImageInput::Bytes(bytes) => MtmdBitmap::from_buffer(&vision.ctx, bytes, false)
                .map_err(|e| anyhow::anyhow!("image illisible : {e}"))?,
        };
        bitmaps.push(bitmap);
    }
    Ok(bitmaps)
}

/// Une image jointe à un message : fichier, ou contenu déjà en mémoire (PNG, JPEG…).
#[derive(Debug, Clone, Copy)]
pub enum ImageInput<'a> {
    /// Fichier image.
    Path(&'a std::path::Path),
    /// Octets d'un fichier image.
    Bytes(&'a [u8]),
}

/// Projecteur d'images (`mmproj`) associé au modèle.
pub struct Vision {
    ctx: MtmdContext,
}

impl<'e> Model<'e> {
    /// Charge le projecteur d'images du modèle (fichier `mmproj-*.gguf`).
    pub fn vision(&self, mmproj: &std::path::Path) -> Result<Vision> {
        if !mmproj.is_file() {
            bail!("projecteur d'images introuvable : {}", mmproj.display());
        }
        let p = mmproj
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("chemin non UTF-8 : {}", mmproj.display()))?;
        // Carte presque pleine : lire les images sur le processeur (plus lent). Déborder
        // ferait mourir tout le programme dans le pilote (mesuré sur la RX 6900 XT, 25/12).
        let besoin = std::fs::metadata(mmproj).map_or(0, |m| m.len() as usize) + (700 << 20);
        let sur_carte = self.memoire_libre().is_none_or(|l| l >= besoin);
        if !sur_carte {
            tracing::warn!("lecteur d'images sur le processeur : carte graphique presque pleine");
        }
        tracing::info!("chargement du lecteur d'images (sur la carte : {sur_carte})");
        let qwen = self.famille() == Famille::Qwen4;
        let params = MtmdContextParams {
            use_gpu: sur_carte,
            n_threads: crate::engine::coeurs_physiques(),
            // Qwen4 vise mal en dessous de 1024 tokens par image (avertissement de llama.cpp),
            // et une grande photo en prendrait jusqu'à 4096 : on borne des deux côtés.
            image_min_tokens: if qwen { 1024 } else { -1 },
            image_max_tokens: if qwen {
                1536
            } else {
                crate::engine::TOKENS_IMAGE
            },
            ..MtmdContextParams::default()
        };
        let ctx = MtmdContext::init_from_file(p, &self.model, &params)
            .map_err(|e| anyhow::anyhow!("chargement de {} : {e}", mmproj.display()))?;
        if !ctx.support_vision() {
            bail!("{} ne gère pas les images", mmproj.display());
        }
        Ok(Vision { ctx })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seule_une_boucle_sans_fin_est_arretee() {
        let debut = "Voici la réponse, avec son explication.\n".repeat(3);
        for motif in [
            "Donc je recommence la fonction depuis le début. ",
            "    if i < len(liste1) and j < len(liste2):\n        i += 1\n",
            "a",
            &"Un long passage qui revient à chaque fois, mot pour mot. ".repeat(20),
        ] {
            assert!(
                super::repete_sans_fin(&format!("{debut}{}", motif.repeat(9000 / motif.len() + 1))),
                "{motif}"
            );
        }
        // Répétitions voulues : phrase demandée 50 fois, refrain, tableau, code.
        let phrase = "Je ne parlerai plus jamais en classe pendant la leçon.\n".repeat(50);
        let refrain = (0..30)
            .map(|i| {
                format!(
                    "Couplet {i}, un autre jour se lève.\n{}",
                    "Et la mer danse au loin, ".repeat(6)
                )
            })
            .collect::<String>();
        let tableau = (0..600)
            .map(|i| format!("| ligne {i} | oui | oui | 0 |\n"))
            .collect::<String>();
        let code = (0..300)
            .map(|i| format!("    assert f({i}) == {}\n", i * 2))
            .collect::<String>();
        for t in [phrase, refrain, tableau, code, String::new()] {
            assert!(!super::repete_sans_fin(&t), "{}", &t[..t.len().min(60)]);
        }
    }

    /// Un son sans fin est coupé vite, un vrai son et un long fichier jamais.
    #[test]
    fn un_appel_sans_fin_est_coupe() {
        use crate::tools::ToolSpec;
        let outils = [
            ToolSpec::new("exprimer_son", "x", vec![]).au_plus(2_600),
            ToolSpec::new("ecrire_projet", "x", vec![]),
        ];
        let son = |notes: &str| format!("call:exprimer_son{{geste:<|\"|>{{\"notes\": [{notes}");
        let meme = "{\"hz\": 440, \"duree\": 0.1}, ";
        let varie = |n: usize| {
            (0..n)
                .map(|i| format!("{{\"hz\": {}, \"duree\": 0.1}}, ", 300 + i))
                .collect::<String>()
        };
        assert!(super::sans_fin(&son(&meme.repeat(60)), &outils));
        assert!(super::sans_fin(&son(&varie(120)), &outils));
        // Soixante-quatre notes, le maximum qui se joue ; un trille.
        assert!(!super::sans_fin(&son(&varie(64)), &outils));
        assert!(!super::sans_fin(&son(&meme.repeat(24)), &outils));
        let fichier = format!("call:ecrire_projet{{contenu:<|\"|>{}", varie(3_000));
        assert!(!super::sans_fin(&fichier, &outils) && !super::repete_sans_fin(&fichier));
    }

    #[test]
    fn pensees_qui_se_repetent() {
        let phrase =
            "Je devrais peut-être rouvrir la page, puis cliquer sur le bouton rechercher. ";
        assert!(!tourne_en_rond(phrase));
        assert!(!tourne_en_rond(&phrase.repeat(2)));
        assert!(tourne_en_rond(&phrase.repeat(3)));
        assert!(!tourne_en_rond(&"0, ".repeat(3)));
    }

    #[test]
    fn gemma4_format_matches_official_template() {
        let turns = [
            Turn {
                role: Role::System,
                content: "Sois brève.".into(),
            },
            Turn {
                role: Role::User,
                content: " Bonjour ".into(),
            },
        ];
        assert_eq!(
            render_gemma4(&turns, true),
            "<|turn>system\nSois brève.<turn|>\n<|turn>user\nBonjour<turn|>\n\
             <|turn>model\n<|channel>thought\n<channel|>"
        );
    }

    #[test]
    fn assistant_is_model_role() {
        let turns = [Turn {
            role: Role::Assistant,
            content: "Salut".into(),
        }];
        assert_eq!(render_gemma4(&turns, false), "<|turn>model\nSalut<turn|>\n");
    }

    /// Couches récurrentes de Qwen4 : lire un message pendant qu'il s'écrit ne doit laisser
    /// aucune trace. Le modèle minuscule écrit presque toujours pareil : on compare donc les
    /// scores de tous les mots, plus sensibles que le texte.
    /// Une conversation neuve ne rejoue pas le tirage de la précédente.
    #[test]
    fn le_tirage_change_a_chaque_conversation() {
        let modele = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../embryon-runtime/tests/donnees/qwen4.gguf"
        );
        let engine = crate::Engine::new(false).unwrap();
        let options = crate::LoadOptions {
            n_gpu_layers: 0,
            ..Default::default()
        };
        let model = engine.load(modele.as_ref(), &options).unwrap();
        let opts = SessionOptions {
            n_ctx: 1024,
            ..Default::default()
        };
        let mut s = model.chat(&opts, "Tu es Embryon.", 1.0).unwrap();
        let mut dire = || {
            s.reset();
            s.ask("Bonjour", 24, |_| {}).unwrap().0
        };
        let v = [dire(), dire(), dire()];
        assert!(v[0] != v[1] || v[1] != v[2], "{v:?}");
    }

    #[test]
    fn lecture_d_avance_sans_trace_avec_qwen4() {
        let modele = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../embryon-runtime/tests/donnees/qwen4.gguf"
        );
        let engine = crate::Engine::new(false).unwrap();
        let options = crate::LoadOptions {
            n_gpu_layers: 0,
            ..Default::default()
        };
        let model = engine.load(modele.as_ref(), &options).unwrap();
        let opts = SessionOptions {
            n_ctx: 4096,
            ..Default::default()
        };
        let mut s = model.chat(&opts, "Tu es Embryon.", 0.0).unwrap();
        assert!(s.recurrent);
        let stop = AtomicBool::new(false);
        let mut scores = |brouillons: &[&str], message: &str| {
            s.reset();
            s.ask("Bonjour", 8, |_| {}).unwrap();
            let (avant, place) = (s.n_past, s.occupe);
            for b in brouillons {
                s.sonder(b, "Veux-tu intervenir ?", 8, &stop).unwrap();
                assert_eq!((s.n_past, s.occupe), (avant, place));
                assert!(!s.avance.is_empty(), "le début lu reste prêt");
            }
            s.ask(message, 1, |_| {}).unwrap();
            (s.occupe, s.ctx.logits_ith(0).to_vec())
        };
        let ecart = |a: &[f32], b: &[f32]| {
            a.iter()
                .zip(b)
                .map(|(x, y)| (x - y).abs())
                .fold(0.0, f32::max)
        };
        let long = "je raconte une histoire de bateau et de vent, ".repeat(12);
        let message = format!("{long}et voila la fin");
        let (place, attendu) = scores(&[], &message);
        let sensible = ecart(&attendu, &scores(&[], "un tout autre sujet").1);
        for brouillons in [
            &[&long[..90], &long[..300], &long][..],
            &[&long, &long[..200]],
            &["un tout autre sujet", "je"],
        ] {
            let (p, obtenu) = scores(brouillons, &message);
            assert_eq!(p, place);
            let e = ecart(&attendu, &obtenu);
            assert!(e < sensible / 20.0, "écart {e}, sensibilité {sensible}");
        }
    }
}
