//! La discussion en cours : invite, outils déclarés, réponses et leurs reprises.

use super::*;

/// La discussion en cours : le fil en clair, les outils chargés, et de quoi remettre
/// le contexte du modèle dans cet état.
pub(super) struct Discussion {
    pub(super) cfg: Config,
    pub(super) charte: String,
    /// L'ordinateur où elle vit, en une ligne.
    pub(super) ordinateur: String,
    pub(super) reflexion: usize,
    pub(super) fil: Fil,
    /// Une note par échange, si c'est réglé ainsi (`None` : gros résumé).
    pub(super) notes: Option<Notes>,
    pub(super) groupes: BTreeSet<&'static str>,
    /// Ce qu'il vient de dire. Vide quand elle parle d'elle-même.
    pub(super) dit: String,
    /// Empreintes de ses sons, données par le programme : jamais à l'écran.
    pub(super) empreintes: std::collections::HashSet<String>,
    /// Adresses web vues dans ses messages ou rendues par un outil : les autres sont inventées.
    pub(super) adresses: std::collections::HashSet<String>,
    /// Éléments posés pendant la réponse en cours, à ranger avec la conversation.
    pub(super) poses: Vec<serde_json::Value>,
    /// Coffre né d'une naissance : ce qu'elle y sait d'elle-même et de l'utilisateur.
    pub(super) eveil: Option<Eveil>,
    /// Elle parle d'elle-même (création finie) : n'avoir rien à ajouter est permis.
    pub(super) silence_permis: bool,
    /// Son dernier message était dit à voix haute, et elle y répond par des sons.
    pub(super) sons: bool,
    /// Levé quand Jérémie écrit pendant ce qu'elle fait d'elle-même : elle s'arrête là.
    pub(super) ceder: Option<Arc<AtomicBool>>,
    /// Sa naissance finie, son invite a changé : à relire dès que personne n'attend.
    pub(super) a_basculer: bool,
    pub(super) donne: super::deja_donne::DejaDonne,
}

/// Nombre de fois où elle continue seule un message que Jérémie n'a pas demandé. Ses réponses, elles,
/// n'ont pas de limite : elles s'arrêtent à la fin, si elle tourne en rond, ou quand il l'arrête.
pub(super) const SUITES_MAX: usize = 2;

impl Discussion {
    pub(super) fn systeme(&self, tools: Option<&dyn ToolBox>) -> String {
        if let Some(naissance) = self.eveil.as_ref().and_then(Eveil::invite) {
            return naissance.to_owned();
        }
        let mut s = format!(
            "{}\n\nTu tournes sur l'ordinateur de Jérémie : {}. S'il demande où tu tournes ou \
             avec quel matériel, dis-le précisément.",
            self.charte, self.ordinateur
        );
        if let Some(t) = tools {
            s.push_str("\n\n");
            s.push_str(&t.consignes());
            for g in &self.groupes {
                let c = t.consignes_groupe(g);
                if !c.is_empty() {
                    s.push('\n');
                    s.push_str(&c);
                }
            }
        }
        if let Some(e) = &self.eveil {
            s = e.consigne(&s);
        }
        s
    }

    /// La charte, ou ce qui en tient lieu pendant la naissance.
    pub(super) fn charte(&self) -> String {
        match &self.eveil {
            Some(e) => e.charte(&self.charte),
            None => self.charte.clone(),
        }
    }

    pub(super) fn connait_son_prenom(&self) -> bool {
        (self.eveil.as_ref()).is_none_or(|e| e.connait_son_prenom())
    }

    /// Une note du programme, avec le prénom tel qu'elle le connaît.
    pub(super) fn consigne(&self, texte: &str) -> String {
        match &self.eveil {
            Some(e) => e.consigne(texte),
            None => texte.to_owned(),
        }
    }

    pub(super) fn outils(&self, tools: Option<&dyn ToolBox>) -> Vec<embryon_llm::ToolSpec> {
        let Some(t) = tools else { return Vec::new() };
        let mut tous = t.specs();
        tous.extend(crate::outils_agent::specs());
        let v = contexte::outils_declares(&tous, &self.groupes);
        match &self.eveil {
            Some(e) => e.outils(v),
            None => v,
        }
    }

    /// Charge un groupe d'outils sans relire la conversation (une dizaine de secondes) : ils
    /// sont annoncés avec le prochain message.
    pub(super) fn ajouter_groupe(
        &mut self,
        session: &mut ChatSession<'_>,
        tools: Option<&dyn ToolBox>,
        nom: &'static str,
    ) {
        let (Some(t), true) = (tools, self.groupes.insert(nom)) else {
            return;
        };
        let mut tous = t.specs();
        tous.extend(crate::outils_agent::specs());
        let mut nouveaux = contexte::outils_du_groupe(&tous, nom);
        if let Some(e) = &self.eveil {
            nouveaux = e.adapter(nouveaux);
        }
        session.ajouter_outils(
            &self.consigne(&format!(
                "Nouveaux outils, à ta disposition dès maintenant.\n{}",
                t.consignes_groupe(nom)
            )),
            &nouveaux,
        );
    }

    /// Prépare une session dont l'état va être restauré (rien n'est rejoué).
    pub(super) fn declarer(&self, session: &mut ChatSession<'_>, tools: Option<&dyn ToolBox>) {
        session.preparer(
            &self.systeme(tools),
            &self.outils(tools),
            Vec::new(),
            self.reflexion,
        );
    }

