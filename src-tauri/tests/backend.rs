use el_portico_lib::auth::FirebaseConfig;
use el_portico_lib::crypto::{
    derive_vault_key, draft_aad, entry_aad, generate_recovery_key, meta_aad, parse_recovery_key,
    Envelope, RECOVERY_KEY_PREFIX,
};
use el_portico_lib::error::{AppError, Result};
use el_portico_lib::model::{Entry, Meta};
use el_portico_lib::service::JournalService;
use el_portico_lib::storage::Storage;
use el_portico_lib::transport::{HttpResponse, HttpTransport, RequestBody};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

static DIR_COUNTER: AtomicUsize = AtomicUsize::new(0);

struct TestDir {
    path: PathBuf,
}

impl TestDir {
    fn new() -> Self {
        let n = DIR_COUNTER.fetch_add(1, Ordering::SeqCst);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "el-portico-test-{}-{}-{}",
            std::process::id(),
            n,
            nanos
        ));
        fs::create_dir_all(&path).expect("create test dir");
        Self { path }
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[derive(Clone, Debug)]
struct RecordedRequest {
    method: String,
    url: String,
    bearer: Option<String>,
    body: Option<RequestBody>,
}

type Handler = dyn Fn(&str, &str, Option<&str>, Option<&RequestBody>) -> Result<HttpResponse>
    + Send
    + Sync;

struct FakeTransport {
    requests: Mutex<Vec<RecordedRequest>>,
    handler: Arc<Handler>,
}

impl FakeTransport {
    fn new(
        handler: impl Fn(&str, &str, Option<&str>, Option<&RequestBody>) -> Result<HttpResponse>
            + Send
            + Sync
            + 'static,
    ) -> Self {
        Self {
            requests: Mutex::new(Vec::new()),
            handler: Arc::new(handler),
        }
    }

    fn requests(&self) -> Vec<RecordedRequest> {
        self.requests.lock().unwrap().clone()
    }
}

impl HttpTransport for FakeTransport {
    fn request(
        &self,
        method: &str,
        url: &str,
        bearer: Option<&str>,
        body: Option<RequestBody>,
    ) -> Result<HttpResponse> {
        self.requests.lock().unwrap().push(RecordedRequest {
            method: method.to_string(),
            url: url.to_string(),
            bearer: bearer.map(str::to_string),
            body: body.clone(),
        });
        (self.handler)(method, url, bearer, body.as_ref())
    }
}

#[derive(Clone)]
struct FakeUser {
    uid: String,
    email: String,
    password: String,
    id_token: String,
    refresh_token: String,
}

struct FakeBackend {
    users: Vec<FakeUser>,
    docs: HashMap<String, String>,
    next_uid: usize,
    offline: bool,
    firestore_offline: bool,
    expires_in: String,
}

impl FakeBackend {
    fn new() -> Self {
        Self {
            users: Vec::new(),
            docs: HashMap::new(),
            next_uid: 1,
            offline: false,
            firestore_offline: false,
            expires_in: "3600".to_string(),
        }
    }

    fn uid_for_email(&self, email: &str) -> Option<&str> {
        self.users
            .iter()
            .find(|u| u.email == email)
            .map(|u| u.uid.as_str())
    }

    fn handle(
        &mut self,
        method: &str,
        url: &str,
        bearer: Option<&str>,
        body: Option<&RequestBody>,
    ) -> Result<HttpResponse> {
        if self.offline {
            return Err(network_error());
        }
        if url.contains("/accounts:signUp?") {
            let value = json_body(body).ok_or_else(|| bad_request())?;
            let email = value["email"].as_str().unwrap_or("").to_string();
            let password = value["password"].as_str().unwrap_or("").to_string();
            if self.users.iter().any(|u| u.email == email) {
                return Ok(resp(400, json!({"error": {"message": "EMAIL_EXISTS"}})));
            }
            let n = self.next_uid;
            self.next_uid += 1;
            let uid = format!("uid-{n}");
            let user = FakeUser {
                uid: uid.clone(),
                email: email.clone(),
                password,
                id_token: format!("id-{uid}"),
                refresh_token: format!("refresh-{uid}"),
            };
            let response = json!({
                "idToken": user.id_token,
                "refreshToken": user.refresh_token,
                "localId": user.uid,
                "email": user.email,
                "expiresIn": self.expires_in.clone()
            });
            self.users.push(user);
            return Ok(resp(200, response));
        }
        if url.contains("/accounts:signInWithPassword?") {
            let value = json_body(body).ok_or_else(|| bad_request())?;
            let email = value["email"].as_str().unwrap_or("");
            let password = value["password"].as_str().unwrap_or("");
            let Some(user) = self
                .users
                .iter()
                .find(|u| u.email == email && u.password == password)
            else {
                return Ok(resp(
                    400,
                    json!({"error": {"message": "INVALID_LOGIN_CREDENTIALS"}}),
                ));
            };
            return Ok(resp(
                200,
                json!({
                    "idToken": user.id_token,
                    "refreshToken": user.refresh_token,
                    "localId": user.uid,
                    "email": user.email,
                    "expiresIn": self.expires_in.clone()
                }),
            ));
        }
        if url.starts_with("http://mock/token") {
            let refresh = match body {
                Some(RequestBody::Form(pairs)) => pairs
                    .iter()
                    .find(|(k, _)| k == "refresh_token")
                    .map(|(_, v)| v.clone())
                    .unwrap_or_default(),
                _ => return Ok(resp(400, json!({"error": {"message": "INVALID"}}))),
            };
            let Some(user) = self
                .users
                .iter()
                .find(|u| u.refresh_token == refresh)
                .cloned()
            else {
                return Ok(resp(
                    400,
                    json!({"error": {"message": "INVALID_REFRESH_TOKEN"}}),
                ));
            };
            return Ok(resp(
                200,
                json!({
                    "id_token": user.id_token,
                    "refresh_token": user.refresh_token,
                    "user_id": user.uid,
                    "expires_in": self.expires_in.clone()
                }),
            ));
        }
        if url.contains("/documents") {
            if self.firestore_offline {
                return Err(network_error());
            }
            return self.handle_firestore(method, url, bearer, body);
        }
        Ok(resp(404, json!({"error": {"message": "NOT_FOUND"}})))
    }

