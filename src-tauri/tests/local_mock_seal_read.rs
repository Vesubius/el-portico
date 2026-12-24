use el_portico_lib::auth::FirebaseConfig;
use el_portico_lib::service::JournalService;
use el_portico_lib::storage::Storage;
use el_portico_lib::transport::{HttpTransport, ReqwestTransport};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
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
            "el-portico-local-{}-{}-{}",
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

struct MockServer {
    base: String,
    docs: Arc<Mutex<HashMap<String, String>>>,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn start_mock_server() -> MockServer {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let docs = Arc::new(Mutex::new(HashMap::new()));
    let stop = Arc::new(AtomicBool::new(false));
    let thread_docs = docs.clone();
    let thread_stop = stop.clone();
    let handle = thread::spawn(move || {
        while !thread_stop.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((mut stream, _)) => handle_connection(&mut stream, &thread_docs),
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(2));
                }
                Err(_) => break,
            }
        }
    });
    MockServer {
        base: format!("http://{addr}"),
        docs,
        stop,
        handle: Some(handle),
    }
}

fn handle_connection(stream: &mut TcpStream, docs: &Arc<Mutex<HashMap<String, String>>>) {
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut data = Vec::new();
    let mut buf = [0u8; 2048];
    let mut expected_body_len: Option<usize> = None;
    loop {
        let read = match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        data.extend_from_slice(&buf[..read]);
        if expected_body_len.is_none() {
            if let Some(pos) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                let headers = String::from_utf8_lossy(&data[..pos]);
                let len = headers
                    .lines()
                    .find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        if name.eq_ignore_ascii_case("content-length") {
                            value.trim().parse::<usize>().ok()
                        } else {
                            None
                        }
                    })
                    .unwrap_or(0);
                expected_body_len = Some(len);
            }
        }
        if let Some(len) = expected_body_len {
            if let Some(pos) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                if data.len() >= pos + 4 + len {
                    break;
                }
            }
        }
    }
    let text = String::from_utf8_lossy(&data).to_string();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let request_line = head.lines().next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    let body_value: Value = if body.trim().is_empty() {
        Value::Null
    } else {
        serde_json::from_str(body).unwrap_or(Value::Null)
    };

    let (status, response) = route(method, target, &body_value, docs);
    let payload = response.to_string();
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        409 => "Conflict",
        _ => "Error",
    };
    let response_text = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        payload.len(),
        payload
    );
    let _ = stream.write_all(response_text.as_bytes());
    let _ = stream.flush();
}