    /// Contexte plein : met les notes à la place des `n` plus vieux échanges, en écrivant celles
    /// qui manquent. Faux si un résumé convient mieux. Le contexte est à refaire ensuite.
    fn remplacer_par_notes(
        &mut self,
        session: &mut ChatSession<'_>,
        n: usize,
        emit: &dyn Fn(Event),
    ) -> bool {
        let Some(mut notes) = self.notes.take() else {
            return false;
        };
        let manquent: Vec<_> = (self.fil.tours[..n].iter())
            .filter(|t| notes.manque(t, &|t| session.compter(t)))
            .cloned()
            .collect();
        let assez = manquent.len() <= notes::RATTRAPAGE || !self.fil.resume.is_empty();
        if assez {
            if !manquent.is_empty() {
                emit(Event::Progress {
                    message: "Je note le début de notre conversation…".into(),
                });
            }
            let part = (session.n_ctx() / 4).min(4096);
            for t in &manquent {
                let echange = format!(
                    "Jérémie : {}\n\nToi : {}\n\n{}",
                    contexte::couper(&t.0, part, &|t| session.compter(t)),
                    contexte::couper(&t.1, part, &|t| session.compter(t)),
                    notes::CONSIGNE
                );
                session.preparer("Tu es Embryon.", &[], Vec::new(), 0);
                match session.ask(&echange, notes::NOTE_MAX, |_| {}) {
                    Ok((r, s)) if !s.interrompue && !r.trim().is_empty() => {
                        notes.ranger(t, &r, &self.fil);
                    }
                    // Le début de l'échange en tiendra lieu.
                    Ok(_) => {}
                    Err(e) => tracing::warn!("note d'un échange : {e:#}"),
                }
            }
            let max = (session.n_ctx() / 10).clamp(64, 3072);
            notes.remplacer(&mut self.fil, n, max, &|t| session.compter(t));
        }
        self.notes = Some(notes);
        assez
    }

    /// Le dernier échange attend-il sa note ?
    pub(super) fn note_due(&self, session: &ChatSession<'_>) -> Option<u64> {
        let t = self.fil.tours.last()?;
        (self.notes.as_ref()?)
            .manque(t, &|t| session.compter(t))
            .then(|| notes::cle(t))
    }

    /// Écrit la note du dernier échange dans le contexte déjà lu, qui revient où il en était.
    pub(super) fn noter(
        &mut self,
        session: &mut ChatSession<'_>,
        memory: &Memory,
        stop: &AtomicBool,
    ) -> Result<()> {
        let debut = Instant::now();
        let Some(note) = session.sonder("", notes::CONSIGNE, notes::NOTE_MAX, stop)? else {
            return Ok(());
        };
        if let (Some(notes), Some(t)) = (self.notes.as_mut(), self.fil.tours.last()) {
            notes.ranger(t, &note, &self.fil);
            notes.garder(memory)?;
        }
        tracing::info!("échange noté en {:.1} s", debut.elapsed().as_secs_f32());
        Ok(())
    }

    /// Retient les adresses web de ce texte.
    fn retenir_adresses(&mut self, texte: &str) {
        if self.adresses.len() > 5_000 {
            self.adresses.clear();
        }
        self.adresses
            .extend(crate::illustrations::adresses(texte).map(str::to_owned));
    }

    /// Retient les empreintes de sons de ce texte, sauf une couleur qu'il a écrite lui-même.
    fn retenir_empreintes(&mut self, texte: &str) {
        let vues = crate::illustrations::empreintes(texte).filter(|e| !self.dit.contains(*e));
        self.empreintes.extend(vues.map(str::to_owned));
    }

    /// La réponse à garder et à montrer, sans les images qui n'existent pas.
    pub(super) fn au_propre(&self, reponse: &str) -> String {
        use crate::illustrations::{sans_code_seul, sans_empreintes, sans_image_decrite};
        // Un long texte demandé à voix haute garde ses crochets.
        let oral = self.sons && !self.dit.is_empty() && reponse.chars().count() < 600;
        let t = sans_image_decrite(reponse, &|a| self.adresses.contains(a), oral);
        let t = sans_empreintes(&t, &self.empreintes);
        // Un son seul finit parfois par des caractères invisibles : la bulle restait vide.
        if contexte::invisible(&t) || embryon_core::texte::que_du_silence(&t) {
            return String::new();
        }
        if oral {
            sans_code_seul(&t, &self.dit)
        } else {
            t
        }
    }

    /// Remet le contexte à neuf : invite, outils, résumé du début si le fil est trop
    /// long, puis les derniers échanges mot pour mot.
    pub(super) fn reconstruire(
        &mut self,
        session: &mut ChatSession<'_>,
        tools: Option<&dyn ToolBox>,
        emit: &dyn Fn(Event),
    ) {
        let debut = std::time::Instant::now();
        self.a_basculer = false;
        self.donne.oublier();
        // Relire coûte cher (de 1 170 tokens/s au début à 130 vers 32 000) : on borne.
        let budget = (session.n_ctx() / 4).min(6144);
        let n = self.fil.a_resumer(budget, &|t| session.compter(t));
        if n > 0 && !self.remplacer_par_notes(session, n, emit) {
            emit(Event::Progress {
                message: "Je résume le début de notre conversation…".into(),
            });
            let place = (session.n_ctx() / 2).min(8192);
            let texte = self.fil.a_lire(n, place, &|t| session.compter(t));
            session.preparer(contexte::SYSTEME_RESUME, &[], Vec::new(), 0);
            let resume = match session.ask(&texte, 500, |_| {}) {
                Ok((r, stats)) if !stats.interrompue => r,
                Ok(_) => String::new(),
                Err(e) => {
                    tracing::warn!("résumé de la conversation : {e:#}");
                    String::new()
                }
            };
            let max = (session.n_ctx() / 12).clamp(64, 1024);
            self.fil.resumer(n, &resume, max, &|t| session.compter(t));
        }
        let amorce = self.fil.amorce(budget, &|t| session.compter(t));
        session.preparer(
            &self.systeme(tools),
            &self.outils(tools),
            amorce,
            self.reflexion,
        );
        // Calcul soutenu de la carte : sans cette ligne, un pic de chaleur ici reste inexpliqué.
        tracing::info!(
            "conversation reprise en {:.1} s ({n} tours résumés)",
            debut.elapsed().as_secs_f32()
        );
    }

