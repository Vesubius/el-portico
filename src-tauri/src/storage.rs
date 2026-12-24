use crate::crypto::{self, Envelope, VaultKey};
use crate::error::{AppError, Result};
use crate::model::{Draft, Entry, Meta};
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Local, per-account encrypted file store.
///
/// Layout under the accounts root:
///   <uid>/meta.enc
///   <uid>/drafts/<bookId>.enc
///   <uid>/entries/<bookId>/<entryId>.enc
///
/// Every file is an AES-256-GCM envelope whose AAD binds the account UID,
/// record kind and record id, so files cannot be moved between accounts or
/// records without failing authentication.
pub struct Storage {
    accounts_root: PathBuf,
}

impl Storage {
    pub fn new(accounts_root: PathBuf) -> Self {
        Self { accounts_root }
    }

    pub fn accounts_root(&self) -> &Path {
        &self.accounts_root
    }

    pub fn is_valid_uid(uid: &str) -> bool {
        !uid.is_empty()
            && uid.len() <= 128
            && uid
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    }

    fn is_safe_component(value: &str) -> bool {
        !value.is_empty()
            && value.len() <= 128
            && value
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    }

    fn account_dir(&self, uid: &str) -> Result<PathBuf> {
        if !Self::is_valid_uid(uid) {
            return Err(AppError::new(
                "invalid_account",
                "El identificador de cuenta no es válido.",
            ));
        }
        Ok(self.accounts_root.join(uid))
    }

    fn meta_path(&self, uid: &str) -> Result<PathBuf> {
        Ok(self.account_dir(uid)?.join("meta.enc"))
    }

    fn drafts_dir(&self, uid: &str) -> Result<PathBuf> {
        Ok(self.account_dir(uid)?.join("drafts"))
    }

    fn draft_path(&self, uid: &str, book_id: &str) -> Result<PathBuf> {
        if !Self::is_safe_component(book_id) {
            return Err(AppError::new("invalid_book", "El libro no es válido."));
        }
        Ok(self.drafts_dir(uid)?.join(format!("{book_id}.enc")))
    }

    fn entries_dir(&self, uid: &str, book_id: &str) -> Result<PathBuf> {
        if !Self::is_safe_component(book_id) {
            return Err(AppError::new("invalid_book", "El libro no es válido."));
        }
        Ok(self.account_dir(uid)?.join("entries").join(book_id))
    }

    fn entry_path(&self, uid: &str, book_id: &str, entry_id: &str) -> Result<PathBuf> {
        if !Self::is_safe_component(entry_id) {
            return Err(AppError::new(
                "invalid_entry",
                "El identificador de la hoja no es válido.",
            ));
        }
        Ok(self
            .entries_dir(uid, book_id)?
            .join(format!("{entry_id}.enc")))
    }

