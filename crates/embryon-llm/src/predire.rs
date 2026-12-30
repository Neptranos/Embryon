//! Écriture plus rapide : un petit modèle (« assistant » de Google) devine le token suivant,
//! et le cœur le vérifie en même temps qu'il écrit le sien.
//!
//! Le texte garde la qualité du cœur : chaque token est choisi d'après ses seules
//! probabilités, la devinette ne fait gagner qu'une lecture quand elle tombe juste. Mesuré sur
//! la RX 6900 XT avec Gemma 4 26B : une devinette à la fois gagne partout (conversation
//! +15 %, code +33 %, liste +11 %) pour ~200 Mo ; deux ou trois perdent parfois.

use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use llama_cpp_2::context::params::LlamaContextType;
use llama_cpp_2::context::LlamaContext;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::speculative::{MtpAssistant, MtpSpeculativeParams};
use llama_cpp_2::token::LlamaToken;

use crate::engine::{Model, SessionOptions};
use crate::rentable::Rentabilite;

/// Architecture GGUF des assistants de Gemma 4.
const ARCH: &str = "gemma4-assistant";

/// Le devineur branché sur une conversation.
pub(crate) struct Predicteur<'m> {
    // Détruit avant `_assistant`, vers lequel il pointe.
    mtp: MtpAssistant<'m>,
    _assistant: Box<Model<'m>>,
    /// L'état du dernier token lu par le cœur lui est connu.
    pret: bool,
    /// Token deviné, déjà dans le contexte juste après la conversation.
    devine: Option<LlamaToken>,
    proposes: u32,
    justes: u32,
    /// Lectures faites sans devinette.
    sans: u32,
    rentable: Rentabilite,
    /// Temps passé à deviner, à écrire, puis à montrer la suite à l'assistant.
    temps: [Duration; 3],
    /// Le compte au dernier relevé, pour ne journaliser que le morceau écrit depuis.
    releve: (u32, u32, u32, [Duration; 3]),
}

impl<'m> Predicteur<'m> {
    /// Branche `assistant` sur le contexte `ctx` de `coeur`.
    ///
    /// # Safety
    ///
    /// Le résultat pointe vers `ctx` : il doit être détruit avant lui.
    pub(crate) unsafe fn brancher(
        coeur: &llama_cpp_2::model::LlamaModel,
        assistant: Model<'m>,
        ctx: &mut LlamaContext<'m>,
        opts: &SessionOptions,
    ) -> Result<Self> {
        let arch = assistant.architecture();
        if arch != ARCH || assistant.model.n_embd_out() != coeur.n_embd_out() {
            bail!("cet assistant ({arch}) n'est pas fait pour ce modèle");
        }
        let params = opts.to_params().with_context_type(LlamaContextType::Mtp);
        let assistant = Box::new(assistant);
        // SAFETY: la boîte ne bouge plus et vit autant que `mtp`, seul à s'en servir.
        let fixe: &'m Model<'m> = unsafe { &*std::ptr::from_ref(&*assistant) };
        let brouillon = fixe
            .model
            .new_context_with_ctx_other(fixe.backend(), params, ctx)
            .context("contexte de l'assistant")?;
        let mtp = unsafe {
            MtpAssistant::new(
                ctx,
                brouillon,
                MtpSpeculativeParams {
                    n_max: 1,
                    n_min: 0,
                    p_min: 0.0,
                },
            )
        }
        .context("branchement de l'assistant")?;
        Ok(Self {
            mtp,
            _assistant: assistant,
            pret: false,
            devine: None,
            proposes: 0,
            justes: 0,
            sans: 0,
            rentable: Rentabilite::default(),
            temps: Default::default(),
            releve: Default::default(),
        })
    }

    /// Une réponse commence : ce que le cœur vient de lire ne lui a pas été montré.
    pub(crate) fn commencer(&mut self) {
        // Reste d'une réponse arrêtée par une erreur : le contexte a été vidé depuis.
        if self.devine.take().is_some() {
            let _ = self.mtp.accept(0);
        }
        self.pret = false;
        self.proposes = 0;
        self.justes = 0;
        self.sans = 0;
        self.rentable.commencer();
        self.temps = Default::default();
        self.releve = Default::default();
    }