    fn handle_firestore(
        &mut self,
        method: &str,
        url: &str,
        bearer: Option<&str>,
        body: Option<&RequestBody>,
    ) -> Result<HttpResponse> {
        let Some(token) = bearer else {
            return Ok(resp(401, json!({"error": {"status": "UNAUTHENTICATED"}})));
        };
        let Some(uid) = self
            .users
            .iter()
            .find(|u| u.id_token == token)
            .map(|u| u.uid.clone())
        else {
            return Ok(resp(401, json!({"error": {"status": "UNAUTHENTICATED"}})));
        };
        let raw_after = url
            .split("/documents")
            .nth(1)
            .ok_or_else(|| bad_request())?;
        let raw_after = raw_after.strip_prefix('/').unwrap_or(raw_after);
        let (path, query) = raw_after.split_once('?').unwrap_or((raw_after, ""));
        let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        if segments.first() != Some(&"users") {
            return Ok(resp(404, json!({"error": {"status": "NOT_FOUND"}})));
        }
        if segments.len() == 1 && method == "POST" {
            let doc_id = query_param(query, "documentId").unwrap_or_default();
            if doc_id != uid {
                return Ok(resp(403, json!({"error": {"status": "PERMISSION_DENIED"}})));
            }
            let value = json_body(body).ok_or_else(|| bad_request())?;
            if value["fields"]["schema"]["integerValue"].as_str() != Some("1") {
                return Ok(resp(400, json!({"error": {"status": "INVALID_ARGUMENT"}})));
            }
            let key = format!("users/{uid}");
            if self.docs.contains_key(&key) {
                return Ok(resp(409, json!({"error": {"status": "ALREADY_EXISTS"}})));
            }
            self.docs.insert(key, "PROFILE".to_string());
            return Ok(resp(200, profile_doc(&uid)));
        }
        if segments.len() < 2 || segments[1] != uid {
            return Ok(resp(403, json!({"error": {"status": "PERMISSION_DENIED"}})));
        }
        let rest = &segments[2..];
        if rest.is_empty() {
            let key = format!("users/{uid}");
            if self.docs.contains_key(&key) {
                return Ok(resp(200, profile_doc(&uid)));
            }
            return Ok(resp(404, json!({"error": {"status": "NOT_FOUND"}})));
        }
        let doc_path = segments.join("/");
        if rest.len() == 1 {
            let collection_prefix = format!("{doc_path}/");
            if method == "GET" {
                let mut keys: Vec<&String> = self
                    .docs
                    .keys()
                    .filter(|k| k.starts_with(&collection_prefix))
                    .collect();
                keys.sort();
                let documents: Vec<Value> = keys
                    .into_iter()
                    .filter_map(|key| {
                        let payload = self.docs.get(key)?;
                        if payload == "PROFILE" {
                            return None;
                        }
                        Some(payload_doc(&format!("projects/demo-el-portico/databases/(default)/documents/{key}"), payload))
                    })
                    .collect();
                return Ok(resp(200, json!({"documents": documents})));
            }
            if method == "POST" {
                let doc_id = query_param(query, "documentId").unwrap_or_default();
                let payload = body_payload(body).ok_or_else(|| bad_request())?;
                let key = format!("{collection_prefix}{doc_id}");
                if self.docs.contains_key(&key) {
                    return Ok(resp(409, json!({"error": {"status": "ALREADY_EXISTS"}})));
                }
                self.docs.insert(key.clone(), payload.clone());
                return Ok(resp(200, payload_doc(&key, &payload)));
            }
        }
        if rest.len() == 2 {
            let key = doc_path.clone();
            match method {
                "GET" => {
                    if let Some(payload) = self.docs.get(&key) {
                        if payload == "PROFILE" {
                            return Ok(resp(200, profile_doc(&uid)));
                        }
                        return Ok(resp(200, payload_doc(&key, payload)));
                    }
                    return Ok(resp(404, json!({"error": {"status": "NOT_FOUND"}})));
                }
                "PATCH" => {
                    let payload = body_payload(body).ok_or_else(|| bad_request())?;
                    self.docs.insert(key.clone(), payload.clone());
                    return Ok(resp(200, payload_doc(&key, &payload)));
                }
                _ => {}
            }
        }
        Ok(resp(404, json!({"error": {"status": "NOT_FOUND"}})))
    }
}

fn json_body(body: Option<&RequestBody>) -> Option<&Value> {
    match body {
        Some(RequestBody::Json(value)) => Some(value),
        _ => None,
    }
}

fn body_payload(body: Option<&RequestBody>) -> Option<String> {
    json_body(body)?
        .get("fields")?
        .get("payload")?
        .get("stringValue")?
        .as_str()
        .map(str::to_string)
}

fn query_param(query: &str, name: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        if k == name {
            Some(v.replace("%2D", "-").replace("%5F", "_"))
        } else {
            None
        }
    })
}

fn payload_doc(name: &str, payload: &str) -> Value {
    json!({
        "name": name,
        "fields": { "payload": { "stringValue": payload } }
    })
}

fn profile_doc(uid: &str) -> Value {
    json!({
        "name": format!("projects/demo-el-portico/databases/(default)/documents/users/{uid}"),
        "fields": { "schema": { "integerValue": "1" } }
    })
}

fn resp(status: u16, body: Value) -> HttpResponse {
    HttpResponse { status, body }
}

fn network_error() -> AppError {
    AppError::new("network_error", "offline in test")
}

fn bad_request() -> AppError {
    AppError::new("firestore_error", "bad mock request")
}

#[test]
fn firebase_defaults_and_isolated_overrides_resolve_without_network() {
    use el_portico_lib::auth::{DEFAULT_FIREBASE_API_KEY, DEFAULT_FIREBASE_PROJECT_ID};

    let defaults = FirebaseConfig::from_lookup(|_| None);
    assert_eq!(defaults.project_id, DEFAULT_FIREBASE_PROJECT_ID);
    assert_eq!(defaults.project_id, "el-portico-e82a0");
    assert_eq!(defaults.api_key, DEFAULT_FIREBASE_API_KEY);
    assert_eq!(defaults.api_key, "AIzaSyDqrR3nEThWUfLL742KjVL-UxFxQ92UCr8");
    assert_eq!(defaults.auth_base, "https://identitytoolkit.googleapis.com/v1");
    assert_eq!(defaults.token_url, "https://securetoken.googleapis.com/v1/token");
    assert_eq!(defaults.firestore_base, "https://firestore.googleapis.com/v1");
    assert!(defaults.is_configured());

    let emulator_values = |key: &str| match key {
        "EL_PORTICO_FIREBASE_API_KEY" => Some("test-key".to_string()),
        "EL_PORTICO_FIREBASE_PROJECT_ID" => Some("demo-el-portico".to_string()),
        "EL_PORTICO_FIREBASE_AUTH_EMULATOR_HOST" => Some("127.0.0.1:9099".to_string()),
        "EL_PORTICO_FIRESTORE_EMULATOR_HOST" => Some("127.0.0.1:8080".to_string()),
        _ => None,
    };
    let emulator = FirebaseConfig::from_lookup(emulator_values);
    assert_eq!(emulator.api_key, "test-key");
    assert_eq!(emulator.project_id, "demo-el-portico");
    assert_eq!(
        emulator.auth_base,
        "http://127.0.0.1:9099/identitytoolkit.googleapis.com/v1"
    );
    assert_eq!(
        emulator.token_url,
        "http://127.0.0.1:9099/securetoken.googleapis.com/v1/token"
    );
    assert_eq!(emulator.firestore_base, "http://127.0.0.1:8080/v1");

    let explicit_values = |key: &str| match key {
        "EL_PORTICO_FIREBASE_AUTH_BASE_URL" => Some("http://127.0.0.1:9999/v1/".to_string()),
        "EL_PORTICO_FIREBASE_TOKEN_URL" => Some("http://127.0.0.1:9999/token/".to_string()),
        "EL_PORTICO_FIRESTORE_BASE_URL" => Some("http://127.0.0.1:9998/v1/".to_string()),
        _ => None,
    };
    let explicit = FirebaseConfig::from_lookup(explicit_values);
    assert_eq!(explicit.project_id, DEFAULT_FIREBASE_PROJECT_ID);
    assert_eq!(explicit.auth_base, "http://127.0.0.1:9999/v1");
    assert_eq!(explicit.token_url, "http://127.0.0.1:9999/token");
    assert_eq!(explicit.firestore_base, "http://127.0.0.1:9998/v1");
}

