use crate::auth::{AuthClient, AuthSession, FirebaseConfig};
use crate::chooser::{RecoveryFileChooser, UnsupportedFileChooser};
use crate::crypto::{self, derive_vault_key, generate_recovery_key, parse_recovery_key, Envelope, VaultKey};
use crate::error::{AppError, Result};
use crate::firestore::FirestoreClient;
use crate::model::{
    combine_fragments, Draft, Entry, EntryView, Fragment, Meta, StateView, DEFAULT_PAUSE_SECONDS,
    MAX_PAUSE_SECONDS, MIN_PAUSE_SECONDS,
};
use crate::storage::Storage;
use crate::transport::HttpTransport;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

mod remembered;

pub struct JournalService {
    pub(crate) storage: Storage,
    pub(crate) transport: Arc<dyn HttpTransport>,
    pub(crate) config: FirebaseConfig,
    pub(crate) state: Mutex<ServiceState>,
    /// Serializes local read-modify-write vault operations. Never held across
    /// network calls; sync re-checks the current local record under this lock
    /// before writing anything it fetched from Firestore.
    vault_lock: Mutex<()>,
    /// Serializes sync runs so two local syncs cannot interleave remote writes.
    sync_lock: Mutex<()>,
    chooser: Arc<dyn RecoveryFileChooser>,
}

#[derive(Default)]
pub(crate) struct ServiceState {
    session_epoch: u64,
    pub(crate) session: Option<AuthSession>,
    pub(crate) unlocked: Option<UnlockedAccount>,
}

#[derive(Clone)]
pub(crate) struct UnlockedAccount {
    pub(crate) uid: String,
    pub(crate) key: Arc<VaultKey>,
}

