//! Empreinte digitale par Windows Hello (choix de Jérémie, 2026-12-15) :
//! utilisée seulement si un lecteur d'empreinte digitale est branché. Alors :
//! au démarrage, mot de passe puis empreinte ; et les actions sensibles
//! (connexion, achat, envoi…) se valident au doigt. Sans lecteur, rien ne change :
//! mot de passe puis empreinte vocale.
//!
//! La vérification passe par l'invite officielle de Windows Hello
//! (`UserConsentVerifier`). Windows y propose aussi le code PIN en secours.
//! C'est un contrôle d'accès en plus du mot de passe : la clé du coffre, elle,
//! reste dérivée du mot de passe seul.

/// Un lecteur d'empreinte digitale est-il branché et prêt pour Windows Hello ?
#[cfg(windows)]
pub fn lecteur_present() -> bool {
    use windows::Win32::Devices::BiometricFramework::{
        WinBioEnumBiometricUnits, WinBioFree, WINBIO_UNIT_SCHEMA,
    };
    const WINBIO_TYPE_FINGERPRINT: u32 = 0x0000_0008;
    let mut schemas: *mut WINBIO_UNIT_SCHEMA = std::ptr::null_mut();
    let mut n: usize = 0;
    // SAFETY : appel documenté ; le tableau renvoyé est libéré par WinBioFree.
    let ok = unsafe { WinBioEnumBiometricUnits(WINBIO_TYPE_FINGERPRINT, &mut schemas, &mut n) };
    if !schemas.is_null() {
        let _ = unsafe { WinBioFree(schemas as *const _) };
    }
    if ok.is_err() || n == 0 {
        return false;
    }
    // Le lecteur doit aussi être configuré dans Windows Hello (doigt enregistré).
    use windows::Security::Credentials::UI::{
        UserConsentVerifier, UserConsentVerifierAvailability,
    };
    UserConsentVerifier::CheckAvailabilityAsync()
        .and_then(|op| op.join())
        .map(|a| a == UserConsentVerifierAvailability::Available)
        .unwrap_or(false)
}

#[cfg(not(windows))]
pub fn lecteur_present() -> bool {
    false
}

/// Demande l'empreinte (invite Windows Hello attachée à la fenêtre `hwnd`).
/// Bloquant : à appeler hors du fil de l'interface.
#[cfg(windows)]
pub fn verifier(hwnd: isize, message: &str) -> anyhow::Result<bool> {
    use windows::core::{factory, HSTRING};
    use windows::Security::Credentials::UI::{UserConsentVerificationResult, UserConsentVerifier};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::WinRT::IUserConsentVerifierInterop;
    use windows_future::IAsyncOperation;

    let interop = factory::<UserConsentVerifier, IUserConsentVerifierInterop>()?;
    // SAFETY : `hwnd` est la poignée de la fenêtre principale, vivante pendant l'appel.
    let op: IAsyncOperation<UserConsentVerificationResult> = unsafe {
        interop.RequestVerificationForWindowAsync(HWND(hwnd as *mut _), &HSTRING::from(message))?
    };
    Ok(op.join()? == UserConsentVerificationResult::Verified)
}

#[cfg(not(windows))]
pub fn verifier(_hwnd: isize, _message: &str) -> anyhow::Result<bool> {
    anyhow::bail!("Windows Hello n'existe que sous Windows")
}

use std::sync::{Arc, Mutex, OnceLock};

use embryon_runtime::agent::Event;

/// Distribue un événement de l'agent (voix puis page).
pub type Livrer = Arc<dyn Fn(Event) + Send + Sync>;

enum EtatPorte {
    Ouverte,
    /// Empreinte demandée : événements gardés jusqu'à la réponse.
    Attente(Vec<Event>),
    Fermee,
}

/// Porte d'entrée : après le mot de passe, attend l'empreinte (si lecteur).
pub struct Porte {
    etat: Mutex<EtatPorte>,
    lecteur: OnceLock<bool>,
    hwnd: Mutex<Option<isize>>,
}

impl Porte {
    pub fn new() -> Arc<Self> {
        let p = Arc::new(Self {
            etat: Mutex::new(EtatPorte::Ouverte),
            lecteur: OnceLock::new(),
            hwnd: Mutex::new(None),
        });
        // Détection en avance (quelques dizaines de ms) pour ne pas retarder le déverrouillage.
        let q = p.clone();
        let _ = std::thread::Builder::new()
            .name("embryon-hello".into())
            .spawn(move || {
                q.lecteur();
            });
        p
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn set_hwnd(&self, h: isize) {
        *self.hwnd.lock().unwrap() = Some(h);
    }

    /// Lecteur d'empreinte présent et configuré (détecté une fois).
    pub fn lecteur(&self) -> bool {
        *self.lecteur.get_or_init(lecteur_present)
    }

    /// Demande l'empreinte maintenant (validation d'une action sensible).
    pub fn verifier(&self, message: &str) -> bool {
        let h = self.hwnd.lock().unwrap().unwrap_or(0);
        match verifier(h, message) {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!("Windows Hello : {e:#}");
                false
            }
        }
    }

    /// Fait passer un événement de l'agent, ou le garde tant que l'empreinte n'est pas donnée.
    /// `refus` est appelé si l'empreinte est refusée trois fois.
    pub fn passer(
        self: &Arc<Self>,
        ev: Event,
        livrer: &Livrer,
        refus: Arc<dyn Fn() + Send + Sync>,
    ) {
        let mut e = self.etat.lock().unwrap();
        match &mut *e {
            EtatPorte::Fermee => {}
            EtatPorte::Attente(file) => file.push(ev),
            EtatPorte::Ouverte => {
                if matches!(ev, Event::Unlocked { .. }) && self.lecteur() {
                    *e = EtatPorte::Attente(Vec::new());
                    drop(e);
                    // La page affiche « coffre ouvert » ; la suite attend l'empreinte.
                    livrer(ev);
                    livrer(Event::Progress {
                        message: "Pose ton doigt sur le lecteur d'empreinte…".into(),
                    });
                    let moi = self.clone();
                    let livrer = livrer.clone();
                    let _ = std::thread::Builder::new()
                        .name("embryon-hello-demarrage".into())
                        .spawn(move || moi.attendre_empreinte(&livrer, &*refus));
                } else {
                    drop(e);
                    livrer(ev);
                }
            }
        }
    }

    fn attendre_empreinte(&self, livrer: &Livrer, refus: &(dyn Fn() + Send + Sync)) {
        let ok = (0..3).any(|_| self.verifier("Embryon : confirme que c'est bien toi"));
        let file = {
            let mut e = self.etat.lock().unwrap();
            match std::mem::replace(
                &mut *e,
                if ok {
                    EtatPorte::Ouverte
                } else {
                    EtatPorte::Fermee
                },
            ) {
                EtatPorte::Attente(f) => f,
                _ => Vec::new(),
            }
        };
        if ok {
            for ev in file {
                livrer(ev);
            }
        } else {
            refus();
        }
    }
}