    /// Retire du contexte une devinette pas encore jugée. `pos` : fin de la conversation.
    pub(crate) fn retirer(&mut self, ctx: &mut LlamaContext<'_>, pos: i32) -> Result<()> {
        if self.devine.take().is_none() {
            return Ok(());
        }
        self.mtp.accept(0)?;
        if !matches!(
            ctx.clear_kv_cache_seq(Some(0), Some(pos as u32), None),
            Ok(true)
        ) {
            bail!("devinette impossible à retirer");
        }
        Ok(())
    }

    /// Ajoute `tok` au contexte à `pos`, et devine le suivant s'il y a la `place`. Rend l'index
    /// des probabilités du token qui suit `tok`.
    pub(crate) fn avancer(
        &mut self,
        ctx: &mut LlamaContext<'_>,
        batch: &mut LlamaBatch<'_>,
        tok: LlamaToken,
        pos: i32,
        place: bool,
    ) -> Result<i32> {
        if self.devine == Some(tok) {
            self.devine = None;
            self.justes += 1;
            self.rentable.juger(true);
            self.mtp.accept(1)?;
            return Ok(1);
        }
        if self.devine.is_some() {
            self.rentable.juger(false);
        }
        self.retirer(ctx, pos)?;
        let possible = self.pret && place;
        let debut = Instant::now();
        let devine = if possible && self.rentable.deviner() {
            match self.mtp.draft(pos, tok) {
                Ok(d) => d.first().copied(),
                Err(e) => {
                    tracing::warn!("devinette impossible : {e}");
                    None
                }
            }
        } else {
            None
        };
        batch.clear();
        batch.add(tok, pos, &[0], true)?;
        if let Some(d) = devine {
            batch.add(d, pos + 1, &[0], true)?;
            self.proposes += 1;
        } else {
            self.sans += 1;
        }
        let devinee = Instant::now();
        self.devine = devine;
        ctx.decode(batch).context("génération")?;
        let ecrit = Instant::now();
        let suivi = self.mtp.process(batch);
        self.temps[0] += devinee - debut;
        self.temps[1] += ecrit - devinee;
        self.temps[2] += ecrit.elapsed();
        let duree = debut.elapsed().as_secs_f64();
        if devine.is_some() {
            self.rentable.avec_devinette(duree);
        } else if possible {
            self.rentable.sans_devinette(duree);
        }
        if let Err(e) = &suivi {
            if self.pret {
                tracing::warn!("l'assistant ne suit plus la conversation à {pos} : {e}");
            }
        }
        self.pret = suivi.is_ok();
        Ok(0)
    }

    /// Le morceau écrit depuis le dernier relevé, pour le journal : une chute de vitesse au
    /// milieu d'un texte vient-elle des devinettes ou du calcul (30/12, 61 à 46 tokens/s) ?
    pub(crate) fn morceau(&mut self) -> String {
        let (p, j, s, t) = self.releve;
        self.releve = (self.proposes, self.justes, self.sans, self.temps);
        let (p, j, s) = (self.proposes - p, self.justes - j, self.sans - s);
        let ms =
            |i: usize| (self.temps[i] - t[i]).as_secs_f64() * 1000.0 / f64::from((p + s).max(1));
        format!(
            "{j} devinettes justes sur {p}, {s} pas sans devinette ; par pas, deviner {:.1} ms, \
             écrire {:.1} ms, suivre {:.1} ms ; rentable à partir de {:.0} % de justes",
            ms(0),
            ms(1),
            ms(2),
            self.rentable.seuil() * 100.0
        )
    }

    /// Pour le journal.
    pub(crate) fn compte(&self) -> String {
        format!(
            "{} devinettes justes sur {}, {} pas sans devinette{}",
            self.justes,
            self.proposes,
            self.sans,
            if self.rentable.deviner() {
                ""
            } else {
                ", en pause"
            }
        )
    }

    /// Part des devinettes justes de la dernière réponse.
    pub(crate) fn reussite(&self) -> Option<f32> {
        (self.proposes > 0).then_some(self.justes as f32 / self.proposes as f32)
    }
}