/// Wraps a transport and pauses the first request whose URL contains `pattern`.
/// Lets tests deterministically interleave a local mutation with a sync or
/// token-refresh network call.
struct GateTransport {
    inner: Arc<FakeTransport>,
    pattern: String,
    hit_tx: mpsc::Sender<()>,
    release_rx: Mutex<mpsc::Receiver<()>>,
    fired: AtomicBool,
}

impl HttpTransport for GateTransport {
    fn request(
        &self,
        method: &str,
        url: &str,
        bearer: Option<&str>,
        body: Option<RequestBody>,
    ) -> Result<HttpResponse> {
        if url.contains(&self.pattern) && !self.fired.swap(true, Ordering::SeqCst) {
            let _ = self.hit_tx.send(());
            let _ = self.release_rx.lock().unwrap().recv();
        }
        self.inner.request(method, url, bearer, body)
    }
}

fn gated_service(
    dir: &TestDir,
    backend: Arc<Mutex<FakeBackend>>,
    pattern: &str,
) -> (Arc<JournalService>, mpsc::Receiver<()>, mpsc::Sender<()>) {
    let inner = backend_transport(backend);
    let (hit_tx, hit_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let gate = Arc::new(GateTransport {
        inner,
        pattern: pattern.to_string(),
        hit_tx,
        release_rx: Mutex::new(release_rx),
        fired: AtomicBool::new(false),
    });
    let transport: Arc<dyn HttpTransport> = gate;
    let service = Arc::new(JournalService::new(
        Storage::new(dir.path.join("accounts")),
        transport,
        config(),
    ));
    (service, hit_rx, release_tx)
}

fn config() -> FirebaseConfig {
    FirebaseConfig::new(
        "test-key",
        "demo-el-portico",
        "http://mock/v1",
        "http://mock/token",
        "http://mock/v1",
    )
}

fn make_service(
    dir: &TestDir,
    transport: Arc<FakeTransport>,
) -> JournalService {
    let transport: Arc<dyn HttpTransport> = transport;
    JournalService::new(
        Storage::new(dir.path.join("accounts")),
        transport,
        config(),
    )
}

fn backend_transport(backend: Arc<Mutex<FakeBackend>>) -> Arc<FakeTransport> {
    Arc::new(FakeTransport::new(move |method, url, bearer, body| {
        backend.lock().unwrap().handle(method, url, bearer, body)
    }))
}

fn ok(svc: &JournalService, action: &str, payload: Value) -> Value {
    match svc.handle(action, payload) {
        Ok(value) => value,
        Err(err) => panic!("{action} failed unexpectedly: {err}"),
    }
}

fn err_code(svc: &JournalService, action: &str, payload: Value) -> String {
    match svc.handle(action, payload) {
        Ok(value) => panic!("{action} unexpectedly succeeded: {value}"),
        Err(err) => err.code,
    }
}

fn setup_account(svc: &JournalService, email: &str, password: &str) -> String {
    ok(svc, "sign_up", json!({"email": email, "password": password}));
    let value = ok(svc, "create_key", json!({}));
    value["recoveryKey"]
        .as_str()
        .expect("recoveryKey string")
        .to_string()
}

fn unlock_existing(svc: &JournalService, email: &str, password: &str, key: &str) {
    ok(svc, "sign_in", json!({"email": email, "password": password}));
    ok(svc, "unlock", json!({"recoveryKey": key}));
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    if !dir.exists() {
        return;
    }
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            collect_files(&entry.path(), out);
        } else {
            out.push(entry.path());
        }
    }
}

// ---------------------------------------------------------------------------
// S2: adjustable pause, durable hidden draft, per-book draft survives restart
// ---------------------------------------------------------------------------

#[test]
fn state_before_sign_in_and_auth_errors() {
    let dir = TestDir::new();
    let backend = Arc::new(Mutex::new(FakeBackend::new()));
    let transport = backend_transport(backend);
    let svc = make_service(&dir, transport);
    let state = ok(&svc, "state", json!({}));
    assert_eq!(state["signedIn"], false);
    assert_eq!(state["unlocked"], false);
    assert_eq!(state["pauseSeconds"], 30);
    assert_eq!(state["books"], json!([]));
    assert_eq!(
        err_code(&svc, "create_key", json!({})),
        "not_signed_in"
    );

    ok(&svc, "sign_up", json!({"email": "a@example.com", "password": "secret1"}));
    let state = ok(&svc, "state", json!({}));
    assert_eq!(state["signedIn"], true);
    assert_eq!(state["unlocked"], false);
    assert_eq!(state["email"], "a@example.com");
    assert_eq!(state["pauseSeconds"], 30);
    assert_eq!(state["books"], json!([]));

    assert_eq!(
        err_code(&svc, "sign_up", json!({"email": "a@example.com", "password": "secret1"})),
        "auth_email_exists"
    );
    assert_eq!(
        err_code(&svc, "sign_in", json!({"email": "a@example.com", "password": "wrong"})),
        "auth_invalid_credentials"
    );
    assert_eq!(err_code(&svc, "unknown_action", json!({})), "unknown_action");
}

#[test]
fn firebase_config_missing_is_explicit() {
    let dir = TestDir::new();
    let backend = Arc::new(Mutex::new(FakeBackend::new()));
    let transport: Arc<dyn HttpTransport> = backend_transport(backend);
    let svc = JournalService::new(
        Storage::new(dir.path.join("accounts")),
        transport,
        FirebaseConfig::new("", "", "http://mock/v1", "http://mock/token", "http://mock/v1"),
    );
    assert_eq!(
        err_code(&svc, "sign_in", json!({"email": "a@example.com", "password": "x"})),
        "firebase_not_configured"
    );
}