#[derive(Deserialize)]
struct CredentialsPayload {
    email: String,
    password: String,
    #[serde(rename = "rememberEmail")]
    remember_email: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecoveryKeyPayload {
    recovery_key: String,
}

#[derive(Deserialize)]
struct PausePayload {
    seconds: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RenameBookPayload {
    book_id: String,
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BookPayload {
    book_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StashPayload {
    book_id: String,
    fragment_id: String,
    outside: String,
    inside: String,
}

#[derive(Deserialize)]
struct EmptyPayload {}

impl JournalService {
    pub fn new(
        storage: Storage,
        transport: Arc<dyn HttpTransport>,
        config: FirebaseConfig,
    ) -> Self {
        Self::with_chooser(
            storage,
            transport,
            config,
            Arc::new(UnsupportedFileChooser),
        )
    }

    pub fn with_chooser(
        storage: Storage,
        transport: Arc<dyn HttpTransport>,
        config: FirebaseConfig,
        chooser: Arc<dyn RecoveryFileChooser>,
    ) -> Self {
        Self {
            storage,
            transport,
            config,
            state: Mutex::new(ServiceState::default()),
            vault_lock: Mutex::new(()),
            sync_lock: Mutex::new(()),
            chooser,
        }
    }

    fn lock_vault(&self) -> std::sync::MutexGuard<'_, ()> {
        self.vault_lock.lock().unwrap()
    }

    pub fn handle(&self, action: &str, payload: Value) -> Result<Value> {
        match action {
            "state" => self.state_view(),
            "remembered_email" | "recovery_file" | "choose_recovery_file" | "forget_recovery_file"
            | "unlock_recovery_file" => self.remembered_action(action, payload),
            "sign_up" => self.sign_up(payload),
            "sign_in" => self.sign_in(payload),
            "create_key" => self.create_key(payload),
            "unlock" => self.unlock(payload),
            "sign_out" => self.sign_out(payload),
            "set_pause" => self.set_pause(payload),
            "rename_book" => self.rename_book(payload),
            "stash" => self.stash(payload),
            "has_draft" => self.has_draft(payload),
            "seal_now" => self.seal_now(payload),
            "list_entries" => self.list_entries(payload),
            "sync" => self.sync(payload),
            _ => Err(AppError::new(
                "unknown_action",
                "La acción solicitada no existe.",
            )),
        }
    }

    fn auth_client(&self) -> AuthClient {
        AuthClient::new(self.transport.clone(), self.config.clone())
    }

    fn firestore_client(&self) -> FirestoreClient {
        FirestoreClient::new(self.transport.clone(), self.config.clone())
    }

    fn require_session(&self) -> Result<AuthSession> {
        self.state
            .lock()
            .unwrap()
            .session
            .clone()
            .ok_or_else(|| AppError::new("not_signed_in", "Iniciá sesión para continuar."))
    }

    fn require_unlocked(&self) -> Result<(String, Arc<VaultKey>)> {
        let guard = self.state.lock().unwrap();
        let Some(session) = &guard.session else {
            return Err(AppError::new("not_signed_in", "Iniciá sesión para continuar."));
        };
        match &guard.unlocked {
            Some(account) if account.uid == session.uid => {
                Ok((account.uid.clone(), account.key.clone()))
            }
            _ => Err(AppError::new(
                "locked",
                "La bóveda está bloqueada. Ingresá tu clave de recuperación.",
            )),
        }
    }

    fn current_session_with_refresh(&self) -> Result<AuthSession> {
        let snapshot = self.require_session()?;
        if !snapshot.is_near_expiry() {
            return Ok(snapshot);
        }
        let refreshed = self
            .auth_client()
            .refresh(&snapshot.refresh_token, snapshot.email.as_deref())?;
        if refreshed.uid != snapshot.uid {
            return Err(AppError::new(
                "auth_failed",
                "Firebase devolvió una cuenta distinta al refrescar la sesión.",
            ));
        }
        let mut guard = self.state.lock().unwrap();
        match guard.session.as_mut() {
            Some(current)
                if current.uid == snapshot.uid
                    && current.refresh_token == snapshot.refresh_token
                    && current.id_token == snapshot.id_token =>
            {
                *current = refreshed.clone();
                Ok(refreshed)
            }
            _ => Err(AppError::new(
                "auth_failed",
                "La sesión cambió mientras se renovaba. Volvé a intentar.",
            )),
        }
    }

    fn load_meta(&self, uid: &str, key: &VaultKey) -> Result<Meta> {
        self.storage
            .load_meta(uid, key)?
            .ok_or_else(|| AppError::new("account_not_initialized", "La cuenta todavía no tiene clave."))
    }

    fn state_view(&self) -> Result<Value> {
        let guard = self.state.lock().unwrap();
        let Some(session) = guard.session.clone() else {
            let view = StateView {
                signed_in: false,
                unlocked: false,
                email: None,
                books: Vec::new(),
                pause_seconds: DEFAULT_PAUSE_SECONDS,
            };
            return serde_json::to_value(view)
                .map_err(|_| AppError::new("serialization_error", "No se pudo leer el estado."));
        };
        let unlocked = guard
            .unlocked
            .clone()
            .filter(|account| account.uid == session.uid);
        drop(guard);

        let view = if let Some(account) = unlocked {
            let meta = self.load_meta(&account.uid, &account.key)?;
            StateView {
                signed_in: true,
                unlocked: true,
                email: session.email,
                books: meta.books,
                pause_seconds: meta.pause_seconds,
            }
        } else {
            StateView {
                signed_in: true,
                unlocked: false,
                email: session.email,
                books: Vec::new(),
                pause_seconds: DEFAULT_PAUSE_SECONDS,
            }
        };
        serde_json::to_value(view)
            .map_err(|_| AppError::new("serialization_error", "No se pudo leer el estado."))
    }

    fn sign_up(&self, payload: Value) -> Result<Value> {
        let payload: CredentialsPayload = parse_payload(payload)?;
        let email = payload.email.trim().to_string();
        if email.is_empty() || payload.password.is_empty() {
            return Err(AppError::new(
                "invalid_payload",
                "Ingresá correo y contraseña.",
            ));
        }
        let session = self.auth_client().sign_up(&email, &payload.password)?;
        self.start_session(session, payload.remember_email)
    }

    fn sign_in(&self, payload: Value) -> Result<Value> {
        let payload: CredentialsPayload = parse_payload(payload)?;
        let email = payload.email.trim().to_string();
        if email.is_empty() || payload.password.is_empty() {
            return Err(AppError::new(
                "invalid_payload",
                "Ingresá correo y contraseña.",
            ));
        }
        let session = self.auth_client().sign_in(&email, &payload.password)?;
        self.start_session(session, payload.remember_email)
    }

    fn sign_out(&self, payload: Value) -> Result<Value> {
        let _: EmptyPayload = parse_payload(payload)?;
        let mut guard = self.state.lock().unwrap();
        guard.session_epoch += 1;
        guard.session = None;
        guard.unlocked = None;
        Ok(json!({}))
    }

    fn create_key(&self, payload: Value) -> Result<Value> {
        let _: EmptyPayload = parse_payload(payload)?;
        let _vault = self.lock_vault();
        let session = self.require_session()?;
        let uid = session.uid.clone();

        if self.storage.has_account_files(&uid)? {
            return Err(account_exists());
        }
        let firestore = self.firestore_client();
        if firestore.get_profile(&uid, &session.id_token)? {
            return Err(account_exists());
        }

        let recovery_key = generate_recovery_key()?;
        let raw = parse_recovery_key(&recovery_key)?;
        let key = Arc::new(derive_vault_key(&raw, &uid)?);
        let meta = Meta::default_at(now_millis());
        self.storage.save_meta(&uid, &key, &meta)?;

        if let Err(err) = firestore.create_profile(&uid, &session.id_token) {
            let _ = self.storage.rollback_new_meta(&uid);
            return Err(err);
        }
        // Publish the encrypted meta so another device can verify the user
        // recovery key against it. Failure here does not lose the local key:
        // a later sync retries the upload and this device still has its meta.
        if let Ok(envelope) = encrypt_payload(&key, &crypto::meta_aad(&uid), &meta) {
            let _ = firestore.put_document_payload(
                &uid,
                &session.id_token,
                "sealed_meta/main",
                &envelope,
            );
        }

        let mut guard = self.state.lock().unwrap();
        if let Some(current) = &guard.session {
            if current.uid == uid {
                guard.unlocked = Some(UnlockedAccount { uid, key });
            }
        }
        Ok(json!({ "recoveryKey": recovery_key }))
    }

    fn unlock(&self, payload: Value) -> Result<Value> {
        let payload: RecoveryKeyPayload = parse_payload(payload)?;
        let _vault = self.lock_vault();
        let guard = self.state.lock().unwrap();
        let session = guard.session.clone().ok_or_else(remembered::not_signed_in)?;
        let epoch = guard.session_epoch;
        drop(guard);
        self.unlock_for(session, epoch, parse_recovery_key(&payload.recovery_key)?)
    }

    // Caller holds vault_lock. Never re-resolve the account from renderer input
    // or from a newer login after the file or remote meta has been read.
    fn unlock_for(&self, session: AuthSession, epoch: u64, raw: [u8; 32]) -> Result<Value> {
        let uid = session.uid;
        let key = Arc::new(derive_vault_key(&raw, &uid)?);

        match self.storage.load_meta(&uid, &key) {
            Ok(Some(_)) => {}
            Ok(None) => {
                // New device: verify the user recovery key against the
                // encrypted meta retrieved from Firestore, then cache it
                // locally. No recovery key material is sent to Firebase.
                let firestore = self.firestore_client();
                let remote = firestore
                    .get_document_payload(&uid, &session.id_token, "sealed_meta/main")?
                    .ok_or_else(account_not_initialized)?;
                let envelope: Envelope = serde_json::from_str(&remote)
                    .map_err(|_| invalid_remote_data())?;
                let plaintext = key
                    .decrypt(&crypto::meta_aad(&uid), &envelope)
                    .map_err(|_| invalid_recovery_key())?;
                let meta: Meta = serde_json::from_slice(&plaintext)
                    .map_err(|_| AppError::new("corrupt_storage", "El registro remoto está dañado."))?;
                self.storage.save_meta(&uid, &key, &meta)?;
            }
            Err(err) if err.code == "decrypt_failed" => {
                return Err(invalid_recovery_key());
            }
            Err(err) => return Err(err),
        }

        let mut guard = self.state.lock().unwrap();
        if guard.session_epoch != epoch {
            return Err(remembered::session_changed());
        }
        guard.unlocked = Some(UnlockedAccount { uid, key });
        Ok(json!({}))
    }

    fn set_pause(&self, payload: Value) -> Result<Value> {
        let payload: PausePayload = parse_payload(payload)?;
        let _vault = self.lock_vault();
        let (uid, key) = self.require_unlocked()?;
        if payload.seconds < MIN_PAUSE_SECONDS as i64 || payload.seconds > MAX_PAUSE_SECONDS as i64 {
            return Err(AppError::new(
                "invalid_pause",
                "La pausa debe ser un entero entre 1 y 30 segundos.",
            ));
        }
        let mut meta = self.load_meta(&uid, &key)?;
        meta.pause_seconds = payload.seconds as u32;
        meta.updated_at = next_timestamp(meta.updated_at);
        self.storage.save_meta(&uid, &key, &meta)?;
        Ok(json!({}))
    }

    fn rename_book(&self, payload: Value) -> Result<Value> {
        let payload: RenameBookPayload = parse_payload(payload)?;
        let _vault = self.lock_vault();
        let (uid, key) = self.require_unlocked()?;
        let mut meta = self.load_meta(&uid, &key)?;
        if !meta.books.iter().any(|b| b.id == payload.book_id) {
            return Err(AppError::new("invalid_book", "El libro no es válido."));
        }
        let name = payload.name.trim().to_string();
        if name.is_empty() {
            return Err(AppError::new(
                "invalid_book_name",
                "El nombre del libro no puede estar vacío.",
            ));
        }
        if name.chars().count() > 60 {
            return Err(AppError::new(
                "invalid_book_name",
                "El nombre del libro admite hasta 60 caracteres.",
            ));
        }
        if let Some(book) = meta.books.iter_mut().find(|b| b.id == payload.book_id) {
            book.name = name;
        }
        meta.updated_at = next_timestamp(meta.updated_at);
        self.storage.save_meta(&uid, &key, &meta)?;
        Ok(json!({}))
    }

    fn stash(&self, payload: Value) -> Result<Value> {
        let payload: StashPayload = parse_payload(payload)?;
        let _vault = self.lock_vault();
        let (uid, key) = self.require_unlocked()?;
        let meta = self.load_meta(&uid, &key)?;
        ensure_book(&meta, &payload.book_id)?;
        validate_fragment_id(&payload.fragment_id)?;
        if payload.outside.trim().is_empty() && payload.inside.trim().is_empty() {
            return Err(AppError::new(
                "empty_fragment",
                "No hay texto para guardar en el borrador.",
            ));
        }

        let mut draft = match self.storage.load_draft(&uid, &key, &payload.book_id)? {
            Some(draft) if !draft.cleared && draft.id.is_some() => draft,
            _ => Draft::new_at(now_millis()),
        };
        if draft.fragments.iter().any(|f| f.id == payload.fragment_id) {
            return Ok(json!({}));
        }
        draft.fragments.push(Fragment {
            id: payload.fragment_id,
            outside: payload.outside,
            inside: payload.inside,
        });
        draft.updated_at = next_timestamp(draft.updated_at);
        self.storage.save_draft(&uid, &key, &payload.book_id, &draft)?;
        Ok(json!({}))
    }

    fn has_draft(&self, payload: Value) -> Result<Value> {
        let payload: BookPayload = parse_payload(payload)?;
        let _vault = self.lock_vault();
        let (uid, key) = self.require_unlocked()?;
        let meta = self.load_meta(&uid, &key)?;
        ensure_book(&meta, &payload.book_id)?;
        let has_draft = self
            .storage
            .load_draft(&uid, &key, &payload.book_id)?
            .map(|draft| draft.has_content())
            .unwrap_or(false);
        Ok(json!({ "hasDraft": has_draft }))
    }

    fn list_entries(&self, payload: Value) -> Result<Value> {
        let payload: BookPayload = parse_payload(payload)?;
        let _vault = self.lock_vault();
        let (uid, key) = self.require_unlocked()?;
        let meta = self.load_meta(&uid, &key)?;
        ensure_book(&meta, &payload.book_id)?;
        let entries = self.storage.list_entries(&uid, &key, &payload.book_id)?;
        let views: Vec<EntryView> = entries.into_iter().map(EntryView::from).collect();
        Ok(json!({ "entries": views }))
    }

    fn seal_now(&self, payload: Value) -> Result<Value> {
        let payload: StashPayload = parse_payload(payload)?;
        let _vault = self.lock_vault();
        let (uid, key) = self.require_unlocked()?;
        let meta = self.load_meta(&uid, &key)?;
        ensure_book(&meta, &payload.book_id)?;
        validate_fragment_id(&payload.fragment_id)?;
        let now = now_millis();

        // Crash recovery: entry already durable for this draft id, only the
        // durable draft tombstone is pending.
        if let Some(draft) = self.storage.load_draft(&uid, &key, &payload.book_id)? {
            if let Some(draft_id) = draft.id.as_deref() {
                if !draft.cleared && self.storage.entry_exists(&uid, &payload.book_id, draft_id)? {
                    let tombstone = Draft::cleared_at(next_timestamp(draft.updated_at));
                    self.storage
                        .save_draft(&uid, &key, &payload.book_id, &tombstone)?;
                    return Ok(json!({}));
                }
            }
        }

        // Idempotent retry after the draft was already cleared.
        if self
            .storage
            .find_entry_by_seal_fragment(&uid, &key, &payload.book_id, &payload.fragment_id)?
            .is_some()
        {
            return Ok(json!({}));
        }

        let existing_draft = self.storage.load_draft(&uid, &key, &payload.book_id)?;
        let active_draft = match existing_draft {
            Some(draft) if !draft.cleared && draft.id.is_some() => Some(draft),
            _ => None,
        };
        let final_has_content =
            !payload.outside.trim().is_empty() || !payload.inside.trim().is_empty();
        if active_draft.is_none() && !final_has_content {
            return Err(AppError::new(
                "empty_entry",
                "No hay texto para sellar una hoja nueva.",
            ));
        }

        let mut draft = active_draft.unwrap_or_else(|| Draft::new_at(now));
        if final_has_content
            && !draft
                .fragments
                .iter()
                .any(|f| f.id == payload.fragment_id)
        {
            draft.fragments.push(Fragment {
                id: payload.fragment_id.clone(),
                outside: payload.outside,
                inside: payload.inside,
            });
        }
        if draft.fragments.is_empty() {
            return Err(AppError::new(
                "empty_entry",
                "No hay texto para sellar una hoja nueva.",
            ));
        }
        draft.updated_at = next_timestamp(draft.updated_at);
        // Persist the final append before writing the immutable entry so a
        // crash cannot lose the text the user asked to seal.
        self.storage
            .save_draft(&uid, &key, &payload.book_id, &draft)?;

        let draft_id = draft
            .id
            .clone()
            .ok_or_else(|| AppError::new("corrupt_storage", "El borrador local está dañado."))?;
        let (outside, inside) = combine_fragments(&draft.fragments);
        let entry = Entry {
            id: draft_id,
            book_id: payload.book_id.clone(),
            created_at: now,
            seal_fragment_id: payload.fragment_id,
            outside,
            inside,
        };
        // Create-only + fsync: existing immutable entries are never replaced.
        self.storage.save_entry_new(&uid, &key, &entry)?;
        // Only after the entry is durable do we clear the draft content.
        let tombstone = Draft::cleared_at(next_timestamp(draft.updated_at));
        self.storage
            .save_draft(&uid, &key, &payload.book_id, &tombstone)?;
        Ok(json!({}))
    }

    fn sync(&self, payload: Value) -> Result<Value> {
        let _: EmptyPayload = parse_payload(payload)?;
        let _sync = self.sync_lock.lock().unwrap();
        let (uid, key) = self.require_unlocked()?;
        let session = self.current_session_with_refresh()?;
        if session.uid != uid {
            return Err(AppError::new(
                "auth_failed",
                "La sesión no coincide con la bóveda desbloqueada.",
            ));
        }
        let token = session.id_token;
        let firestore = self.firestore_client();

        // 1. Encrypted meta (book names + pause). Local read/compare/write is
        // done under `vault_lock` after the network response, so a concurrent
        // local pause/rename can never be overwritten by a stale snapshot.
        let meta_to_push = match firestore.get_document_payload(&uid, &token, "sealed_meta/main")? {
            Some(payload) => {
                let remote_meta: Meta =
                    decrypt_payload(&key, &crypto::meta_aad(&uid), &payload)?;
                let mut push = None;
                {
                    let _vault = self.lock_vault();
                    let current = self.load_meta(&uid, &key)?;
                    if remote_meta.updated_at > current.updated_at {
                        self.storage.save_meta(&uid, &key, &remote_meta)?;
                    } else if current.updated_at > remote_meta.updated_at {
                        push = Some(current);
                    }
                }
                push
            }
            None => {
                let _vault = self.lock_vault();
                Some(self.load_meta(&uid, &key)?)
            }
        };
        if meta_to_push.is_some() {
            // Push the freshest local snapshot we have at send time. If a
            // local mutation happens after this point, local data is preserved
            // and the next sync pushes the newer timestamp.
            let latest = {
                let _vault = self.lock_vault();
                self.load_meta(&uid, &key)?
            };
            let envelope = encrypt_payload(&key, &crypto::meta_aad(&uid), &latest)?;
            firestore.put_document_payload(&uid, &token, "sealed_meta/main", &envelope)?;
        }
        let local_meta = {
            let _vault = self.lock_vault();
            self.load_meta(&uid, &key)?
        };

        // 2. Immutable entries: pull missing remote entries locally, push local
        // entries with create-only writes (never overwrite remote entries).
        let books = local_meta.books.clone();
        let remote_docs =
            firestore.list_collection_payloads(&uid, &token, "encrypted_entries")?;
        let mut remote_entries: HashMap<String, Entry> = HashMap::new();
        for (doc_id, payload) in remote_docs {
            let (book_id, entry_id) = doc_id
                .split_once("__")
                .ok_or_else(invalid_remote_data)?;
            if !books.iter().any(|b| b.id == book_id) || entry_id.is_empty() {
                return Err(invalid_remote_data());
            }
            let entry: Entry =
                decrypt_payload(&key, &crypto::entry_aad(&uid, book_id, entry_id), &payload)?;
            if entry.id != entry_id || entry.book_id != book_id {
                return Err(invalid_remote_data());
            }
            remote_entries.insert(doc_id, entry);
        }

        let mut local_entries: HashMap<String, Entry> = HashMap::new();
        {
            let _vault = self.lock_vault();
            for book in &books {
                for entry in self.storage.list_entries(&uid, &key, &book.id)? {
                    local_entries.insert(format!("{}__{}", entry.book_id, entry.id), entry);
                }
            }
        }
        for (doc_id, entry) in &remote_entries {
            if !local_entries.contains_key(doc_id) {
                let _vault = self.lock_vault();
                if self.storage.save_entry_new(&uid, &key, entry)? {
                    local_entries.insert(doc_id.clone(), entry.clone());
                }
            }
        }
        for (doc_id, entry) in &local_entries {
            if !remote_entries.contains_key(doc_id) {
                let envelope = encrypt_payload(
                    &key,
                    &crypto::entry_aad(&uid, &entry.book_id, &entry.id),
                    entry,
                )?;
                let _ = firestore.create_document_payload(
                    &uid,
                    &token,
                    "encrypted_entries",
                    doc_id,
                    &envelope,
                )?;
            }
        }

        // 3. Encrypted drafts per book (cleared drafts are durable tombstones
        // with an updated_at so a seal propagates without resurrecting drafts).
        for book in &books {
            let draft_path = format!("encrypted_drafts/{}", book.id);
            let remote_payload =
                firestore.get_document_payload(&uid, &token, &draft_path)?;
            let remote_draft: Option<Draft> = match remote_payload {
                Some(payload) => Some(decrypt_payload(
                    &key,
                    &crypto::draft_aad(&uid, &book.id),
                    &payload,
                )?),
                None => None,
            };
            // Re-read the current local draft and decide under the same lock
            // that performs a remote pull, so a newer local stash/seal cannot
            // be overwritten after the network request returns.
            let local_to_push = {
                let _vault = self.lock_vault();
                let local_draft = self.storage.load_draft(&uid, &key, &book.id)?;
                match (local_draft, remote_draft) {
                    (Some(local), Some(remote)) => {
                        if remote.updated_at > local.updated_at {
                            self.storage
                                .save_draft(&uid, &key, &book.id, &remote)?;
                            None
                        } else if local.updated_at > remote.updated_at {
                            Some(local)
                        } else {
                            None
                        }
                    }
                    (Some(local), None) => Some(local),
                    (None, Some(remote)) => {
                        self.storage
                            .save_draft(&uid, &key, &book.id, &remote)?;
                        None
                    }
                    (None, None) => None,
                }
            };
            if let Some(local) = local_to_push {
                let envelope =
                    encrypt_payload(&key, &crypto::draft_aad(&uid, &book.id), &local)?;
                firestore.put_document_payload(&uid, &token, &draft_path, &envelope)?;
            }
        }

        Ok(json!({}))
    }
}

fn parse_payload<T: DeserializeOwned>(payload: Value) -> Result<T> {
    let normalized = if payload.is_null() {
        Value::Object(serde_json::Map::new())
    } else {
        payload
    };
    serde_json::from_value(normalized)
        .map_err(|_| AppError::new("invalid_payload", "Los datos de la acción no son válidos."))
}

fn ensure_book(meta: &Meta, book_id: &str) -> Result<()> {
    if meta.books.iter().any(|b| b.id == book_id) {
        Ok(())
    } else {
        Err(AppError::new("invalid_book", "El libro no es válido."))
    }
}

fn validate_fragment_id(fragment_id: &str) -> Result<()> {
    if fragment_id.trim().is_empty() || fragment_id.len() > 256 {
        return Err(AppError::new(
            "invalid_fragment",
            "El identificador del fragmento no es válido.",
        ));
    }
    Ok(())
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn next_timestamp(previous: u64) -> u64 {
    let now = now_millis();
    if now <= previous {
        previous.saturating_add(1)
    } else {
        now
    }
}

fn account_exists() -> AppError {
    AppError::new(
        "account_exists",
        "Esta cuenta ya tiene una clave de recuperación. No se reemplazó.",
    )
}

fn account_not_initialized() -> AppError {
    AppError::new(
        "account_not_initialized",
        "La cuenta todavía no tiene una clave de recuperación creada.",
    )
}

fn invalid_recovery_key() -> AppError {
    AppError::new(
        "invalid_recovery_key",
        "La clave de recuperación no es válida para esta cuenta.",
    )
}

fn invalid_remote_data() -> AppError {
    AppError::new(
        "invalid_remote_data",
        "Firestore devolvió datos cifrados inválidos o de otra cuenta.",
    )
}

fn encrypt_payload<T: serde::Serialize>(
    key: &VaultKey,
    aad: &str,
    value: &T,
) -> Result<String> {
    let plaintext = serde_json::to_vec(value)
        .map_err(|_| AppError::new("serialization_error", "No se pudo serializar el registro."))?;
    let envelope = key.encrypt(aad, &plaintext)?;
    serde_json::to_string(&envelope)
        .map_err(|_| AppError::new("serialization_error", "No se pudo serializar el registro."))
}

fn decrypt_payload<T: DeserializeOwned>(
    key: &VaultKey,
    aad: &str,
    payload: &str,
) -> Result<T> {
    let envelope: Envelope =
        serde_json::from_str(payload).map_err(|_| invalid_remote_data())?;
    let plaintext = key
        .decrypt(aad, &envelope)
        .map_err(|_| invalid_remote_data())?;
    serde_json::from_slice(&plaintext).map_err(|_| invalid_remote_data())
}
