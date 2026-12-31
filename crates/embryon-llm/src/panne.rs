//! La carte refuse de la place pendant un calcul : un jeu ou un logiciel vient de la remplir.
//!
//! llama.cpp lève alors une exception qui traverserait Rust et fermerait le programme. Elle est
//! rattrapée dans llama.cpp (vendor/llama-cpp-sys-2/build.rs) : le calcul échoue, tous les
//! suivants de ce contexte aussi, et l'agent recharge le modèle sans perdre la conversation.

use std::ffi::c_int;
use std::sync::atomic::{AtomicI32, Ordering};

use llama_cpp_2::DecodeError;

unsafe extern "C" {
    // Exceptions rattrapées depuis la dernière lecture.
    static llama_embryon_panne: AtomicI32;
    // Essai : le n-ième calcul à partir d'ici échoue comme sur une carte pleine (0 : jamais).
    static llama_embryon_panne_essai: AtomicI32;
}
const _: () = assert!(size_of::<c_int>() == size_of::<AtomicI32>());

/// Vrai si un calcul a échoué ainsi depuis le dernier appel : le modèle est à recharger.
pub fn prendre() -> bool {
    // SAFETY: entier de 32 bits aligné, défini par llama.cpp.
    unsafe { llama_embryon_panne.swap(0, Ordering::SeqCst) != 0 }
}

/// La même chose, sans l'effacer.
pub fn survenue() -> bool {
    // SAFETY: comme ci-dessus.
    unsafe { llama_embryon_panne.load(Ordering::SeqCst) != 0 }
}

/// Fait échouer le n-ième calcul à venir.
pub fn simuler(n: i32) {
    // SAFETY: comme ci-dessus.
    unsafe { llama_embryon_panne_essai.store(n, Ordering::SeqCst) };
}

/// Un calcul a échoué, quelle qu'en soit la cause : le détail n'est pas pour l'écran.
pub fn de_calcul(e: &anyhow::Error) -> bool {
    e.chain().any(|c| c.is::<DecodeError>())
}

/// Le pilote a perdu la carte : seul un nouveau lancement la rouvre.
pub fn carte_perdue(e: &anyhow::Error) -> bool {
    e.chain().any(|c| {
        matches!(
            c.downcast_ref::<DecodeError>(),
            Some(DecodeError::Unknown(-3))
        )
    })
}
