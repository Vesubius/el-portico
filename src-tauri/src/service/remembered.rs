use super::{AuthSession, JournalService};
use crate::crypto::{parse_recovery_key, RECOVERY_KEY_PREFIX};
use crate::error::{AppError, Result};
use crate::storage::write_atomic;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Preferences {
    last_email: Option<String>,
    recovery_files: BTreeMap<String, PathBuf>, // verified UID -> picker selection
}

fn prefs_error() -> AppError {
    AppError::new("preferences_error", "No se pudo acceder a las preferencias locales.")
}

pub(super) fn not_signed_in() -> AppError {
    AppError::new("not_signed_in", "Iniciá sesión para continuar.")
}

pub(super) fn session_changed() -> AppError {
    AppError::new("session_changed", "La sesión cambió. Volvé a intentar.")
}

impl Preferences {
    fn load(path: &Path) -> Result<Self> {
        match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| prefs_error()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(_) => Err(prefs_error()),
        }
    }

    fn save(&self, path: &Path) -> Result<()> {
        write_atomic(path, &serde_json::to_vec(self).map_err(|_| prefs_error())?)
    }

    fn name(&self, uid: &str) -> Value {
        json!({"name": self.recovery_files.get(uid).and_then(|p| p.file_name()).and_then(|n| n.to_str())})
    }
}

impl JournalService {
    fn prefs_path(&self) -> Result<PathBuf> {
        Ok(self.storage.accounts_root().parent().ok_or_else(prefs_error)?.join("preferences.json"))
    }

    // Serialize preference updates and session transitions under the same lock.
    // A local preference failure must not break authentication/manual recovery.
    pub(super) fn start_session(&self, session: AuthSession, remember: Option<bool>) -> Result<Value> {
        let mut guard = self.state.lock().unwrap();
        let update = || -> Result<()> {
            if let (Some(remember), Some(email)) = (remember, session.email.as_ref()) {
                let path = self.prefs_path()?;
                let mut prefs = Preferences::load(&path)?;
                if remember || prefs.last_email.as_ref() == Some(email) {
                    prefs.last_email = remember.then(|| email.clone());
                    prefs.save(&path)?;
                }
            }
            Ok(())
        };
        let result = update();
        guard.session_epoch += 1;
        guard.session = Some(session);
        guard.unlocked = None;
        Ok(if result.is_err() { json!({"preferenceWarning": "No se pudo actualizar el correo recordado."}) } else { json!({}) })
    }

    pub(super) fn remembered_action(&self, action: &str, payload: Value) -> Result<Value> {
        if !payload.as_object().is_some_and(|obj| obj.is_empty()) {
            return Err(AppError::new("invalid_payload", "Esta acción no admite parámetros."));
        }
        // Same lock order as manual unlock. Never hold either lock across the chooser.
        let _vault = (action == "unlock_recovery_file").then(|| self.lock_vault());
        let mut guard = self.state.lock().unwrap();
        let path = self.prefs_path()?;
        if action == "remembered_email" {
            return Ok(json!({"email": Preferences::load(&path)?.last_email}));
        }
        let session = guard.session.clone().ok_or_else(not_signed_in)?;
        let epoch = guard.session_epoch;
        let uid = &session.uid;
        if action == "choose_recovery_file" {
            drop(guard);
            let choice = self.chooser.choose_recovery_file()?;
            guard = self.state.lock().unwrap();
            if guard.session_epoch != epoch {
                return Err(session_changed());
            }
            let mut prefs = Preferences::load(&path)?;
            if let Some(choice) = choice {
                if !choice.is_absolute() || choice.file_name().is_none() || choice.to_str().is_none() {
                    return Err(AppError::new("invalid_file_path", "Elegí un archivo local válido."));
                }
                prefs.recovery_files.insert(uid.clone(), choice);
                prefs.last_email = session.email;
                prefs.save(&path)?;
            }
            return Ok(prefs.name(uid));
        }
        let mut prefs = Preferences::load(&path)?;
        match action {
            "recovery_file" => Ok(prefs.name(uid)),
            "forget_recovery_file" => {
                prefs.recovery_files.remove(uid);
                if prefs.last_email == session.email {
                    prefs.last_email = None;
                }
                prefs.save(&path)?;
                Ok(json!({}))
            }
            "unlock_recovery_file" => {
                let file = prefs.recovery_files.get(uid).ok_or_else(|| AppError::new(
                    "recovery_file_not_set", "No hay un archivo recordado para esta cuenta.",
                ))?;
                let raw = read_key(file)?;
                drop(guard);
                self.unlock_for(session, epoch, raw)
            }
            _ => unreachable!(),
        }
    }
}

fn read_key(path: &Path) -> Result<[u8; 32]> {
    const MAX_BYTES: u64 = 64 * 1024;
    let invalid = || AppError::new("invalid_recovery_file", "El archivo no contiene un código de recuperación válido.");
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // A remembered file may have been replaced with a FIFO or symlink.
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
    }
    let file = options.open(path).map_err(|e| match e.kind() {
        ErrorKind::NotFound => AppError::new("recovery_file_missing", "No se encontró el archivo recordado."),
        _ => AppError::new("recovery_file_unreadable", "No se pudo abrir el archivo recordado."),
    })?;
    if !file.metadata()?.is_file() { return Err(invalid()); }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(AppError::new("recovery_file_too_large", "El archivo supera el límite de 64 KiB."));
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| invalid())?;
    let mut keys = text.lines().map(str::trim).filter(|line| line.starts_with(RECOVERY_KEY_PREFIX));
    let key = keys.next().ok_or_else(invalid)?;
    if keys.next().is_some() { return Err(invalid()); }
    parse_recovery_key(key).map_err(|_| invalid())
}