    /// Passe à l'invite et aux outils du moment. S'il écrit entre-temps, elle répond d'abord avec
    /// ceux d'avant, et la lecture reprend ensuite où elle en était (31 s d'attente, 31/12).
    pub(super) fn basculer(
        &mut self,
        session: &mut ChatSession<'_>,
        tools: Option<&dyn ToolBox>,
        stop: &Arc<AtomicBool>,
    ) {
        let budget = (session.n_ctx() / 4).min(6144);
        if session.ctx_used() == 0 || self.fil.a_resumer(budget, &|t| session.compter(t)) > 0 {
            self.reconstruire(session, tools, &|_| {});
            prechauffer(session);
            return;
        }
        let debut = Instant::now();
        let amorce = self.fil.amorce(budget, &|t| session.compter(t));
        let r = session.passer_a(
            &self.systeme(tools),
            &self.outils(tools),
            amorce,
            self.reflexion,
            stop,
        );
        self.a_basculer = matches!(r, Ok(false));
        match r {
            Ok(true) => {
                self.donne.oublier();
                tracing::info!(
                    "nouvelle invite lue en {:.1} s, {} tokens",
                    debut.elapsed().as_secs_f32(),
                    session.ctx_used()
                );
            }
            Ok(false) => tracing::info!("nouvelle invite : il écrit, la suite plus tard"),
            Err(e) => {
                tracing::warn!("nouvelle invite non lue : {e:#}");
                self.reconstruire(session, tools, &|_| {});
            }
        }
    }

    /// Contexte presque plein et personne ne parle : le résume et le refait maintenant, plutôt que
    /// de faire attendre au prochain message. Interrompu, tout revient comme avant. Vrai si refait.
    pub(super) fn refaire_au_calme(
        &mut self,
        session: &mut ChatSession<'_>,
        tools: Option<&dyn ToolBox>,
        stop: &Arc<AtomicBool>,
    ) -> Result<bool> {
        let debut = Instant::now();
        let avant = session.ctx_used();
        let budget = (session.n_ctx() / 4).min(6144);
        let n = self.fil.a_resumer(budget, &|t| session.compter(t));
        if n == 0 || self.notes.is_some() {
            return Ok(false);
        }
        let place = (session.n_ctx() / 2).min(8192);
        let texte = self.fil.a_lire(n, place, &|t| session.compter(t));
        let (resume, stats) = session.a_part(
            contexte::SYSTEME_RESUME,
            &[],
            0.3,
            Some(Arc::clone(stop)),
            |s| s.ask(&texte, 500, |_| {}),
        )?;
        if stats.interrompue || resume.trim().is_empty() || stop.load(Ordering::SeqCst) {
            return Ok(false);
        }
        let mut fil = self.fil.clone();
        let max = (session.n_ctx() / 12).clamp(64, 1024);
        fil.resumer(n, &resume, max, &|t| session.compter(t));
        let amorce = |f: &Fil, s: &ChatSession<'_>| f.amorce(budget, &|t| s.compter(t));
        let (neuve, vieille) = (amorce(&fil, session), amorce(&self.fil, session));
        let (systeme, outils) = (self.systeme(tools), self.outils(tools));
        let etat = session.sauver();
        session.preparer(&systeme, &outils, neuve, self.reflexion);
        if !session.prechauffer_au_calme(stop)? {
            session.preparer(&systeme, &outils, vieille, self.reflexion);
            session.restaurer(&etat)?;
            return Ok(false);
        }
        self.fil = fil;
        self.donne.oublier();
        tracing::info!(
            "conversation reprise pendant un silence en {:.1} s ({n} tours résumés, {avant} → {} tokens)",
            debut.elapsed().as_secs_f32(),
            session.ctx_used()
        );
        Ok(true)
    }

