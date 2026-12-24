use el_portico_lib::transport::{HttpTransport, ReqwestTransport, RequestBody};
use serde_json::json;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

fn read_http_request(stream: &mut TcpStream) -> String {
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut data = Vec::new();
    let mut buf = [0u8; 1024];
    loop {
        let n = stream.read(&mut buf).unwrap_or(0);
        if n == 0 {
            break;
        }
        data.extend_from_slice(&buf[..n]);
        let text = String::from_utf8_lossy(&data).to_string();
        if let Some((headers, body)) = text.split_once("\r\n\r\n") {
            let length = headers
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
            if body.len() >= length {
                break;
            }
        }
    }
    String::from_utf8_lossy(&data).to_string()
}

fn one_shot_server(response_body: &'static str) -> (String, mpsc::Receiver<String>, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (tx, rx) = mpsc::channel();
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let request = read_http_request(&mut stream);
        let _ = tx.send(request);
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            response_body.len(),
            response_body
        );
        stream.write_all(response.as_bytes()).unwrap();
        let _ = stream.flush();
    });
    (format!("http://{addr}/endpoint"), rx, handle)
}

#[test]
fn reqwest_transport_sends_json_with_bearer_and_parses_json() {
    let (url, rx, handle) = one_shot_server(r#"{"ok":true,"value":"sí"}"#);
    let transport = ReqwestTransport::new().unwrap();
    let response = transport
        .request(
            "POST",
            &url,
            Some("id-token-123"),
            Some(RequestBody::Json(json!({"email": "a@example.com", "n": 1}))),
        )
        .unwrap();
    assert_eq!(response.status, 200);
    assert_eq!(response.body["ok"], true);
    assert_eq!(response.body["value"], "sí");

    let raw = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    handle.join().unwrap();
    assert!(raw.starts_with("POST /endpoint "), "{raw}");
    assert!(
        raw.to_ascii_lowercase()
            .contains("authorization: bearer id-token-123"),
        "{raw}"
    );
    assert!(raw.contains("{\"email\":\"a@example.com\",\"n\":1}"), "{raw}");
}

#[test]
fn reqwest_transport_encodes_form_body_for_token_refresh() {
    let (url, rx, handle) = one_shot_server(r#"{"id_token":"t"}"#);
    let transport = ReqwestTransport::new().unwrap();
    let response = transport
        .request(
            "POST",
            &url,
            None,
            Some(RequestBody::Form(vec![
                ("grant_type".into(), "refresh_token".into()),
                ("refresh_token".into(), "refresh-uid-1".into()),
            ])),
        )
        .unwrap();
    assert_eq!(response.status, 200);
    let raw = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    handle.join().unwrap();
    assert!(raw.contains("grant_type=refresh_token"), "{raw}");
    assert!(raw.contains("refresh_token=refresh-uid-1"), "{raw}");
}
