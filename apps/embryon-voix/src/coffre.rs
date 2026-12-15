//! Accès au coffre pour l'empreinte vocale (stockée chiffrée dans la mémoire).

use anyhow::{bail, Result};
use embryon_core::Config;
use embryon_memory::{Memory, UnlockError, Vault};
use embryon_voice::VoicePrint;

/// Clé de l'empreinte vocale dans le coffre.
pub const KEY: &str = "empreinte_vocale";

/// Variable lue à la place de la saisie (tests automatiques uniquement), comme `embryon`.
const ENV_PASSWORD: &str = "EMBRYON_MOT_DE_PASSE";

pub fn read_password() -> Result<String> {
    if let Ok(p) = std::env::var(ENV_PASSWORD) {
        return Ok(p);
    }
    Ok(rpassword::prompt_password("Mot de passe d'Embryon : ")?)
}

/// Ouvre la mémoire du coffre existant.
pub fn open(cfg: &Config, password: &str) -> Result<Memory> {
    let dir = cfg.vault_dir();
    if !Vault::exists(&dir) {
        bail!("pas encore de coffre : lance d'abord « embryon chat » pour le créer");
    }
    match Vault::open(&dir, password) {
        Ok(v) => Memory::open(&v),
        Err(UnlockError::WrongSecret) => bail!("mot de passe incorrect"),
        Err(e) => Err(e.into()),
    }
}

/// Empreinte vocale enregistrée, s'il y en a une.
pub fn load_print(mem: &Memory) -> Result<Option<VoicePrint>> {
    match mem.meta(KEY)? {
        Some(s) => Ok(Some(VoicePrint::from_json(&s)?)),
        None => Ok(None),
    }
}

pub fn save_print(mem: &Memory, p: &VoicePrint) -> Result<()> {
    mem.set_meta(KEY, &p.to_json())
}
