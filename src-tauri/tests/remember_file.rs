use el_portico_lib::auth::FirebaseConfig;
use el_portico_lib::chooser::RecoveryFileChooser;
use el_portico_lib::crypto::generate_recovery_key;
use el_portico_lib::error::{AppError, Result};
use el_portico_lib::service::JournalService;
use el_portico_lib::storage::Storage;
use el_portico_lib::transport::{HttpResponse, HttpTransport, RequestBody};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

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
            "el-portico-remember-{}-{}-{}",
            std::process::id(),
            n,
            nanos
        ));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct FakeBackend {
    users: HashMap<String, (String, String)>, // email -> (uid, password)
    next_uid: usize,
    docs: HashMap<String, String>,
    requests: Vec<(String, String)>,
}

impl FakeBackend {
    fn new() -> Self {
        Self {
            users: HashMap::new(),
            next_uid: 1,
            docs: HashMap::new(),
            requests: Vec::new(),
        }
    }
}

struct FakeTransport {
    state: Arc<Mutex<FakeBackend>>,
}

type HandlerResult = Result<HttpResponse>;

fn json_body(body: Option<&RequestBody>) -> Option<&Value> {
    match body {
        Some(RequestBody::Json(value)) => Some(value),
        _ => None,
    }
}

fn query_param(query: &str, name: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        if key == name {
            Some(value.to_string())
        } else {
            None
        }
    })
}

fn resp(status: u16, body: Value) -> HttpResponse {
    HttpResponse { status, body }
}

fn payload_doc(path: &str, payload: &str) -> Value {
    json!({
        "name": format!("projects/demo-portico/databases/(default)/documents/{path}"),
        "fields": { "payload": { "stringValue": payload } }
    })
}

fn profile_doc(uid: &str) -> Value {
    json!({
        "name": format!("projects/demo-portico/databases/(default)/documents/users/{uid}"),
        "fields": { "schema": { "integerValue": "1" } }
    })
}