#[test]
fn pause_is_adjustable_to_30_and_persists() {
    let dir = TestDir::new();
    let backend = Arc::new(Mutex::new(FakeBackend::new()));
    let transport = backend_transport(backend.clone());
    let svc = make_service(&dir, transport.clone());
    let key = setup_account(&svc, "pause@example.com", "secret1");

    assert_eq!(err_code(&svc, "set_pause", json!({"seconds": 0})), "invalid_pause");
    assert_eq!(err_code(&svc, "set_pause", json!({"seconds": 31})), "invalid_pause");
    let state = ok(&svc, "state", json!({}));
    assert_eq!(state["pauseSeconds"], 30);

    ok(&svc, "set_pause", json!({"seconds": 30}));
    ok(&svc, "set_pause", json!({"seconds": 12}));
    let state = ok(&svc, "state", json!({}));
    assert_eq!(state["pauseSeconds"], 12);
    ok(&svc, "sync", json!({}));

    let dir2 = TestDir::new();
    let transport2 = backend_transport(backend.clone());
    let svc2 = make_service(&dir2, transport2);
    // Same recovery key on a new device: local meta is absent, meta is pulled
    // from Firestore and verified with the user recovery key.
    ok(&svc2, "sign_in", json!({"email": "pause@example.com", "password": "secret1"}));
    ok(&svc2, "unlock", json!({"recoveryKey": key}));
    assert_eq!(ok(&svc2, "state", json!({}))["pauseSeconds"], 12);

    // Same local storage restart keeps pause.
    let transport3 = backend_transport(backend);
    let svc3 = make_service(&dir, transport3);
    unlock_existing(&svc3, "pause@example.com", "secret1", &key);
    assert_eq!(ok(&svc3, "state", json!({}))["pauseSeconds"], 12);

    // Silence unused transport warning.
    assert!(!transport.requests().is_empty());
}

#[test]
fn stash_is_durable_idempotent_and_survives_restart() {
    let dir = TestDir::new();
    let backend = Arc::new(Mutex::new(FakeBackend::new()));
    let transport = backend_transport(backend.clone());
    let svc = make_service(&dir, transport);
    let key = setup_account(&svc, "draft@example.com", "secret1");

    assert_eq!(
        err_code(
            &svc,
            "stash",
            json!({"bookId": "sombra", "fragmentId": "f0", "outside": "  ", "inside": ""})
        ),
        "empty_fragment"
    );
    assert_eq!(ok(&svc, "has_draft", json!({"bookId": "sombra"}))["hasDraft"], false);

    ok(
        &svc,
        "stash",
        json!({"bookId": "sombra", "fragmentId": "f1", "outside": "Primero", "inside": ""}),
    );
    // Retry with same fragment id must not duplicate.
    ok(
        &svc,
        "stash",
        json!({"bookId": "sombra", "fragmentId": "f1", "outside": "Primero", "inside": ""}),
    );
    assert_eq!(ok(&svc, "has_draft", json!({"bookId": "sombra"}))["hasDraft"], true);
    assert_eq!(ok(&svc, "has_draft", json!({"bookId": "virtud"}))["hasDraft"], false);

    // Draft content must not be plaintext on disk.
    let mut files = Vec::new();
    collect_files(&dir.path, &mut files);
    let mut found_draft = false;
    for file in &files {
        let bytes = fs::read(file).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains("Primero"), "plaintext leaked in {:?}", file);
        if file.to_string_lossy().ends_with("drafts/sombra.enc") {
            found_draft = true;
        }
    }
    assert!(found_draft, "draft file missing");

    // Save succeeded before restart: a fresh service on the same data dir must
    // still have the draft (and not require network for local operations).
    backend.lock().unwrap().firestore_offline = true;
    let transport2 = backend_transport(backend.clone());
    let svc2 = make_service(&dir, transport2);
    unlock_existing(&svc2, "draft@example.com", "secret1", &key);
    assert_eq!(ok(&svc2, "has_draft", json!({"bookId": "sombra"}))["hasDraft"], true);

    ok(
        &svc2,
        "seal_now",
        json!({"bookId": "sombra", "fragmentId": "f2", "outside": "Segundo", "inside": "Dentro"}),
    );
    assert_eq!(ok(&svc2, "has_draft", json!({"bookId": "sombra"}))["hasDraft"], false);
    let entries = ok(&svc2, "list_entries", json!({"bookId": "sombra"}));
    let list = entries["entries"].as_array().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["outside"], "Primero\n\nSegundo");
    assert_eq!(list[0]["inside"], "Dentro");
}

#[test]
fn rename_book_edits_names_and_persists() {
    let dir = TestDir::new();
    let backend = Arc::new(Mutex::new(FakeBackend::new()));
    let transport = backend_transport(backend.clone());
    let svc = make_service(&dir, transport);
    let key = setup_account(&svc, "books@example.com", "secret1");

    let state = ok(&svc, "state", json!({}));
    assert_eq!(
        state["books"],
        json!([
            {"id": "sombra", "name": "Mi Sombra"},
            {"id": "virtud", "name": "Mi Virtud"},
            {"id": "superyo", "name": "Mi Super Yo"}
        ])
    );
    ok(&svc, "rename_book", json!({"bookId": "sombra", "name": "  Mi otra sombra  "}));
    assert_eq!(
        err_code(&svc, "rename_book", json!({"bookId": "sombra", "name": "   "})),
        "invalid_book_name"
    );
    let too_long = "x".repeat(61);
    assert_eq!(
        err_code(&svc, "rename_book", json!({"bookId": "sombra", "name": too_long})),
        "invalid_book_name"
    );
    assert_eq!(
        err_code(&svc, "rename_book", json!({"bookId": "nope", "name": "Nada"})),
        "invalid_book"
    );

    let state = ok(&svc, "state", json!({}));
    assert_eq!(state["books"][0]["name"], "Mi otra sombra");

    let transport2 = backend_transport(backend);
    let svc2 = make_service(&dir, transport2);
    unlock_existing(&svc2, "books@example.com", "secret1", &key);
    assert_eq!(ok(&svc2, "state", json!({}))["books"][0]["name"], "Mi otra sombra");
}

#[test]
fn locked_service_rejects_vault_actions() {
    let dir = TestDir::new();
    let backend = Arc::new(Mutex::new(FakeBackend::new()));
    let transport = backend_transport(backend);
    let svc = make_service(&dir, transport);
    let _key = setup_account(&svc, "locked@example.com", "secret1");
    ok(&svc, "sign_out", json!({}));
    assert_eq!(err_code(&svc, "list_entries", json!({"bookId": "sombra"})), "not_signed_in");
    ok(&svc, "sign_in", json!({"email": "locked@example.com", "password": "secret1"}));
    for (action, payload) in [
        ("stash", json!({"bookId": "sombra", "fragmentId": "f1", "outside": "x", "inside": ""})),
        ("has_draft", json!({"bookId": "sombra"})),
        ("seal_now", json!({"bookId": "sombra", "fragmentId": "f1", "outside": "x", "inside": ""})),
        ("list_entries", json!({"bookId": "sombra"})),
        ("set_pause", json!({"seconds": 10})),
        ("rename_book", json!({"bookId": "sombra", "name": "X"})),
        ("sync", json!({})),
    ] {
        assert_eq!(err_code(&svc, action, payload), "locked", "action {action}");
    }
    assert_eq!(
        err_code(&svc, "unlock", json!({"recoveryKey": "bad"})),
        "invalid_recovery_key"
    );
}