    /// Suite d'une réponse coupée en plein texte : dans le même contexte s'il reste de la
    /// place, sinon dans un contexte résumé où ce début est repris au mot près.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn suite_de(
        &mut self,
        session: &mut ChatSession<'_>,
        prompt: &str,
        acquis: &[String],
        texte: &str,
        ecrit: &mut DejaEcrit,
        tools: &Option<Box<dyn ToolBox>>,
        emit: &dyn Fn(Event),
    ) -> Result<(String, embryon_llm::GenStats)> {
        let on_token = |piece: &str| {
            emit(Event::Token {
                text: piece.to_owned(),
            })
        };
        if let Some(r) = session.poursuivre(REPONSE_MAX, on_token)? {
            return Ok(r);
        }
        // Le début du texte quitte ses yeux : elle en garde un résumé, complété à chaque fois.
        let max = session.n_ctx() / 4;
        let debut = fin_de(texte, max, &|t| session.compter(t));
        let quitte = texte.len() - debut.len();
        if quitte > ecrit.octets {
            let place = (session.n_ctx() / 2).min(12288);
            for partie in
                contexte::morceaux(&texte[ecrit.octets..quitte], place, &|t| session.compter(t))
            {
                session.preparer(contexte::SYSTEME_DEJA_ECRIT, &[], Vec::new(), 0);
                let lu = format!(
                    "Demande : {}\n\nRésumé jusqu'ici : {}\n\nCe que tu as écrit ensuite :\n{partie}",
                    contexte::couper(prompt, place / 8, &|t| session.compter(t)),
                    ecrit.resume
                );
                let (r, s) = session.ask(&lu, 600, |_| {})?;
                if s.interrompue {
                    return Ok((String::new(), s));
                }
                if !r.trim().is_empty() {
                    ecrit.resume = r.trim().to_owned();
                }
            }
            ecrit.octets = quitte;
        }
        self.reconstruire(session, tools.as_deref(), emit);
        let demande = if acquis.is_empty() {
            prompt.to_owned()
        } else {
            reprise(prompt, acquis)
        };
        let mut demande = contexte::couper(&demande, max, &|t| session.compter(t));
        if !ecrit.resume.is_empty() {
            demande.push_str(&format!(
                "\n\n[Pour toi : ta réponse est déjà bien avancée, tu en vois seulement la fin. Ce \
                 qui précède, en résumé : {}]",
                ecrit.resume
            ));
        }
        let mut debut = debut;
        loop {
            match session.continuer(&demande, debut, REPONSE_MAX, on_token) {
                // Relire un peu moins de sa fin vaut mieux que s'arrêter là.
                Err(e) if e.is::<ContextePlein>() && session.compter(debut) > 64 => {
                    let moins = session.compter(debut) / 2;
                    debut = fin_de(debut, moins, &|t| session.compter(t));
                }
                r => return r,
            }
        }
    }

    /// Répond à un message : appels d'outils compris, et sans jamais buter sur un
    /// contexte plein (il est alors résumé, et la demande reprise où elle en était).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn repondre(
        &mut self,
        session: &mut ChatSession<'_>,
        vision: &mut Option<Vision>,
        charger_vision: &dyn Fn(&mut Option<Vision>) -> Result<()>,
        tools: &mut Option<Box<dyn ToolBox>>,
        memory: &Memory,
        prompt: &str,
        image: Option<&[u8]>,
        emit: &dyn Fn(Event),
    ) -> Result<(String, embryon_llm::GenStats)> {
        let debut = Instant::now();
        let premier = Cell::new(None);
        let on_token = |piece: &str| {
            if premier.get().is_none() && !piece.trim().is_empty() {
                premier.set(Some(debut.elapsed()));
            }
            emit(Event::Token {
                text: piece.to_owned(),
            })
        };
        if let Some(t) = tools.as_mut() {
            t.debut_reponse();
        }
        self.retenir_adresses(prompt);
        self.retenir_empreintes(prompt);
        let _duree = Duree {
            debut,
            premier: &premier,
        };
        let mut answer = String::new();
        let mut etapes = 0;
        let mut reprises = 0;
        let mut appels_coupes = 0;
        let mut relancee = false;
        let long_attendu = contexte::attend_un_long_texte(prompt);
        let mots_voulus = if long_attendu {
            contexte::mots_voulus(prompt)
        } else {
            0
        };
        // La dernière consigne reçue lui dit-elle d'aller jusqu'à la fin du texte ?
        let mut conclue = contexte::conclut_d_emblee(mots_voulus);
        // Fois où elle s'est crue incapable d'écrire ce texte.
        let mut refus = 0;
        // Mots écrits quand elle a été priée de continuer, et où est cette note dans `acquis`.
        let mut rallonge: Option<(usize, usize)> = None;
        let mut vide = false;
        let mut suites = 0;
        let mut ecrit = DejaEcrit::default();
        // Un travail se poursuivra vraiment après la réponse (création, tâche de fond).
        let mut suite_prevue = false;
        // Ce que les outils ont déjà donné, pour une reprise en contexte neuf.
        let mut acquis: Vec<String> = Vec::new();
        // Appels ratés depuis la dernière réussite : les refaire à l'identique ne sert à rien.
        let mut rates: Vec<(String, serde_json::Map<String, serde_json::Value>)> = Vec::new();
        // Dernier appel réussi, son résultat, et combien de fois de suite il n'a rien changé.
        let mut pareil: Option<(embryon_llm::ToolCall, serde_json::Value, usize)> = None;
        // Ce qu'elle a déjà perçu pour cette réponse : regarder encore n'apprend rien de plus.
        let mut percus: Vec<embryon_llm::ToolCall> = Vec::new();
        // Trop d'étapes : elle a reçu l'ordre de répondre, plus aucun outil ne part.
        let mut conclure = false;
        let mut images: Vec<Vec<u8>> = image.map(<[u8]>::to_vec).into_iter().collect();
        let mut message = prompt.to_owned();
        // `message` est une note de suivi : seule, elle ne dit pas ce que Jérémie demande.
        let mut note = false;
        // Un son peut être toute sa réponse : s'il l'a demandé, ou si elle le confirme.
        let mut son_joue = false;
        let mut muette = self.silence_permis;
        'demande: loop {
            session.attendre_reponse(muette, !answer.trim().is_empty());
            // ---------------------------------------------------- poser la demande
            let entrees: Vec<ImageInput<'_>> =
                images.iter().map(|b| ImageInput::Bytes(b)).collect();
            let r = if entrees.is_empty() {
                session.ask(&message, REPONSE_MAX, on_token)
            } else {
                if vision.is_none() {
                    session.faire_place(PLACE_IMAGE);
                }
                charger_vision(vision)?;
                session.ask_with_images(
                    vision.as_mut().expect("chargé juste avant"),
                    &entrees,
                    &message,
                    REPONSE_MAX,
                    on_token,
                )
            };
            let (mut texte, mut stats) = match r {
                Ok(r) => r,
                Err(e) if e.is::<ContextePlein>() && reprises < 3 => {
                    reprises += 1;
                    if std::mem::take(&mut note) {
                        // La demande n'était que dans le contexte qu'on va vider.
                        message = format!("{}\n\n{message}", reprise(prompt, &acquis));
                        images = image.map(<[u8]>::to_vec).into_iter().collect();
                    }
                    let max = session.n_ctx() / 3;
                    match lire_par_parties(session, &message, max, emit) {
                        Ok(Some(m)) => message = m,
                        // Arrêtée pendant la lecture : rien n'est encore dit.
                        Ok(None) => {
                            self.reconstruire(session, tools.as_deref(), emit);
                            return Ok((
                                answer,
                                embryon_llm::GenStats {
                                    interrompue: true,
                                    ..Default::default()
                                },
                            ));
                        }
                        Err(e) => {
                            tracing::warn!("lecture par parties : {e:#}");
                            message = contexte::couper(&message, max, &|t| session.compter(t));
                        }
                    }
                    self.reconstruire(session, tools.as_deref(), emit);
                    continue;
                }
                Err(e) => return Err(e),
            };
            let deja_dit = answer.len();
            ajouter(&mut answer, &texte);

            // ---------------------------------------------------- outils demandés
            loop {
                if stats.interrompue {
                    return Ok((answer, stats));
                }
                if stats.appel_coupe && appels_coupes < 2 {
                    // L'appel trop long est perdu : le lui dire, plutôt que d'échouer en silence.
                    appels_coupes += 1;
                    note = true;
                    images.clear();
                    message = if stats.repetee {
                        "[Note du système : ton appel d'outil n'en finissait pas et a été coupé, \
                         rien n'a été exécuté. Refais-le bien plus court, ou réponds sans lui.]"
                    } else {
                        "[Note du système : ton appel d'outil était trop long et a été coupé, \
                         rien n'a été exécuté. Recommence en plusieurs appels plus courts, par \
                         exemple un fichier à la fois.]"
                    }
                    .into();
                    continue 'demande;
                }
                if let Some(e) = session
                    .prendre_appel_illisible()
                    .filter(|_| appels_coupes < 2)
                {
                    appels_coupes += 1;
                    note = true;
                    images.clear();
                    message = format!(
                        "[Note du système : ton appel d'outil était mal écrit, rien n'a été \
                         exécuté ({}). Refais-le correctement.]",
                        embryon_naissance::pas::couper(&e, 200)
                    );
                    continue 'demande;
                }
                // Coupée en plein texte : elle continue seule, au mot près.
                if stats.tronquee
                    && !stats.appel_coupe
                    && !texte.is_empty()
                    && (suites < SUITES_MAX || !self.silence_permis)
                    && !radote(&texte)
                    && !peu_de_neuf(&texte)
                {
                    suites += 1;
                    let suite = match self
                        .suite_de(session, prompt, &acquis, &texte, &mut ecrit, tools, emit)
                    {
                        Ok(r) => r,
                        // Ce qui est écrit reste écrit.
                        Err(e) => {
                            tracing::warn!("suite de la réponse : {e:#}");
                            return Ok((answer, stats));
                        }
                    };
                    answer.push_str(&suite.0);
                    texte.push_str(&suite.0);
                    stats = suite.1;
                    continue;
                }
                let Some(call) = session.take_tool_call() else {
                    // Jérémie ne doit jamais recevoir une réponse vide.
                    if !answer.is_empty() && self.au_propre(&answer).trim().is_empty() {
                        // Rien de ce qu'elle a écrit n'est pour lui.
                        answer.clear();
                        on_token("");
                    }
                    if answer.trim().is_empty() && !muette {
                        tracing::warn!(
                            "réponse vide : {} tokens écrits, dont {} de réflexion ; {} octets \
                             effacés ; coupée : {}",
                            stats.gen_tokens,
                            stats.pensees,
                            stats.efface,
                            stats.tronquee
                        );
                        if !vide {
                            vide = true;
                            note = true;
                            images.clear();
                            session.set_direct(true);
                            // Après un son, dire « il n'a rien reçu » lui faisait croire que le
                            // son avait échoué. Rester muette confirme qu'il se suffit.
                            muette = son_joue;
                            message = self.consigne(if son_joue {
                                "[Note du système, pas écrite par Jérémie : ton son a bien été \
                                 joué, il l'a entendu. S'il attend aussi des mots, écris-les \
                                 maintenant, sans parler de cette note. S'il ne voulait que le \
                                 son, n'écris rien.]"
                            } else {
                                "[Note du système, pas écrite par Jérémie : ta réponse était \
                                 vide, il n'a rien reçu. Réponds-lui maintenant, directement, \
                                 avec ce que tu sais déjà.]"
                            });
                            continue 'demande;
                        }
                        answer = reponse_de_secours(&acquis);
                        on_token(&answer);
                        return Ok((answer, stats));
                    }
                    if long_attendu
                        && refus < contexte::RELANCES_LONGUEUR.len()
                        && !stats.interrompue
                        && contexte::refuse_un_long_texte(&texte)
                    {
                        tracing::warn!("long texte refusé : relance");
                        note = true;
                        images.clear();
                        // Ce refus n'est pas une réponse : il quitte l'écran et le texte gardé.
                        answer.truncate(deja_dit);
                        on_token("");
                        if !answer.is_empty() {
                            on_token(&format!("{answer}\n"));
                        }
                        session.enchainer();
                        conclue = false;
                        message = self.consigne(contexte::RELANCES_LONGUEUR[refus]);
                        refus += 1;
                        continue 'demande;
                    }
                    // Loin de la longueur demandée, ou sans avoir pu conclure : elle continue, tant
                    // qu'elle avance.
                    let ecrits = answer.split_whitespace().count();
                    if (ecrits * 10 < mots_voulus * 9 || mots_voulus > 0 && !conclue)
                        // Écrit dans un fichier par un outil, le texte n'est pas dans la réponse.
                        && (etapes == 0 || ecrits >= 300)
                        && rallonge.is_none_or(|(avant, _)| ecrits >= avant + 100)
                        && !contexte::refuse_un_long_texte(&texte)
                        && !radote(&answer)
                        && !peu_de_neuf(&answer)
                    {
                        tracing::info!("texte de {ecrits} mots sur {mots_voulus} : la suite");
                        // Si le contexte doit être refait, elle saura où elle en était.
                        let fin = fin_de(&answer, session.n_ctx() / 8, &|t| session.compter(t));
                        let ou = format!("ton texte, dont voici la fin :\n{fin}");
                        let place = match rallonge {
                            Some((_, i)) => {
                                acquis[i] = ou;
                                i
                            }
                            None => {
                                acquis.push(ou);
                                acquis.len() - 1
                            }
                        };
                        rallonge = Some((ecrits, place));
                        note = true;
                        images.clear();
                        on_token("\n");
                        session.enchainer();
                        let (suite, fin) = contexte::suite_longueur(ecrits, mots_voulus);
                        conclue = fin;
                        message = self.consigne(&suite);
                        continue 'demande;
                    }
                    // « Je m'en occupe, je te dirai » : sans outil appelé, rien ne se passera.
                    if tools.is_some() && !relancee && !suite_prevue && contexte::promesse(&texte) {
                        relancee = true;
                        note = true;
                        images.clear();
                        message = self.consigne(
                            "[Note du système, pas écrite par Jérémie : tu viens \
                                   d'annoncer une action sans la faire, et tu ne pourras pas y \
                                   revenir seule. Fais-la maintenant avec l'outil qui convient, \
                                   ou dis franchement ce qui t'en empêche. Ne répète pas ce que \
                                   tu as déjà dit.]",
                        );
                        continue 'demande;
                    }
                    return Ok((answer, stats));
                };
                etapes += 1;
                if (self.ceder.as_ref()).is_some_and(|c| c.load(Ordering::SeqCst)) {
                    stats.interrompue = true;
                    return Ok((answer, stats));
                }
                if conclure {
                    // Elle rappelle un outil au lieu de répondre : le tour finit ici.
                    tracing::warn!("encore {} après la limite d'étapes : arrêt", call.name);
                    if texte.trim().is_empty() {
                        let secours = reponse_de_secours(&acquis);
                        on_token(&secours);
                        ajouter(&mut answer, &secours);
                    }
                    return Ok((answer, stats));
                }
                if etapes > MAX_ETAPES {
                    tracing::warn!("{MAX_ETAPES} étapes : elle doit répondre maintenant");
                    conclure = true;
                    session.set_direct(true);
                    session.attendre_reponse(muette, false);
                    let ordre = self.consigne(
                        "[Note du système, pas écrite par Jérémie : tu as utilisé beaucoup \
                         d'outils pour cette demande, il n'y en aura plus. Réponds-lui maintenant \
                         avec ce que tu as trouvé, et dis franchement ce qui manque.]",
                    );
                    let r = session.ask_apres_outil(
                        &call.name,
                        &serde_json::json!({ "erreur": "trop d'étapes pour une seule réponse" }),
                        &ordre,
                        REPONSE_MAX,
                        on_token,
                    );
                    match r {
                        Ok((suite, s2)) => {
                            ajouter(&mut answer, &suite);
                            texte = suite;
                            stats = s2;
                            continue;
                        }
                        Err(e) if e.is::<ContextePlein>() && reprises < 3 => {
                            reprises += 1;
                            self.reconstruire(session, tools.as_deref(), emit);
                            images.clear();
                            message = format!("{}\n\n{ordre}", reprise(prompt, &acquis));
                            note = false;
                            continue 'demande;
                        }
                        Err(e) => return Err(e),
                    }
                }
                if call.name == contexte::OUTIL_ACTIVER {
                    let voulu = call.str("groupe").and_then(contexte::groupe);
                    if let Some(g) = voulu.filter(|g| !self.groupes.contains(g.nom)) {
                        self.ajouter_groupe(session, tools.as_deref(), g.nom);
                        session.attendre_reponse(muette, !answer.trim().is_empty());
                        let r = session.ask_apres_outil(
                            &call.name,
                            &serde_json::json!({ "charge": g.nom }),
                            &self.consigne(
                                "[Note du système, pas écrite par Jérémie : ces outils sont \
                                 prêts. Continue sa demande avec eux, sans annoncer que tu les \
                                 as chargés.]",
                            ),
                            REPONSE_MAX,
                            on_token,
                        );
                        acquis.push(format!("outils « {} » chargés, sers-t'en", g.nom));
                        match r {
                            Ok((suite, s2)) => {
                                ajouter(&mut answer, &suite);
                                texte = suite;
                                stats = s2;
                                continue;
                            }
                            Err(e) if e.is::<ContextePlein>() && reprises < 3 => {
                                reprises += 1;
                                self.reconstruire(session, tools.as_deref(), emit);
                                images = image.map(<[u8]>::to_vec).into_iter().collect();
                                message = reprise(prompt, &acquis);
                                note = false;
                                continue 'demande;
                            }
                            Err(e) => return Err(e),
                        }
                    }
                }
                emit(Event::ToolCall {
                    name: call.name.clone(),
                    args: serde_json::Value::Object(call.args.clone()),
                });
                let debut_outil = Instant::now();
                let out = match tools.as_mut() {
                    _ if call.name == contexte::OUTIL_ACTIVER => ToolOutput::erreur(
                        "groupe inconnu, ou déjà chargé : ses outils sont prêts, sers-t'en",
                    ),
                    _ if rates
                        .iter()
                        .any(|(n, a)| *n == call.name && *a == call.args) =>
                    {
                        ToolOutput::erreur(
                            "tu viens de le faire exactement ainsi, sans succès : change \
                             d'approche, ou dis ce qui bloque",
                        )
                    }
                    _ if percus.contains(&call) => ToolOutput::ok(
                        "déjà perçu",
                        serde_json::json!({
                            "resultat": "tu viens de le percevoir, à l'instant : réponds avec ce \
                                         que tu en sais"
                        }),
                    ),
                    _ if pareil
                        .as_ref()
                        .is_some_and(|(c, _, n)| *n >= 3 && *c == call) =>
                    {
                        ToolOutput::erreur(
                            "trois fois de suite, le même appel a donné le même résultat : le \
                             refaire n'apprendra rien, réponds avec ce que tu as",
                        )
                    }
                    Some(t) => {
                        let eveil = self
                            .eveil
                            .as_ref()
                            .and_then(|e| e.appel(&call, &self.cfg, t.as_ref()));
                        eveil
                            .or_else(|| {
                                if !crate::outils_agent::est_le_mien(&call.name) {
                                    return None;
                                }
                                if let Some(refus) =
                                    crate::barriere::passer_outil(t.as_mut(), &call)
                                {
                                    return Some(refus);
                                }
                                crate::outils_agent::call(
                                    &call,
                                    &self.cfg,
                                    memory,
                                    Some(t.as_ref()),
                                )
                            })
                            .unwrap_or_else(|| t.call(&call))
                    }
                    None => ToolOutput::erreur("aucun outil disponible"),
                };
                let _ = memory.journal_add(
                    "outil",
                    &format!(
                        "{} {} → {}",
                        call.name,
                        serde_json::Value::Object(call.args.clone()),
                        out.resume
                    ),
                );
                emit(Event::ToolDone {
                    name: call.name.clone(),
                    ok: out.ok,
                    resume: out.resume.clone(),
                });
                crate::monde::noter(memory, &call, &out, debut_outil.elapsed());
                tracing::info!(
                    "étape {etapes} : {} ; puis {} ({}) en {:.1} s",
                    compte(&stats),
                    call.name,
                    if out.ok { "réussi" } else { "raté" },
                    debut_outil.elapsed().as_secs_f32(),
                );
                if out.ok {
                    rates.clear();
                    if let Some(e) = self.eveil.as_mut() {
                        e.percu(&call);
                    }
                    if [crate::naissance::OUTIL_REGARD, "ecouter_sons"].contains(&&*call.name) {
                        percus.push(call.clone());
                    }
                    let fois = match &pareil {
                        Some((c, r, n)) if *c == call && *r == out.response => n + 1,
                        _ => 1,
                    };
                    pareil = Some((call.clone(), out.response.clone(), fois));
                } else {
                    rates.push((call.name.clone(), call.args.clone()));
                }
                session.plafonner_reflexion(contexte::REFLEXION_APRES_OUTIL);
                let mut response =
                    contexte::borner(&out.response, session.n_ctx() / 4, &|t| session.compter(t));
                if out.ok && call.name == "afficher" {
                    self.poses.push(contexte::pose(&call.args, &out.response));
                }
                suite_prevue |= out.ok
                    && (call.name == "confier_tache"
                        || call.name.starts_with("creer_")
                        || call.name.starts_with("retoucher_"));
                if let (false, Some(o)) = (out.ok, response.as_object_mut()) {
                    o.insert(
                        "consigne".into(),
                        if rates.len() >= 3 {
                            "Trois essais ratés de suite : arrête d'essayer. Dis à Jérémie en une \
                             phrase ce que tu as tenté, la raison exacte de l'échec, et ce que tu \
                             proposes."
                        } else {
                            "Dis à Jérémie cette raison exacte et le remède indiqué, sans en \
                             supposer d'autre."
                        }
                        .into(),
                    );
                }
                if out.ok && crate::barriere::vient_d_ailleurs(&call.name) {
                    let (cle, rappel) = crate::barriere::RAPPEL;
                    let rappel = self.consigne(rappel);
                    if let Some(o) = response.as_object_mut() {
                        o.insert(cle.into(), rappel.into());
                    }
                }
                if call.name == contexte::OUTIL_SON {
                    son_joue |= out.ok;
                    self.retenir_empreintes(&response.to_string());
                }
                // Le son joué, elle répondait parfois à son intention, et non à ce qu'il avait dit.
                if out.ok && call.name == contexte::OUTIL_SON && !self.dit.trim().is_empty() {
                    // Relu avant chaque réponse dite : rien que l'utile (~96 tokens avant, pic à 89 °C).
                    if let Some(s) = out.response["statut"].as_str().and_then(contexte::joue) {
                        response["statut"] = s.into();
                    }
                    if let Some(o) = response.as_object_mut() {
                        let suite = if contexte::sans_paroles(&self.dit) {
                            muette = true;
                            contexte::SON_SEUL.into()
                        } else {
                            contexte::apres_le_son(&self.dit)
                        };
                        o.insert("consigne".into(), suite.into());
                    }
                }
                self.retenir_adresses(&response.to_string());
                if let Some(e) = &self.eveil {
                    e.reponse(&mut response);
                }
                if vision.is_none() && !out.images.is_empty() {
                    session.faire_place(PLACE_IMAGE);
                }
                let images_ok = !out.images.is_empty()
                    && match charger_vision(vision) {
                        Ok(()) => true,
                        Err(e) => {
                            response = serde_json::json!({
                                "erreur": format!("image reçue mais illisible : {e:#}")
                            });
                            false
                        }
                    };
                let entrees: Vec<ImageInput<'_>> = if images_ok {
                    out.images.iter().map(|b| ImageInput::Bytes(b)).collect()
                } else {
                    Vec::new()
                };
                let imgs = match vision.as_mut() {
                    Some(v) if images_ok => Some((v, &entrees[..])),
                    _ => None,
                };
                session.attendre_reponse(muette, !answer.trim().is_empty());
                let r = session.tool_response(&call.name, &response, imgs, REPONSE_MAX, on_token);
                let trace = |r: &serde_json::Value| {
                    let args = serde_json::Value::Object(call.args.clone()).to_string();
                    format!(
                        "{} {} → {r}",
                        call.name,
                        args.chars().take(200).collect::<String>()
                    )
                };
                match r {
                    Ok((suite, s2)) => {
                        ajouter(&mut answer, &suite);
                        texte = suite;
                        stats = s2;
                        // Une trace courte suffit : le détail est encore dans le contexte.
                        acquis.push(trace(&out.resume.clone().into()));
                    }
                    Err(e) if e.is::<ContextePlein>() && reprises < 3 => {
                        reprises += 1;
                        acquis.push(trace(&response));
                        images = if images_ok {
                            out.images.clone()
                        } else {
                            Vec::new()
                        };
                        self.reconstruire(session, tools.as_deref(), emit);
                        message = reprise(prompt, &acquis);
                        note = false;
                        continue 'demande;
                    }
                    Err(e) => return Err(e),
                }
            }
        }
    }
}