fn route(
    method: &str,
    target: &str,
    body: &Value,
    docs: &Arc<Mutex<HashMap<String, String>>>,
) -> (u16, Value) {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if path.ends_with("/accounts:signUp") || path.ends_with("/accounts:signInWithPassword") {
        let email = body["email"].as_str().unwrap_or("local@example.com");
        return (
            200,
            json!({
                "idToken": "id-uid-1",
                "refreshToken": "refresh-uid-1",
                "localId": "uid-1",
                "email": email,
                "expiresIn": "3600"
            }),
        );
    }
    if path.ends_with("/token") {
        return (
            200,
            json!({
                "id_token": "id-uid-1",
                "refresh_token": "refresh-uid-1",
                "user_id": "uid-1",
                "expires_in": "3600"
            }),
        );
    }
    if let Some(raw_after) = path.split("/documents/").nth(1) {
        let segments: Vec<&str> = raw_after.split('/').filter(|s| !s.is_empty()).collect();
        if segments.len() == 1 && segments[0] == "users" && method == "POST" {
            let uid = query_param(query, "documentId").unwrap_or_default();
            let key = format!("users/{uid}");
            let mut docs = docs.lock().unwrap();
            if docs.contains_key(&key) {
                return (409, json!({"error": {"status": "ALREADY_EXISTS"}}));
            }
            docs.insert(key, "PROFILE".to_string());
            return (200, profile_doc(&uid));
        }
        let doc_path = segments.join("/");
        let uid = segments.get(1).copied().unwrap_or("");
        if segments.len() == 2 && segments[0] == "users" {
            let docs = docs.lock().unwrap();
            if docs
                .get(&doc_path)
                .map(|value| value == "PROFILE")
                .unwrap_or(false)
            {
                return (200, profile_doc(uid));
            }
            return (404, json!({"error": {"status": "NOT_FOUND"}}));
        }
        if segments.len() == 3 {
            let prefix = format!("{doc_path}/");
            if method == "GET" {
                let docs = docs.lock().unwrap();
                let mut keys: Vec<&String> = docs
                    .keys()
                    .filter(|key| key.starts_with(&prefix))
                    .collect();
                keys.sort();
                let documents: Vec<Value> = keys
                    .into_iter()
                    .filter_map(|key| {
                        let payload = docs.get(key)?;
                        if payload == "PROFILE" {
                            return None;
                        }
                        Some(payload_doc(key, payload))
                    })
                    .collect();
                return (200, json!({ "documents": documents }));
            }
            if method == "POST" {
                let doc_id = query_param(query, "documentId").unwrap_or_default();
                let payload = body["fields"]["payload"]["stringValue"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                let key = format!("{prefix}{doc_id}");
                let mut docs = docs.lock().unwrap();
                if docs.contains_key(&key) {
                    return (409, json!({"error": {"status": "ALREADY_EXISTS"}}));
                }
                docs.insert(key.clone(), payload.clone());
                return (200, payload_doc(&key, &payload));
            }
        }
        if segments.len() == 4 {
            let mut docs = docs.lock().unwrap();
            match method {
                "GET" => {
                    if let Some(payload) = docs.get(&doc_path) {
                        if payload == "PROFILE" {
                            return (200, profile_doc(uid));
                        }
                        return (200, payload_doc(&doc_path, payload));
                    }
                    return (404, json!({"error": {"status": "NOT_FOUND"}}));
                }
                "PATCH" => {
                    let payload = body["fields"]["payload"]["stringValue"]
                        .as_str()
                        .unwrap_or("")
                        .to_string();
                    docs.insert(doc_path.clone(), payload.clone());
                    return (200, payload_doc(&doc_path, &payload));
                }
                _ => {}
            }
        }
    }
    (404, json!({"error": {"status": "NOT_FOUND"}}))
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

fn ok(svc: &JournalService, action: &str, payload: Value) -> Value {
    match svc.handle(action, payload) {
        Ok(value) => value,
        Err(err) => panic!("{action} failed unexpectedly: {err}"),
    }
}

#[test]
fn seal_then_read_sequence_against_local_mock_http_keeps_app_alive() {
    let mock = start_mock_server();
    let dir = TestDir::new();
    let transport: Arc<dyn HttpTransport> = Arc::new(ReqwestTransport::new().unwrap());
    let config = FirebaseConfig::new(
        "test-key",
        "demo-portico",
        format!("{}/v1", mock.base),
        format!("{}/token", mock.base),
        format!("{}/v1", mock.base),
    );
    let svc = JournalService::new(
        Storage::new(dir.path.join("accounts")),
        transport,
        config,
    );

    ok(
        &svc,
        "sign_up",
        json!({"email": "local@example.com", "password": "secret1"}),
    );
    let key = ok(&svc, "create_key", json!({}))["recoveryKey"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(key.starts_with("epk1_"));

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

    // Command resolves; the app/session is still alive and the reader flow can
    // list the newly sealed entry immediately.
    let state = ok(&svc, "state", json!({}));
    assert_eq!(state["signedIn"], true);
    assert_eq!(state["unlocked"], true);
    assert_eq!(
        ok(&svc, "has_draft", json!({"bookId": "sombra"}))["hasDraft"],
        false
    );
    let entries = ok(&svc, "list_entries", json!({"bookId": "sombra"}));
    let list = entries["entries"].as_array().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["outside"], "Primero\n\nSegundo");
    assert_eq!(list[0]["inside"], "Detras\n\nDentro");
    let created_at = list[0]["createdAt"].as_str().unwrap();
    assert!(created_at.ends_with('Z') && created_at.len() == 24, "{created_at}");

    // Sync over the real reqwest/rustls transport against localhost mock only.
    ok(&svc, "sync", json!({}));
    let docs = mock.docs.lock().unwrap().clone();
    assert!(docs.contains_key("users/uid-1"));
    assert!(!docs.is_empty());
    for (name, value) in &docs {
        assert!(!value.contains(&key), "recovery key leaked in {name}");
        assert!(!value.contains("Primero"), "plaintext leaked in {name}");
        assert!(!value.contains("Segundo"), "plaintext leaked in {name}");
    }

    // Still alive after sealing: write and seal a second sheet in another book.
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
    assert_eq!(virtud["entries"].as_array().unwrap().len(), 1);
    assert_eq!(virtud["entries"][0]["outside"], "Otra\n\nHoja");
    assert_eq!(ok(&svc, "state", json!({}))["unlocked"], true);
}