// ---------------------------------------------------------------------------
// S3: manual seal is atomic (+durable), idempotent, clears draft, read-only
// ---------------------------------------------------------------------------

#[test]
fn seal_is_idempotent_clears_draft_and_entries_are_immutable() {
    let dir = TestDir::new();
    let backend = Arc::new(Mutex::new(FakeBackend::new()));
    let transport = backend_transport(backend);
    let svc = make_service(&dir, transport);
    let key = setup_account(&svc, "seal@example.com", "secret1");

    assert_eq!(
        err_code(
            &svc,
            "seal_now",
            json!({"bookId": "virtud", "fragmentId": "empty", "outside": "", "inside": ""})
        ),
        "empty_entry"
    );
    assert_eq!(ok(&svc, "list_entries", json!({"bookId": "virtud"}))["entries"], json!([]));

    ok(
        &svc,
        "stash",
        json!({"bookId": "sombra", "fragmentId": "f1", "outside": "A", "inside": "A-in"}),
    );
    ok(
        &svc,
        "seal_now",
        json!({"bookId": "sombra", "fragmentId": "f2", "outside": "B", "inside": ""}),
    );
    let entries1 = ok(&svc, "list_entries", json!({"bookId": "sombra"}));
    let list1 = entries1["entries"].as_array().unwrap();
    assert_eq!(list1.len(), 1);
    assert_eq!(list1[0]["outside"], "A\n\nB");
    assert_eq!(list1[0]["inside"], "A-in");
    let entry_id = list1[0]["id"].as_str().unwrap().to_string();
    let created_at = list1[0]["createdAt"].as_str().unwrap();
    assert!(created_at.ends_with('Z') && created_at.contains('T'), "{created_at}");
    assert_eq!(created_at.len(), 24);
    assert_eq!(ok(&svc, "has_draft", json!({"bookId": "sombra"}))["hasDraft"], false);

    // Repeating the same seal request is a no-op, not a second entry.
    ok(
        &svc,
        "seal_now",
        json!({"bookId": "sombra", "fragmentId": "f2", "outside": "B", "inside": ""}),
    );
    assert_eq!(
        ok(&svc, "list_entries", json!({"bookId": "sombra"}))["entries"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // Placeholder field matches the visual source for an empty half.
    ok(
        &svc,
        "seal_now",
        json!({"bookId": "virtud", "fragmentId": "v1", "outside": "Solo fuera", "inside": ""}),
    );
    let virtud = ok(&svc, "list_entries", json!({"bookId": "virtud"}));
    assert_eq!(virtud["entries"][0]["inside"], "Sin anotar.");

    // There is no mutation/delete action for entries.
    assert_eq!(
        err_code(&svc, "update_entry", json!({"bookId": "sombra", "entryId": entry_id})),
        "unknown_action"
    );
    assert_eq!(
        err_code(&svc, "delete_entry", json!({"bookId": "sombra", "entryId": entry_id})),
        "unknown_action"
    );

    // Storage-level immutability: re-saving the same entry id never replaces bytes.
    let recovery_bytes = parse_recovery_key(&key).unwrap();
    let vault_key = derive_vault_key(&recovery_bytes, "uid-1").unwrap();
    let probe_dir = TestDir::new();
    let storage = Storage::new(probe_dir.path.join("accounts"));
    let probe_id = "probe-entry-1";
    let entry = Entry {
        id: probe_id.into(),
        book_id: "sombra".into(),
        created_at: 1,
        seal_fragment_id: "f-probe".into(),
        outside: "ORIGINAL".into(),
        inside: "X".into(),
    };
    assert_eq!(storage.save_entry_new("uid-1", &vault_key, &entry).unwrap(), true);
    let mut tampered = entry.clone();
    tampered.outside = "TAMPERED".into();
    assert_eq!(storage.save_entry_new("uid-1", &vault_key, &tampered).unwrap(), false);
    let loaded = storage
        .load_entry("uid-1", &vault_key, "sombra", probe_id)
        .unwrap()
        .unwrap();
    assert_eq!(loaded.outside, "ORIGINAL");

    // Service listing after storage probe still works (probe id is separate).
    let list_after = ok(&svc, "list_entries", json!({"bookId": "sombra"}));
    assert_eq!(list_after["entries"].as_array().unwrap().len(), 1);
}

#[test]
fn entries_are_chronological_and_account_isolated() {
    let dir = TestDir::new();
    let backend = Arc::new(Mutex::new(FakeBackend::new()));
    let transport = backend_transport(backend);
    let svc = make_service(&dir, transport);
    let key_a = setup_account(&svc, "a@example.com", "secret1");

    ok(
        &svc,
        "seal_now",
        json!({"bookId": "sombra", "fragmentId": "a1", "outside": "primera", "inside": "i1"}),
    );
    std::thread::sleep(std::time::Duration::from_millis(3));
    ok(
        &svc,
        "seal_now",
        json!({"bookId": "sombra", "fragmentId": "a2", "outside": "segunda", "inside": "i2"}),
    );
    let entries = ok(&svc, "list_entries", json!({"bookId": "sombra"}));
    let list = entries["entries"].as_array().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0]["outside"], "primera");
    assert_eq!(list[1]["outside"], "segunda");
    assert!(
        list[0]["createdAt"].as_str().unwrap() <= list[1]["createdAt"].as_str().unwrap()
    );

    ok(&svc, "sign_out", json!({}));
    ok(&svc, "sign_up", json!({"email": "b@example.com", "password": "secret2"}));
    let key_b = ok(&svc, "create_key", json!({}))["recoveryKey"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(key_a, key_b);
    assert_eq!(ok(&svc, "list_entries", json!({"bookId": "sombra"}))["entries"], json!([]));
    assert_eq!(ok(&svc, "has_draft", json!({"bookId": "sombra"}))["hasDraft"], false);

    ok(&svc, "sign_out", json!({}));
    ok(&svc, "sign_in", json!({"email": "a@example.com", "password": "secret1"}));
    assert_eq!(err_code(&svc, "unlock", json!({"recoveryKey": key_b})), "invalid_recovery_key");
    ok(&svc, "unlock", json!({"recoveryKey": key_a}));
    assert_eq!(
        ok(&svc, "list_entries", json!({"bookId": "sombra"}))["entries"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

// ---------------------------------------------------------------------------
// S4: client-side encryption, recovery key absent from cloud, sync + isolation
// ---------------------------------------------------------------------------

#[test]
fn create_key_never_replaces_existing_key_and_stays_out_of_cloud() {
    let dir = TestDir::new();
    let backend = Arc::new(Mutex::new(FakeBackend::new()));
    let transport = backend_transport(backend.clone());
    let svc = make_service(&dir, transport.clone());
    let key = setup_account(&svc, "key@example.com", "secret1");
    assert!(key.starts_with(RECOVERY_KEY_PREFIX));

    assert_eq!(err_code(&svc, "create_key", json!({})), "account_exists");

    // Cloud profile contains only schema metadata, never the recovery key.
    let docs = backend.lock().unwrap().docs.clone();
    let profile_key = docs
        .keys()
        .find(|k| k.matches('/').count() == 1)
        .cloned()
        .expect("profile doc");
    assert_eq!(docs.get(&profile_key).unwrap(), "PROFILE");
    for (name, value) in &docs {
        assert!(!value.contains(&key), "recovery key leaked in {name}");
        assert!(!value.contains("epk1_"), "recovery key prefix leaked in {name}");
    }
    for request in transport.requests() {
        if request.url.contains("/documents") {
            let serialized = format!("{:?}", request.body);
            assert!(!serialized.contains(&key));
            assert!(!serialized.contains("secret1"));
        }
    }

    // A fresh device with no local files is blocked from creating another key
    // because the remote profile already exists.
    let dir2 = TestDir::new();
    let transport2 = backend_transport(backend.clone());
    let svc2 = make_service(&dir2, transport2);
    ok(&svc2, "sign_in", json!({"email": "key@example.com", "password": "secret1"}));
    assert_eq!(err_code(&svc2, "create_key", json!({})), "account_exists");
    // The original recovery key still unlocks and pulls the remote meta.
    ok(&svc2, "unlock", json!({"recoveryKey": key}));
    assert_eq!(ok(&svc2, "state", json!({}))["unlocked"], true);
    assert_eq!(ok(&svc2, "state", json!({}))["books"].as_array().unwrap().len(), 3);
    // Wrong recovery key is rejected without touching local/remote data.
    let dir3 = TestDir::new();
    let transport3 = backend_transport(backend);
    let svc3 = make_service(&dir3, transport3);
    ok(&svc3, "sign_in", json!({"email": "key@example.com", "password": "secret1"}));
    let wrong = generate_recovery_key().unwrap();
    assert_eq!(err_code(&svc3, "unlock", json!({"recoveryKey": wrong})), "invalid_recovery_key");
    assert_eq!(ok(&svc3, "state", json!({}))["unlocked"], false);
}

#[test]
fn unlock_local_data_works_without_firestore_access() {
    let dir = TestDir::new();
    let backend = Arc::new(Mutex::new(FakeBackend::new()));
    let transport = backend_transport(backend.clone());
    let svc = make_service(&dir, transport);
    let key = setup_account(&svc, "offline@example.com", "secret1");
    ok(&svc, "stash", json!({"bookId": "sombra", "fragmentId": "f1", "outside": "local", "inside": ""}));

    // Fresh service with same local dir: auth works (needed for sign-in) but
    // Firestore is unavailable; local unlock and local writes still work.
    backend.lock().unwrap().firestore_offline = true;
    let transport2 = backend_transport(backend.clone());
    let svc2 = make_service(&dir, transport2);
    unlock_existing(&svc2, "offline@example.com", "secret1", &key);
    assert_eq!(ok(&svc2, "has_draft", json!({"bookId": "sombra"}))["hasDraft"], true);
    ok(&svc2, "stash", json!({"bookId": "sombra", "fragmentId": "f2", "outside": "más", "inside": ""}));
    assert_eq!(err_code(&svc2, "sync", json!({})), "network_error");
    assert_eq!(ok(&svc2, "has_draft", json!({"bookId": "sombra"}))["hasDraft"], true);
    // Local seal still works offline.
    ok(&svc2, "seal_now", json!({"bookId": "sombra", "fragmentId": "f3", "outside": "fin", "inside": ""}));
    assert_eq!(
        ok(&svc2, "list_entries", json!({"bookId": "sombra"}))["entries"][0]["outside"],
        "local\n\nmás\n\nfin"
    );
}

#[test]
fn sync_encrypts_everything_and_new_device_recovers_draft_and_entries() {
    let dir_a = TestDir::new();
    let backend = Arc::new(Mutex::new(FakeBackend::new()));
    let transport_a = backend_transport(backend.clone());
    let svc_a = make_service(&dir_a, transport_a.clone());
    let key = setup_account(&svc_a, "sync@example.com", "secret1");
    ok(&svc_a, "set_pause", json!({"seconds": 18}));
    ok(&svc_a, "rename_book", json!({"bookId": "virtud", "name": "Mi Virtud nueva"}));
    ok(
        &svc_a,
        "seal_now",
        json!({"bookId": "sombra", "fragmentId": "s1", "outside": "secreto fuera", "inside": "secreto dentro"}),
    );
    ok(
        &svc_a,
        "stash",
        json!({"bookId": "virtud", "fragmentId": "d1", "outside": "borrador remoto", "inside": ""}),
    );
    ok(&svc_a, "sync", json!({}));

    let uid = backend
        .lock()
        .unwrap()
        .uid_for_email("sync@example.com")
        .unwrap()
        .to_string();
    let docs = backend.lock().unwrap().docs.clone();
    assert!(docs.contains_key(&format!("users/{uid}/sealed_meta/main")));
    assert!(docs.contains_key(&format!("users/{uid}/encrypted_drafts/virtud")));
    let entry_docs: Vec<(&String, &String)> = docs
        .iter()
        .filter(|(k, _)| k.contains("/encrypted_entries/"))
        .collect();
    assert_eq!(entry_docs.len(), 1);
    assert!(docs
        .keys()
        .any(|k| k.starts_with(&format!("users/{uid}/encrypted_drafts/sombra"))));
    for (name, value) in &docs {
        assert!(!value.contains(&key), "recovery key leaked in {name}");
        assert!(!value.contains("secreto fuera"), "plaintext leaked in {name}");
        assert!(!value.contains("secreto dentro"), "plaintext leaked in {name}");
        if value != "PROFILE" {
            let envelope: Envelope = serde_json::from_str(value)
                .unwrap_or_else(|_| panic!("not an envelope in {name}: {value}"));
            assert_eq!(envelope.v, 1);
            assert_eq!(envelope.alg, "AES-256-GCM");
            assert!(!envelope.ciphertext.is_empty());
        }
    }
    for request in transport_a.requests() {
        if request.url.contains("/documents") {
            let serialized = format!("{:?}", request.body);
            assert!(!serialized.contains("secreto fuera"));
            assert!(!serialized.contains("secreto dentro"));
            assert!(!serialized.contains(&key));
        }
    }

    // New device, fresh local storage, same Firebase account + user key.
    let dir_b = TestDir::new();
    let transport_b = backend_transport(backend.clone());
    let svc_b = make_service(&dir_b, transport_b);
    ok(&svc_b, "sign_in", json!({"email": "sync@example.com", "password": "secret1"}));
    ok(&svc_b, "unlock", json!({"recoveryKey": key}));
    let state_b = ok(&svc_b, "state", json!({}));
    assert_eq!(state_b["pauseSeconds"], 18);
    assert_eq!(state_b["books"][1]["name"], "Mi Virtud nueva");
    // Entries and drafts are not there until sync is explicitly requested.
    assert_eq!(ok(&svc_b, "list_entries", json!({"bookId": "sombra"}))["entries"], json!([]));
    assert_eq!(ok(&svc_b, "has_draft", json!({"bookId": "virtud"}))["hasDraft"], false);

    ok(&svc_b, "sync", json!({}));
    let entries_b = ok(&svc_b, "list_entries", json!({"bookId": "sombra"}));
    assert_eq!(entries_b["entries"].as_array().unwrap().len(), 1);
    assert_eq!(entries_b["entries"][0]["outside"], "secreto fuera");
    assert_eq!(entries_b["entries"][0]["inside"], "secreto dentro");
    assert_eq!(ok(&svc_b, "has_draft", json!({"bookId": "virtud"}))["hasDraft"], true);

    // Device B seals the pulled draft and syncs; device A pulls the entry and
    // clears its old draft on next sync.
    ok(
        &svc_b,
        "seal_now",
        json!({"bookId": "virtud", "fragmentId": "d1", "outside": "", "inside": ""}),
    );
    ok(&svc_b, "sync", json!({}));
    ok(&svc_a, "sync", json!({}));
    assert_eq!(ok(&svc_a, "has_draft", json!({"bookId": "virtud"}))["hasDraft"], false);
    let entries_a_virtud = ok(&svc_a, "list_entries", json!({"bookId": "virtud"}));
    assert_eq!(entries_a_virtud["entries"].as_array().unwrap().len(), 1);
    assert_eq!(entries_a_virtud["entries"][0]["outside"], "borrador remoto");
    assert_eq!(entries_a_virtud["entries"][0]["inside"], "Sin anotar.");
}

#[test]
fn sync_is_isolated_per_account_and_survives_offline_failure() {
    let dir_a = TestDir::new();
    let backend = Arc::new(Mutex::new(FakeBackend::new()));
    let transport_a = backend_transport(backend.clone());
    let svc_a = make_service(&dir_a, transport_a);
    let key_a = setup_account(&svc_a, "one@example.com", "secret1");
    ok(
        &svc_a,
        "seal_now",
        json!({"bookId": "sombra", "fragmentId": "a1", "outside": "de uno", "inside": "i"}),
    );
    ok(&svc_a, "sync", json!({}));

    // Account B sync must use B's UID and never see A's documents.
    let dir_b = TestDir::new();
    let transport_b = backend_transport(backend.clone());
    let svc_b = make_service(&dir_b, transport_b);
    ok(&svc_b, "sign_up", json!({"email": "two@example.com", "password": "secret2"}));
    let key_b = ok(&svc_b, "create_key", json!({}))["recoveryKey"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(key_a, key_b);
    ok(&svc_b, "sync", json!({}));
    assert_eq!(ok(&svc_b, "list_entries", json!({"bookId": "sombra"}))["entries"], json!([]));

    // Offline failure during sync preserves local data and reports network_error.
    backend.lock().unwrap().offline = true;
    ok(
        &svc_b,
        "stash",
        json!({"bookId": "sombra", "fragmentId": "b1", "outside": "local B", "inside": ""}),
    );
    assert_eq!(err_code(&svc_b, "sync", json!({})), "network_error");
    assert_eq!(ok(&svc_b, "has_draft", json!({"bookId": "sombra"}))["hasDraft"], true);
    backend.lock().unwrap().offline = false;
    ok(&svc_b, "sync", json!({}));
    assert_eq!(ok(&svc_b, "has_draft", json!({"bookId": "sombra"}))["hasDraft"], true);

    // A's remote entries remain visible to A and not to B.
    ok(&svc_a, "sync", json!({}));
    assert_eq!(ok(&svc_a, "list_entries", json!({"bookId": "sombra"}))["entries"][0]["outside"], "de uno");
    assert_eq!(ok(&svc_b, "list_entries", json!({"bookId": "sombra"}))["entries"], json!([]));
}

#[test]
fn sync_does_not_overwrite_newer_local_draft_after_network_wait() {
    let backend = Arc::new(Mutex::new(FakeBackend::new()));

    let dir_a = TestDir::new();
    let svc_a = make_service(&dir_a, backend_transport(backend.clone()));
    let key = setup_account(&svc_a, "race@example.com", "secret1");
    ok(&svc_a, "stash", json!({"bookId": "virtud", "fragmentId": "a1", "outside": "uno", "inside": "i"}));
    ok(&svc_a, "sync", json!({}));

    // Device B pulls A's first draft.
    let dir_b = TestDir::new();
    let svc_b = make_service(&dir_b, backend_transport(backend.clone()));
    unlock_existing(&svc_b, "race@example.com", "secret1", &key);
    ok(&svc_b, "sync", json!({}));
    assert_eq!(ok(&svc_b, "has_draft", json!({"bookId": "virtud"}))["hasDraft"], true);

    // A makes a second version remotely; B still has the older draft locally.
    ok(&svc_a, "stash", json!({"bookId": "virtud", "fragmentId": "a2", "outside": "remoto-dos", "inside": "i2"}));
    ok(&svc_a, "sync", json!({}));

    // B starts syncing; pause at the draft GET so a local stash lands while the
    // network response is in flight.
    let (svc_gate, hit_rx, release_tx) =
        gated_service(&dir_b, backend.clone(), "encrypted_drafts/virtud");
    unlock_existing(&svc_gate, "race@example.com", "secret1", &key);
    let sync_handle = {
        let service = svc_gate.clone();
        thread::spawn(move || service.handle("sync", json!({})))
    };
    hit_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("sync reached the draft GET");
    thread::sleep(Duration::from_millis(3));
    ok(
        &svc_gate,
        "stash",
        json!({"bookId": "virtud", "fragmentId": "b3", "outside": "local-tres", "inside": "i3"}),
    );
    release_tx.send(()).unwrap();
    sync_handle.join().unwrap().expect("sync should finish cleanly");

    // The newer local stash must survive and seal with its content, not be
    // replaced by the older remote draft response.
    assert_eq!(ok(&svc_gate, "has_draft", json!({"bookId": "virtud"}))["hasDraft"], true);
    ok(
        &svc_gate,
        "seal_now",
        json!({"bookId": "virtud", "fragmentId": "b-final", "outside": "final-local", "inside": ""}),
    );
    let entries = ok(&svc_gate, "list_entries", json!({"bookId": "virtud"}));
    let outside = entries["entries"][0]["outside"].as_str().unwrap();
    assert!(outside.contains("local-tres"), "{outside}");
    assert!(!outside.contains("remoto-dos"), "{outside}");
}

#[test]
fn token_refresh_does_not_overwrite_new_session_after_account_switch() {
    let backend = Arc::new(Mutex::new(FakeBackend::new()));
    // Force refresh on the next sync (expires_at is within the refresh window).
    backend.lock().unwrap().expires_in = "1".to_string();
    let dir = TestDir::new();
    let (svc, hit_rx, release_tx) = gated_service(&dir, backend.clone(), "http://mock/token");
    let key = setup_account(&svc, "old@example.com", "secret1");

    let sync_handle = {
        let service = svc.clone();
        thread::spawn(move || service.handle("sync", json!({})))
    };
    hit_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("sync requested a token refresh");

    // While the old account's refresh is in flight, switch accounts.
    ok(&svc, "sign_out", json!({}));
    ok(&svc, "sign_up", json!({"email": "new@example.com", "password": "secret2"}));
    assert_eq!(ok(&svc, "state", json!({}))["email"], "new@example.com");

    release_tx.send(()).unwrap();
    let result = sync_handle.join().unwrap();
    let err = result.expect_err("old refresh must not complete after account switch");
    assert_eq!(err.code, "auth_failed");
    let state = ok(&svc, "state", json!({}));
    assert_eq!(state["email"], "new@example.com");
    assert_eq!(state["signedIn"], true);
    assert_eq!(state["unlocked"], false);

    // The new session was not replaced by the old account tokens.
    ok(&svc, "sign_in", json!({"email": "old@example.com", "password": "secret1"}));
    assert_eq!(ok(&svc, "state", json!({}))["email"], "old@example.com");
    ok(&svc, "unlock", json!({"recoveryKey": key}));
    assert_eq!(ok(&svc, "state", json!({}))["unlocked"], true);
}

#[test]
fn seal_now_resolves_for_reader_flow_and_keeps_session_alive() {
    let dir = TestDir::new();
    let backend = Arc::new(Mutex::new(FakeBackend::new()));
    let transport = backend_transport(backend);
    let svc = make_service(&dir, transport);
    let _key = setup_account(&svc, "reader-flow@example.com", "secret1");

    ok(
        &svc,
        "stash",
        json!({"bookId": "sombra", "fragmentId": "f1", "outside": "Primero", "inside": "Detras"}),
    );
    let sealed = ok(
        &svc,
        "seal_now",
        json!({"bookId": "sombra", "fragmentId": "f2", "outside": "Segundo", "inside": "Dentro"}),
    );
    assert_eq!(sealed, json!({}));

    // seal_now returns {} instead of terminating: session stays alive and the
    // reader can immediately load the newly sealed immutable entry.
    let state = ok(&svc, "state", json!({}));
    assert_eq!(state["signedIn"], true);
    assert_eq!(state["unlocked"], true);
    assert_eq!(ok(&svc, "has_draft", json!({"bookId": "sombra"}))["hasDraft"], false);
    let entries = ok(&svc, "list_entries", json!({"bookId": "sombra"}));
    let list = entries["entries"].as_array().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["outside"], "Primero\n\nSegundo");
    assert_eq!(list[0]["inside"], "Detras\n\nDentro");

    // The service keeps working after sealing: a second sheet can be written,
    // sealed and read in the same running session.
    ok(
        &svc,
        "stash",
        json!({"bookId": "virtud", "fragmentId": "v1", "outside": "Otra", "inside": ""}),
    );
    assert_eq!(
        ok(
            &svc,
            "seal_now",
            json!({"bookId": "virtud", "fragmentId": "v2", "outside": "Hoja", "inside": ""}),
        ),
        json!({})
    );
    let virtud = ok(&svc, "list_entries", json!({"bookId": "virtud"}));
    assert_eq!(virtud["entries"][0]["outside"], "Otra\n\nHoja");
    assert_eq!(ok(&svc, "state", json!({}))["unlocked"], true);
}

// ---------------------------------------------------------------------------
// Crypto and storage invariants
// ---------------------------------------------------------------------------

#[test]
fn recovery_key_format_and_aead_bind_account_and_record() {
    let key1 = generate_recovery_key().unwrap();
    let key2 = generate_recovery_key().unwrap();
    assert!(key1.starts_with(RECOVERY_KEY_PREFIX));
    assert_ne!(key1, key2);
    let raw: [u8; 32] = parse_recovery_key(&key1).unwrap();
    assert_eq!(raw.len(), 32);
    assert_eq!(parse_recovery_key("nope").unwrap_err().code, "invalid_recovery_key");
    assert_eq!(
        parse_recovery_key("epk1_short").unwrap_err().code,
        "invalid_recovery_key"
    );

    let vault_a = derive_vault_key(&raw, "uid-a").unwrap();
    let vault_a_again = derive_vault_key(&raw, "uid-a").unwrap();
    let vault_b = derive_vault_key(&raw, "uid-b").unwrap();

    let aad = meta_aad("uid-a");
    let env = vault_a.encrypt(&aad, b"hola").unwrap();
    assert_eq!(vault_a.decrypt(&aad, &env).unwrap(), b"hola");
    assert_eq!(vault_a_again.decrypt(&aad, &env).unwrap(), b"hola");
    // Envelopes use fresh nonces.
    let env2 = vault_a.encrypt(&aad, b"hola").unwrap();
    assert_ne!(env.nonce, env2.nonce);
    // Wrong account key or AAD or tampered ciphertext fails authentication.
    assert_eq!(vault_b.decrypt(&aad, &env).unwrap_err().code, "decrypt_failed");
    assert_eq!(
        vault_a.decrypt(&meta_aad("uid-b"), &env).unwrap_err().code,
        "decrypt_failed"
    );
    let mut tampered = env.clone();
    let mut bytes = tampered.ciphertext.into_bytes();
    bytes[0] = if bytes[0] == b'A' { b'B' } else { b'A' };
    tampered.ciphertext = String::from_utf8(bytes).unwrap();
    assert_eq!(vault_a.decrypt(&aad, &tampered).unwrap_err().code, "decrypt_failed");

    let _ = draft_aad("uid-a", "sombra");
    let _ = entry_aad("uid-a", "sombra", "entry");
}

#[test]
fn storage_encrypts_records_and_binds_them_to_account() {
    let dir = TestDir::new();
    let storage = Storage::new(dir.path.join("accounts"));
    let raw = parse_recovery_key(&generate_recovery_key().unwrap()).unwrap();
    let key_a = derive_vault_key(&raw, "uid-a").unwrap();
    let key_b = derive_vault_key(&raw, "uid-b").unwrap();

    let meta = Meta::default_at(100);
    storage.save_meta("uid-a", &key_a, &meta).unwrap();
    let loaded = storage.load_meta("uid-a", &key_a).unwrap().unwrap();
    assert_eq!(loaded, meta);
    assert_eq!(storage.load_meta("uid-a", &key_b).unwrap_err().code, "decrypt_failed");

    let mut files = Vec::new();
    collect_files(&dir.path, &mut files);
    assert_eq!(files.len(), 1);
    let bytes = fs::read(&files[0]).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("Mi Sombra"));

    // Moving account A's ciphertext to account B must fail AAD authentication.
    storage.save_meta("uid-b", &key_b, &meta).unwrap();
    fs::copy(&files[0], dir.path.join("accounts/uid-b/meta.enc")).unwrap();
    assert_eq!(storage.load_meta("uid-b", &key_b).unwrap_err().code, "decrypt_failed");

    assert!(Storage::is_valid_uid("uid-a"));
    assert!(!Storage::is_valid_uid("../escape"));
    assert!(!Storage::is_valid_uid(""));
}