/// Note dans le journal, à la fin d'une réponse, combien Jérémie a attendu.
pub(super) struct Duree<'a> {
    pub(super) debut: Instant,
    pub(super) premier: &'a Cell<Option<Duration>>,
}

impl Drop for Duree<'_> {
    fn drop(&mut self) {
        let premier = match self.premier.get() {
            Some(d) => format!("{:.1} s", d.as_secs_f32()),
            None => "jamais".into(),
        };
        tracing::info!(
            "réponse en {:.1} s, premier mot : {premier}",
            self.debut.elapsed().as_secs_f32()
        );
    }
}

/// Lecture et écriture d'une étape, pour le journal. Jamais le contenu : il est en clair.
pub(super) fn compte(s: &embryon_llm::GenStats) -> String {
    format!(
        "{} tokens lus à {:.0}/s, {} écrits à {:.0}/s dont {} de réflexion, contexte {}",
        s.prompt_tokens, s.prompt_tps, s.gen_tokens, s.gen_tps, s.pensees, s.ctx_used
    )
}

/// Ce que Jérémie lit si le modèle n'a rien écrit, même relancé.
pub(super) fn reponse_de_secours(acquis: &[String]) -> String {
    let fait = match acquis.last() {
        Some(a) => format!(
            " Ce que j'avais fait juste avant : {}.",
            a.chars().take(200).collect::<String>()
        ),
        None => String::new(),
    };
    format!(
        "Je n'ai pas réussi à écrire ma réponse, même en recommençant.{fait} Redemande-le-moi, \
         si possible avec d'autres mots."
    )
}