    pub fn has_account_files(&self, uid: &str) -> Result<bool> {
        let dir = self.account_dir(uid)?;
        if !dir.exists() {
            return Ok(false);
        }
        fn walk(dir: &Path) -> Result<bool> {
            for entry in fs::read_dir(dir)? {
                let entry = entry?;
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if name.starts_with(".tmp-") {
                    continue;
                }
                if entry.file_type()?.is_dir() {
                    if walk(&entry.path())? {
                        return Ok(true);
                    }
                } else if entry.file_type()?.is_file() {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        walk(&dir)
    }

    pub fn meta_exists(&self, uid: &str) -> Result<bool> {
        Ok(self.meta_path(uid)?.exists())
    }

    pub fn save_meta(&self, uid: &str, key: &VaultKey, meta: &Meta) -> Result<()> {
        let path = self.meta_path(uid)?;
        let envelope = encrypt_json(key, &crypto::meta_aad(uid), meta)?;
        write_atomic(&path, &envelope)
    }

    pub fn load_meta(&self, uid: &str, key: &VaultKey) -> Result<Option<Meta>> {
        let path = self.meta_path(uid)?;
        match read_optional_file(&path)? {
            None => Ok(None),
            Some(bytes) => Ok(Some(decrypt_json(
                key,
                &crypto::meta_aad(uid),
                &bytes,
            )?)),
        }
    }

    pub fn save_draft(&self, uid: &str, key: &VaultKey, book_id: &str, draft: &Draft) -> Result<()> {
        let path = self.draft_path(uid, book_id)?;
        let envelope = encrypt_json(key, &crypto::draft_aad(uid, book_id), draft)?;
        write_atomic(&path, &envelope)
    }

    pub fn load_draft(
        &self,
        uid: &str,
        key: &VaultKey,
        book_id: &str,
    ) -> Result<Option<Draft>> {
        let path = self.draft_path(uid, book_id)?;
        match read_optional_file(&path)? {
            None => Ok(None),
            Some(bytes) => Ok(Some(decrypt_json(
                key,
                &crypto::draft_aad(uid, book_id),
                &bytes,
            )?)),
        }
    }

    pub fn entry_exists(&self, uid: &str, book_id: &str, entry_id: &str) -> Result<bool> {
        Ok(self.entry_path(uid, book_id, entry_id)?.exists())
    }

    pub fn load_entry(
        &self,
        uid: &str,
        key: &VaultKey,
        book_id: &str,
        entry_id: &str,
    ) -> Result<Option<Entry>> {
        let path = self.entry_path(uid, book_id, entry_id)?;
        match read_optional_file(&path)? {
            None => Ok(None),
            Some(bytes) => Ok(Some(decrypt_json(
                key,
                &crypto::entry_aad(uid, book_id, entry_id),
                &bytes,
            )?)),
        }
    }

    /// Write a new immutable entry. Returns true if it was created, false if an
    /// entry with the same id already existed (existing bytes are never replaced).
    pub fn save_entry_new(&self, uid: &str, key: &VaultKey, entry: &Entry) -> Result<bool> {
        let path = self.entry_path(uid, &entry.book_id, &entry.id)?;
        let envelope = encrypt_json(
            key,
            &crypto::entry_aad(uid, &entry.book_id, &entry.id),
            entry,
        )?;
        write_new_atomic(&path, &envelope)
    }

    pub fn list_entries(&self, uid: &str, key: &VaultKey, book_id: &str) -> Result<Vec<Entry>> {
        let dir = self.entries_dir(uid, book_id)?;
        if !dir.exists() {
            return Ok(Vec::new());
        }
        let mut entries = Vec::new();
        for item in fs::read_dir(&dir)? {
            let item = item?;
            let name = item.file_name();
            let name = name.to_string_lossy();
            if name.starts_with(".tmp-") || !name.ends_with(".enc") {
                continue;
            }
            let entry_id = &name[..name.len() - 4];
            if let Some(entry) = self.load_entry(uid, key, book_id, entry_id)? {
                entries.push(entry);
            }
        }
        entries.sort_by(|a, b| a.created_at.cmp(&b.created_at).then_with(|| a.id.cmp(&b.id)));
        Ok(entries)
    }

    pub fn find_entry_by_seal_fragment(
        &self,
        uid: &str,
        key: &VaultKey,
        book_id: &str,
        seal_fragment_id: &str,
    ) -> Result<Option<Entry>> {
        Ok(self
            .list_entries(uid, key, book_id)?
            .into_iter()
            .find(|entry| entry.seal_fragment_id == seal_fragment_id))
    }

    /// Roll back the meta file created by a failed first-time account setup.
    /// Only uses non-recursive removals so it can never delete other records.
    pub fn rollback_new_meta(&self, uid: &str) -> Result<()> {
        let meta_path = self.meta_path(uid)?;
        match fs::remove_file(&meta_path) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(err.into()),
        }
        let account_dir = self.account_dir(uid)?;
        let _ = fs::remove_dir(&account_dir);
        Ok(())
    }
}

fn encrypt_json<T: Serialize>(key: &VaultKey, aad: &str, value: &T) -> Result<Vec<u8>> {
    let plaintext = serde_json::to_vec(value)
        .map_err(|_| AppError::new("serialization_error", "No se pudo serializar el registro."))?;
    let envelope = key.encrypt(aad, &plaintext)?;
    serde_json::to_vec(&envelope)
        .map_err(|_| AppError::new("serialization_error", "No se pudo serializar el registro."))
}

fn decrypt_json<T: DeserializeOwned>(key: &VaultKey, aad: &str, bytes: &[u8]) -> Result<T> {
    let envelope: Envelope = serde_json::from_slice(bytes)
        .map_err(|_| AppError::new("corrupt_storage", "El registro local está dañado."))?;
    let plaintext = key.decrypt(aad, &envelope)?;
    serde_json::from_slice(&plaintext)
        .map_err(|_| AppError::new("corrupt_storage", "El registro local está dañado."))
}

fn read_optional_file(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.into()),
    }
}

fn create_dir_all(path: &Path) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)?;
    Ok(())
}

fn open_private_create_new(path: &Path) -> Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    Ok(options.open(path)?)
}

fn random_temp_suffix() -> String {
    crypto::random_hex(12).unwrap_or_else(|_| {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        format!("{now:x}")
    })
}

fn sync_dir(dir: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        File::open(dir)?.sync_all()?;
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
    }
    Ok(())
}

fn write_temp_durable(parent: &Path, bytes: &[u8]) -> Result<PathBuf> {
    create_dir_all(parent)?;
    let tmp = parent.join(format!(".tmp-{}-{}", std::process::id(), random_temp_suffix()));
    let mut file = open_private_create_new(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    sync_dir(parent)?;
    Ok(tmp)
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| AppError::new("storage_error", "Ruta de almacenamiento inválida."))?;
    let tmp = write_temp_durable(parent, bytes)?;
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(err.into());
    }
    sync_dir(parent)?;
    Ok(())
}

fn write_new_atomic(path: &Path, bytes: &[u8]) -> Result<bool> {
    let parent = path
        .parent()
        .ok_or_else(|| AppError::new("storage_error", "Ruta de almacenamiento inválida."))?;
    let tmp = write_temp_durable(parent, bytes)?;
    match fs::hard_link(&tmp, path) {
        Ok(()) => {
            let _ = fs::remove_file(&tmp);
            sync_dir(parent)?;
            Ok(true)
        }
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
            let _ = fs::remove_file(&tmp);
            Ok(false)
        }
        Err(err) => {
            let _ = fs::remove_file(&tmp);
            Err(err.into())
        }
    }
}
