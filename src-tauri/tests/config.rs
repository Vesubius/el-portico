use serde_json::Value;
use std::fs;
use std::path::PathBuf;

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn tauri_config_injects_global_bridge_api_for_window_tauri_core_invoke() {
    let raw = fs::read_to_string(manifest_dir().join("tauri.conf.json")).unwrap();
    let config: Value = serde_json::from_str(&raw).unwrap();

    // web/js/bridge.js resolves window.__TAURI__.core.invoke('journal', ...).
    // Tauri only exposes window.__TAURI__ when withGlobalTauri is enabled.
    assert_eq!(config["app"]["withGlobalTauri"], true);

    let window = &config["app"]["windows"][0];
    assert_eq!(window["label"], "main");
    assert_eq!(config["build"]["frontendDist"], "../web");
}

#[test]
fn tauri_csp_is_restrictive_local_only_and_allows_tauri_ipc() {
    let raw = fs::read_to_string(manifest_dir().join("tauri.conf.json")).unwrap();
    let config: Value = serde_json::from_str(&raw).unwrap();
    let csp = config["app"]["security"]["csp"]
        .as_str()
        .expect("CSP must be configured, not null");

    let directives: Vec<(String, String)> = csp
        .split(';')
        .filter_map(|part| {
            let part = part.trim();
            if part.is_empty() {
                return None;
            }
            let (name, value) = part.split_once(' ')?;
            Some((name.to_string(), value.to_string()))
        })
        .collect();
    let directive = |name: &str| -> String {
        directives
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
            .unwrap_or_else(|| panic!("missing CSP directive {name}"))
    };

    // Local assets only; no external web origins and no unsafe script/style.
    assert_eq!(directive("default-src"), "'self'");
    assert_eq!(directive("script-src"), "'self'");
    assert_eq!(directive("style-src"), "'self'");
    assert_eq!(directive("img-src"), "'self' data:");
    assert_eq!(directive("font-src"), "'self'");
    assert_eq!(directive("object-src"), "'none'");
    assert_eq!(directive("frame-src"), "'none'");
    assert_eq!(directive("worker-src"), "'none'");
    assert_eq!(directive("base-uri"), "'none'");
    assert_eq!(directive("form-action"), "'self'");

    // Tauri custom-protocol IPC (and postMessage fallback) only.
    assert_eq!(
        directive("connect-src"),
        "ipc: http://ipc.localhost"
    );
    assert!(!csp.contains("'unsafe-inline'"), "{csp}");
    assert!(!csp.contains("'unsafe-eval'"), "{csp}");
    assert!(!csp.contains("https://"), "{csp}");
    assert!(!csp.contains("wss://"), "{csp}");
    // The only http origin allowed is Tauri's local IPC host.
    for token in csp.split_whitespace() {
        let token = token.trim_end_matches(';');
        if token.starts_with("http://") && token != "http://ipc.localhost" {
            panic!("external http origin in CSP: {token}");
        }
    }
}

#[test]
fn seal_now_command_does_not_exit_or_require_app_handle() {
    let commands = include_str!("../src/commands.rs");
    assert!(!commands.contains("AppHandle"), "journal command must not need AppHandle");
    assert!(!commands.contains("app.exit"), "seal_now must not close the app");
    assert!(!commands.contains(".exit("), "no process exit call in commands.rs");
    assert!(commands.contains("pub async fn journal"));
}

#[test]
fn docs_describe_seal_returning_to_reader_instead_of_closing() {
    let readme = include_str!("../../README.md");
    let bridge = include_str!("../../web/bridge.md");
    assert!(!readme.contains("app.exit"), "README must not document closing on seal");
    assert!(!readme.contains("without exiting"), "README must describe returning to reader");
    assert!(readme.contains("vuelve a la lectura") || readme.contains("volver a la lectura"));
    assert!(!bridge.contains("process exits"), "bridge contract must not say process exits");
    assert!(!bridge.contains("app.exit"), "bridge contract must not mention app.exit");
    assert!(bridge.contains("does not close"));
}