impl HttpTransport for FakeTransport {
    fn request(
        &self,
        method: &str,
        url: &str,
        _bearer: Option<&str>,
        body: Option<RequestBody>,
    ) -> HandlerResult {
        let mut state = self.state.lock().unwrap();
        state.requests.push((method.to_string(), url.to_string()));
        let (path, query) = url.split_once('?').unwrap_or((url, ""));
        if path.ends_with("/accounts:signUp") {
            let value = json_body(body.as_ref());
            let email = value
                .and_then(|v| v["email"].as_str())
                .unwrap_or("")
                .to_string();
            let password = value
                .and_then(|v| v["password"].as_str())
                .unwrap_or("")
                .to_string();
            if state.users.contains_key(&email) {
                return Ok(resp(400, json!({"error": {"message": "EMAIL_EXISTS"}})));
            }
            let uid = format!("uid-{}", state.next_uid);
            state.next_uid += 1;
            state.users.insert(email.clone(), (uid.clone(), password));
            return Ok(resp(
                200,
                json!({
                    "idToken": format!("id-{uid}"),
                    "refreshToken": format!("refresh-{uid}"),
                    "localId": uid,
                    "email": email,
                    "expiresIn": "3600"
                }),
            ));
        }
        if path.ends_with("/accounts:signInWithPassword") {
            let value = json_body(body.as_ref());
            let email = value
                .and_then(|v| v["email"].as_str())
                .unwrap_or("")
                .to_string();
            let password = value
                .and_then(|v| v["password"].as_str())
                .unwrap_or("")
                .to_string();
            let Some((uid, stored)) = state.users.get(&email) else {
                return Ok(resp(
                    400,
                    json!({"error": {"message": "INVALID_LOGIN_CREDENTIALS"}}),
                ));
            };
            if stored != &password {
                return Ok(resp(
                    400,
                    json!({"error": {"message": "INVALID_LOGIN_CREDENTIALS"}}),
                ));
            }
            let uid = uid.clone();
            return Ok(resp(
                200,
                json!({
                    "idToken": format!("id-{uid}"),
                    "refreshToken": format!("refresh-{uid}"),
                    "localId": uid,
                    "email": email,
                    "expiresIn": "3600"
                }),
            ));
        }
        if path.ends_with("/token") {
            return Ok(resp(
                200,
                json!({
                    "id_token": "id-refresh",
                    "refresh_token": "refresh-refresh",
                    "user_id": "uid-1",
                    "expires_in": "3600"
                }),
            ));
        }
        if let Some(raw_after) = path.split("/documents/").nth(1) {
            let segments: Vec<&str> = raw_after.split('/').filter(|s| !s.is_empty()).collect();
            let doc_path = segments.join("/");
            if segments.len() == 1 && segments[0] == "users" && method == "POST" {
                let uid = query_param(query, "documentId").unwrap_or_default();
                let key = format!("users/{uid}");
                if state.docs.contains_key(&key) {
                    return Ok(resp(409, json!({"error": {"status": "ALREADY_EXISTS"}})));
                }
                state.docs.insert(key, "PROFILE".to_string());
                return Ok(resp(200, profile_doc(&uid)));
            }
            if segments.len() == 2 && segments[0] == "users" && method == "GET" {
                let docs = &state.docs;
                if docs
                    .get(&doc_path)
                    .map(|v| v == "PROFILE")
                    .unwrap_or(false)
                {
                    return Ok(resp(200, profile_doc(segments[1])));
                }
                return Ok(resp(404, json!({"error": {"status": "NOT_FOUND"}})));
            }
            if segments.len() == 3 {
                let prefix = format!("{doc_path}/");
                if method == "GET" {
                    let mut keys: Vec<&String> = state
                        .docs
                        .keys()
                        .filter(|k| k.starts_with(&prefix))
                        .collect();
                    keys.sort();
                    let documents: Vec<Value> = keys
                        .into_iter()
                        .filter_map(|k| {
                            let p = state.docs.get(k)?;
                            if p == "PROFILE" {
                                return None;
                            }
                            Some(payload_doc(k, p))
                        })
                        .collect();
                    return Ok(resp(200, json!({"documents": documents})));
                }
                if method == "POST" {
                    let doc_id = query_param(query, "documentId").unwrap_or_default();
                    let payload = body
                        .as_ref()
                        .and_then(|b| json_body(Some(b)))
                        .and_then(|v| v["fields"]["payload"]["stringValue"].as_str())
                        .unwrap_or("")
                        .to_string();
                    let key = format!("{prefix}{doc_id}");
                    if state.docs.contains_key(&key) {
                        return Ok(resp(409, json!({"error": {"status": "ALREADY_EXISTS"}})));
                    }
                    state.docs.insert(key.clone(), payload.clone());
                    return Ok(resp(200, payload_doc(&key, &payload)));
                }
            }
            if segments.len() == 4 {
                match method {
                    "GET" => {
                        if let Some(p) = state.docs.get(&doc_path) {
                            if p == "PROFILE" {
                                return Ok(resp(200, profile_doc(segments[1])));
                            }
                            return Ok(resp(200, payload_doc(&doc_path, p)));
                        }
                        return Ok(resp(404, json!({"error": {"status": "NOT_FOUND"}})));
                    }
                    "PATCH" => {
                        let payload = body
                            .as_ref()
                            .and_then(|b| json_body(Some(b)))
                            .and_then(|v| v["fields"]["payload"]["stringValue"].as_str())
                            .unwrap_or("")
                            .to_string();
                        state.docs.insert(doc_path.clone(), payload.clone());
                        return Ok(resp(200, payload_doc(&doc_path, &payload)));
                    }
                    _ => {}
                }
            }
        }
        Ok(resp(404, json!({"error": {"status": "NOT_FOUND"}})))
    }
}

struct FakeChooser {
    queue: Mutex<VecDeque<Result<Option<PathBuf>>>>,
    calls: AtomicUsize,
}

impl FakeChooser {
    fn new() -> Self {
        Self {
            queue: Mutex::new(VecDeque::new()),
            calls: AtomicUsize::new(0),
        }
    }