/// Début d'une réponse trop longue pour rester sous ses yeux.
#[derive(Default)]
pub(super) struct DejaEcrit {
    resume: String,
    /// Longueur du texte déjà résumé.
    octets: usize,
}

/// Un message plus long que `max` tokens est lu en entier, partie par partie : elle répond avec
/// son début et sa fin mot pour mot, et ses notes sur tout le reste. `None` si on l'arrête.
fn lire_par_parties(
    session: &mut ChatSession<'_>,
    message: &str,
    max: usize,
    emit: &dyn Fn(Event),
) -> Result<Option<String>> {
    if session.compter(message) <= max {
        return Ok(Some(message.to_owned()));
    }
    // Sa demande est presque toujours au début ou à la fin.
    let bords = contexte::couper(message, max / 4, &|t| session.compter(t));
    let place = (session.n_ctx() / 2).min(12288);
    let mut texte = message.to_owned();
    // Des notes elles-mêmes trop longues sont relues à leur tour.
    for passage in 0..3 {
        let parties = contexte::morceaux(&texte, place, &|t| session.compter(t));
        let n = parties.len();
        let par_note = (max * 5 / 8 / n).clamp(200, 1500);
        let mut notes = Vec::new();
        for (i, partie) in parties.iter().enumerate() {
            emit(Event::Progress {
                message: if passage == 0 {
                    format!("Je lis ton texte en entier : partie {} sur {n}…", i + 1)
                } else {
                    "Je relis mes notes sur ton texte…".into()
                },
            });
            session.preparer(contexte::SYSTEME_PARTIE, &[], Vec::new(), 0);
            let lu = format!(
                "Son message, début et fin :\n{bords}\n\n---\nPartie {} sur {n} :\n{partie}",
                i + 1
            );
            let (note, stats) = session.ask(&lu, par_note, |_| {})?;
            if stats.interrompue {
                return Ok(None);
            }
            notes.push(format!("Partie {} sur {n} : {}", i + 1, note.trim()));
        }
        texte = notes.join("\n");
        if session.compter(&texte) <= max * 3 / 4 {
            break;
        }
    }
    tracing::info!("message trop long pour le contexte : lu par parties");
    let texte = contexte::couper(&texte, max * 3 / 4, &|t| session.compter(t));
    // La place que les notes ne prennent pas va au texte lui-même.
    let libre = max.saturating_sub(session.compter(&texte)).max(max / 4);
    let bords = contexte::couper(message, libre, &|t| session.compter(t));
    Ok(Some(format!(
        "{bords}\n\n[Pour toi : son message est trop long pour être sous tes yeux en entier. Tu l'as \
         lu en entier, voici tes notes. S'il faut un passage mot pour mot qui n'y est pas, \
         dis-le-lui.]\n{texte}"
    )))
}

/// Le modèle tourne en rond : la fin de son texte y est déjà plusieurs fois.
pub(super) fn radote(texte: &str) -> bool {
    let debut = texte
        .char_indices()
        .rev()
        .nth(79)
        .map_or(texte.len(), |(i, _)| i);
    let fin = &texte[debut..];
    !fin.trim().is_empty() && texte.matches(fin).count() >= 4
}

/// Ses 6 000 derniers caractères redisent presque toujours les mêmes groupes de cinq mots : il
/// tourne en rond sans se répéter exactement. Il ne sera pas poursuivi, mais reste entier.
pub(super) fn peu_de_neuf(texte: &str) -> bool {
    let n = texte.chars().count();
    if n < 6000 {
        return false;
    }
    let fin: String = texte.chars().skip(n - 6000).collect();
    let mots: Vec<&str> = fin.split_whitespace().collect();
    let groupes = mots.windows(5).count();
    let neufs: std::collections::HashSet<_> = mots.windows(5).collect();
    groupes >= 200 && neufs.len() * 3 < groupes
}

/// Fin d'un texte, `max` tokens au plus.
pub(super) fn fin_de<'a>(texte: &'a str, max: usize, compter: &dyn Fn(&str) -> usize) -> &'a str {
    let mut fin = texte;
    while compter(fin) > max {
        let n = fin.chars().count() / 4;
        let coupe = fin
            .char_indices()
            .nth(n.max(1))
            .map_or(fin.len(), |(i, _)| i);
        fin = &fin[coupe..];
    }
    fin
}

/// Demande reprise dans un contexte neuf, avec ce que les outils ont déjà donné.
pub(super) fn reprise(prompt: &str, acquis: &[String]) -> String {
    if acquis.is_empty() {
        return prompt.to_owned();
    }
    format!(
        "{prompt}\n\n[Déjà fait pour cette demande, ne le refais pas : continue]\n- {}",
        acquis.join("\n- ")
    )
}

pub(super) fn ajouter(answer: &mut String, suite: &str) {
    if !answer.is_empty() && !suite.is_empty() {
        answer.push('\n');
    }
    answer.push_str(suite);
}