    fn push(&self, next: Result<Option<PathBuf>>) {
        self.queue.lock().unwrap().push_back(next);
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl RecoveryFileChooser for FakeChooser {
    fn choose_recovery_file(&self) -> Result<Option<PathBuf>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.queue.lock().unwrap().pop_front().unwrap_or(Ok(None))
    }
}

fn config() -> FirebaseConfig {
    FirebaseConfig::new(
        "test-key",
        "demo-portico",
        "http://mock/v1",
        "http://mock/token",
        "http://mock/v1",
    )
}

fn make_service(
    dir: &TestDir,
    backend: &Arc<Mutex<FakeBackend>>,
    chooser: &Arc<FakeChooser>,
) -> JournalService {
    let transport: Arc<dyn HttpTransport> = Arc::new(FakeTransport {
        state: backend.clone(),
    });
    let chooser_trait: Arc<dyn RecoveryFileChooser> = chooser.clone();
    JournalService::with_chooser(
        Storage::new(dir.path.join("accounts")),
        transport,
        config(),
        chooser_trait,
    )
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
    ok(svc, "create_key", json!({}))["recoveryKey"]
        .as_str()
        .expect("recovery key")
        .to_string()
}

fn write_exported_file(path: &Path, key: &str) {
    let content = format!(
        "El pórtico — clave de recuperación\n\n{key}\n\nGuardala en un lugar seguro. Sin este código no se pueden recuperar tus hojas cifradas.\n"
    );
    fs::write(path, content).unwrap();
}

#[test]
fn remembered_email_is_opt_in_and_file_choice_is_account_specific() {
    let dir = TestDir::new();
    let backend = Arc::new(Mutex::new(FakeBackend::new()));
    let chooser = Arc::new(FakeChooser::new());
    let svc = make_service(&dir, &backend, &chooser);

    assert_eq!(
        ok(&svc, "remembered_email", json!({})),
        json!({"email": null})
    );

    let key_a = setup_account(&svc, "a@example.com", "secret1");
    // No implicit remembering before the user explicitly chooses a file.
    assert_eq!(
        ok(&svc, "remembered_email", json!({})),
        json!({"email": null})
    );

    // Choosing a non-existent path must not read the file; only confirmation
    // may read it. Cancel later leaves the existing choice unchanged.
    let file_a = dir.path.join("recovery-a.txt");
    chooser.push(Ok(Some(file_a.clone())));
    assert_eq!(
        ok(&svc, "choose_recovery_file", json!({})),
        json!({"name": "recovery-a.txt"})
    );
    assert_eq!(chooser.calls(), 1);
    assert_eq!(
        ok(&svc, "recovery_file", json!({})),
        json!({"name": "recovery-a.txt"})
    );
    assert_eq!(
        ok(&svc, "remembered_email", json!({})),
        json!({"email": "a@example.com"})
    );

    chooser.push(Ok(None));
    assert_eq!(
        ok(&svc, "choose_recovery_file", json!({})),
        json!({"name": "recovery-a.txt"})
    );
    assert_eq!(chooser.calls(), 2);

    // Renderer-supplied path is rejected and never reaches the chooser/prefs.
    assert_eq!(
        err_code(
            &svc,
            "choose_recovery_file",
            json!({"path": "/etc/passwd"})
        ),
        "invalid_payload"
    );
    assert_eq!(chooser.calls(), 2);

    ok(&svc, "sign_out", json!({}));
    ok(
        &svc,
        "sign_up",
        json!({"email": "b@example.com", "password": "secret2"}),
    );
    let _key_b = ok(&svc, "create_key", json!({}))["recoveryKey"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(ok(&svc, "recovery_file", json!({})), json!({"name": null}));
    let file_b = dir.path.join("recovery-b.txt");
    chooser.push(Ok(Some(file_b.clone())));
    assert_eq!(
        ok(&svc, "choose_recovery_file", json!({})),
        json!({"name": "recovery-b.txt"})
    );
    assert_eq!(
        ok(&svc, "recovery_file", json!({})),
        json!({"name": "recovery-b.txt"})
    );

    ok(&svc, "sign_out", json!({}));
    assert_eq!(
        ok(&svc, "remembered_email", json!({})),
        json!({"email": "b@example.com"})
    );
    ok(
        &svc,
        "sign_in",
        json!({"email": "a@example.com", "password": "secret1"}),
    );
    assert_eq!(
        ok(&svc, "recovery_file", json!({})),
        json!({"name": "recovery-a.txt"})
    );
    ok(&svc, "unlock", json!({"recoveryKey": key_a}));

    // Local preference file stores only email + account paths; never password,
    // recovery key or auth tokens.
    let raw = fs::read(dir.path.join("preferences.json")).unwrap();
    let raw_text = String::from_utf8_lossy(&raw);
    let prefs: Value = serde_json::from_slice(&raw).unwrap();
    assert_eq!(prefs["last_email"], "b@example.com");
    let paths = prefs["recovery_files"].as_object().unwrap();
    assert_eq!(paths.len(), 2);
    assert!(paths.values().any(|v| v.as_str().unwrap() == file_a.to_str().unwrap()));
    assert!(paths.values().any(|v| v.as_str().unwrap() == file_b.to_str().unwrap()));
    assert!(!raw_text.contains("secret1"));
    assert!(!raw_text.contains("secret2"));
    assert!(!raw_text.contains(&key_a));
    assert!(!raw_text.contains("epk1_"));
    assert!(!raw_text.contains("id-uid-"));
    assert!(!raw_text.contains("refresh-uid-"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(dir.path.join("preferences.json"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }
}

#[test]
fn new_file_actions_require_authentication_and_handle_missing_choice() {
    let dir = TestDir::new();
    let backend = Arc::new(Mutex::new(FakeBackend::new()));
    let chooser = Arc::new(FakeChooser::new());
    let svc = make_service(&dir, &backend, &chooser);

    for action in [
        "recovery_file",
        "choose_recovery_file",
        "unlock_recovery_file",
        "forget_recovery_file",
    ] {
        assert_eq!(
            err_code(&svc, action, json!({})),
            "not_signed_in",
            "{action}"
        );
    }
    assert_eq!(chooser.calls(), 0);
    assert_eq!(
        ok(&svc, "remembered_email", json!({})),
        json!({"email": null})
    );

    assert_eq!(err_code(&svc, "sign_in", json!({"email": "x@example.com", "password": "pw"})),
               "auth_invalid_credentials");
    // sign_in failed (no such user) -> still signed out
    assert_eq!(
        err_code(&svc, "recovery_file", json!({})),
        "not_signed_in"
    );

    let key = setup_account(&svc, "solo@example.com", "secret1");
    ok(&svc, "sign_out", json!({}));
    ok(
        &svc,
        "sign_in",
        json!({"email": "solo@example.com", "password": "secret1"}),
    );
    assert_eq!(ok(&svc, "recovery_file", json!({})), json!({"name": null}));
    assert_eq!(
        err_code(&svc, "unlock_recovery_file", json!({})),
        "recovery_file_not_set"
    );
    // Manual recovery key always remains available.
    ok(&svc, "unlock", json!({"recoveryKey": key}));
    assert_eq!(ok(&svc, "state", json!({}))["unlocked"], true);
}

#[test]
fn unlock_recovery_file_reads_only_on_confirm_bounded_and_keeps_manual_flow() {
    let dir = TestDir::new();
    let backend = Arc::new(Mutex::new(FakeBackend::new()));
    let chooser = Arc::new(FakeChooser::new());
    let svc = make_service(&dir, &backend, &chooser);
    let key = setup_account(&svc, "file@example.com", "secret1");
    ok(
        &svc,
        "stash",
        json!({"bookId": "sombra", "fragmentId": "f1", "outside": "Antes", "inside": ""}),
    );
    ok(
        &svc,
        "seal_now",
        json!({"bookId": "sombra", "fragmentId": "f2", "outside": "Despues", "inside": "Dentro"}),
    );

    ok(&svc, "sign_out", json!({}));
    ok(
        &svc,
        "sign_in",
        json!({"email": "file@example.com", "password": "secret1"}),
    );
    let path = dir.path.join("clave.txt");
    chooser.push(Ok(Some(path.clone())));
    assert_eq!(
        ok(&svc, "choose_recovery_file", json!({})),
        json!({"name": "clave.txt"})
    );
    assert!(!path.exists());
    assert_eq!(
        err_code(&svc, "unlock_recovery_file", json!({})),
        "recovery_file_missing"
    );
    assert_eq!(ok(&svc, "state", json!({}))["unlocked"], false);

    fs::write(&path, "archivo equivocado\n").unwrap();
    assert_eq!(
        err_code(&svc, "unlock_recovery_file", json!({})),
        "invalid_recovery_file"
    );

    let huge = format!(
        "El pórtico — clave de recuperación\n\n{}\n\nGuardala en un lugar seguro. Sin este código no se pueden recuperar tus hojas cifradas.\n",
        "x".repeat(70_000)
    );
    fs::write(&path, huge).unwrap();
    assert_eq!(
        err_code(&svc, "unlock_recovery_file", json!({})),
        "recovery_file_too_large"
    );

    fs::write(&path, [0xffu8, 0xfe, 0x00, 0x01]).unwrap();
    assert_eq!(
        err_code(&svc, "unlock_recovery_file", json!({})),
        "invalid_recovery_file"
    );

    let wrong_key = generate_recovery_key().unwrap();
    write_exported_file(&path, &wrong_key);
    assert_eq!(
        err_code(&svc, "unlock_recovery_file", json!({})),
        "invalid_recovery_key"
    );
    assert_eq!(ok(&svc, "state", json!({}))["unlocked"], false);

    // Failed file attempts never replace the diary; manual unlock works.
    ok(&svc, "unlock", json!({"recoveryKey": key}));
    let entries = ok(&svc, "list_entries", json!({"bookId": "sombra"}));
    assert_eq!(entries["entries"][0]["outside"], "Antes\n\nDespues");
    assert_eq!(entries["entries"][0]["inside"], "Dentro");

    ok(&svc, "sign_out", json!({}));
    ok(
        &svc,
        "sign_in",
        json!({"email": "file@example.com", "password": "secret1"}),
    );
    write_exported_file(&path, &key);
    backend.lock().unwrap().requests.clear();
    assert_eq!(ok(&svc, "unlock_recovery_file", json!({})), json!({}));
    assert_eq!(ok(&svc, "state", json!({}))["unlocked"], true);
    assert!(
        backend.lock().unwrap().requests.is_empty(),
        "local file unlock must not write to cloud"
    );
    let entries = ok(&svc, "list_entries", json!({"bookId": "sombra"}));
    assert_eq!(entries["entries"][0]["outside"], "Antes\n\nDespues");

    // Reselect while locked still works, and cancel keeps the prior choice.
    ok(&svc, "sign_out", json!({}));
    ok(
        &svc,
        "sign_in",
        json!({"email": "file@example.com", "password": "secret1"}),
    );
    let path2 = dir.path.join("otra-clave.txt");
    chooser.push(Ok(Some(path2)));
    assert_eq!(
        ok(&svc, "choose_recovery_file", json!({})),
        json!({"name": "otra-clave.txt"})
    );
    chooser.push(Ok(None));
    assert_eq!(
        ok(&svc, "choose_recovery_file", json!({})),
        json!({"name": "otra-clave.txt"})
    );
}

#[test]
fn forget_removes_only_current_account_preference_and_keeps_file() {
    let dir = TestDir::new();
    let backend = Arc::new(Mutex::new(FakeBackend::new()));
    let chooser = Arc::new(FakeChooser::new());
    let svc = make_service(&dir, &backend, &chooser);

    let _key_a = setup_account(&svc, "a@example.com", "secret1");
    let file_a = dir.path.join("a.txt");
    fs::write(&file_a, "contenido a").unwrap();
    chooser.push(Ok(Some(file_a.clone())));
    ok(&svc, "choose_recovery_file", json!({}));

    ok(&svc, "sign_out", json!({}));
    let _key_b = setup_account(&svc, "b@example.com", "secret2");
    let file_b = dir.path.join("b.txt");
    fs::write(&file_b, "contenido b").unwrap();
    chooser.push(Ok(Some(file_b.clone())));
    ok(&svc, "choose_recovery_file", json!({}));

    // Last email is B. Forgetting A must keep B's suggestion and path.
    ok(&svc, "sign_out", json!({}));
    ok(
        &svc,
        "sign_in",
        json!({"email": "a@example.com", "password": "secret1"}),
    );
    ok(&svc, "forget_recovery_file", json!({}));
    assert_eq!(ok(&svc, "recovery_file", json!({})), json!({"name": null}));
    assert_eq!(
        ok(&svc, "remembered_email", json!({})),
        json!({"email": "b@example.com"})
    );
    assert!(file_a.exists(), "forget must never delete the file");

    ok(&svc, "sign_out", json!({}));
    ok(
        &svc,
        "sign_in",
        json!({"email": "b@example.com", "password": "secret2"}),
    );
    assert_eq!(
        ok(&svc, "recovery_file", json!({})),
        json!({"name": "b.txt"})
    );
    ok(&svc, "forget_recovery_file", json!({}));
    assert_eq!(ok(&svc, "recovery_file", json!({})), json!({"name": null}));
    assert_eq!(
        ok(&svc, "remembered_email", json!({})),
        json!({"email": null})
    );
    assert!(file_b.exists(), "forget must never delete the file");
}

#[test]
fn preferences_survive_restart_without_persisting_auth_or_secrets() {
    let dir = TestDir::new();
    let backend = Arc::new(Mutex::new(FakeBackend::new()));
    let chooser = Arc::new(FakeChooser::new());
    let key = {
        let svc = make_service(&dir, &backend, &chooser);
        let key = setup_account(&svc, "persist@example.com", "secret1");
        let path = dir.path.join("mi-clave.txt");
        write_exported_file(&path, &key);
        chooser.push(Ok(Some(path)));
        ok(&svc, "choose_recovery_file", json!({}));
        key
    };

    // Fresh service simulates app restart: preferences load but no auth session
    // or unlocked vault exists.
    let svc2 = make_service(&dir, &backend, &chooser);
    let state = ok(&svc2, "state", json!({}));
    assert_eq!(state["signedIn"], false);
    assert_eq!(state["unlocked"], false);
    assert_eq!(
        ok(&svc2, "remembered_email", json!({})),
        json!({"email": "persist@example.com"})
    );
    ok(
        &svc2,
        "sign_in",
        json!({"email": "persist@example.com", "password": "secret1"}),
    );
    assert_eq!(
        ok(&svc2, "recovery_file", json!({})),
        json!({"name": "mi-clave.txt"})
    );
    ok(&svc2, "unlock_recovery_file", json!({}));
    assert_eq!(ok(&svc2, "state", json!({}))["unlocked"], true);

    let raw = fs::read_to_string(dir.path.join("preferences.json")).unwrap();
    assert!(!raw.contains(&key));
    assert!(!raw.contains("secret1"));
    assert!(!raw.contains("id-uid-"));
    assert!(!raw.contains("refresh-uid-"));
}

#[test]
fn email_only_opt_in_and_revocation_require_successful_auth() {
    let dir = TestDir::new();
    let svc = make_service(&dir, &Arc::new(Mutex::new(FakeBackend::new())), &Arc::new(FakeChooser::new()));
    let email = "opt-in@example.invalid";
    ok(&svc, "sign_up", json!({"email": email, "password": "test-only", "rememberEmail": true}));
    ok(&svc, "sign_out", json!({}));
    assert_eq!(err_code(&svc, "sign_in", json!({"email": email, "password": "wrong", "rememberEmail": false})), "auth_invalid_credentials");
    assert_eq!(ok(&svc, "remembered_email", json!({}))["email"], email);
    ok(&svc, "sign_in", json!({"email": email, "password": "test-only", "rememberEmail": false}));
    assert_eq!(ok(&svc, "remembered_email", json!({})), json!({"email": null}));
    assert_eq!(ok(&svc, "recovery_file", json!({})), json!({"name": null}));
}

#[test]
fn chooser_error_does_not_replace_existing_choice() {
    let dir = TestDir::new();
    let backend = Arc::new(Mutex::new(FakeBackend::new()));
    let chooser = Arc::new(FakeChooser::new());
    let svc = make_service(&dir, &backend, &chooser);
    setup_account(&svc, "error@example.com", "secret1");
    let first = dir.path.join("primera.txt");
    chooser.push(Ok(Some(first)));
    assert_eq!(
        ok(&svc, "choose_recovery_file", json!({})),
        json!({"name": "primera.txt"})
    );
    chooser.push(Err(AppError::new("file_chooser_failed", "falló")));
    assert_eq!(
        err_code(&svc, "choose_recovery_file", json!({})),
        "file_chooser_failed"
    );
    assert_eq!(
        ok(&svc, "recovery_file", json!({})),
        json!({"name": "primera.txt"})
    );
}
