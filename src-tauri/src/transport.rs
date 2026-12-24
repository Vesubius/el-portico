use crate::error::{AppError, Result};
use serde_json::Value;
use std::time::Duration;

#[derive(Debug, Clone)]
pub enum RequestBody {
    Json(Value),
    Form(Vec<(String, String)>),
}

#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub body: Value,
}

/// Small abstraction over the two Firebase REST endpoints used by the backend.
/// Tests inject an in-memory implementation so no network or real Firebase
/// project is required; production uses the blocking reqwest/rustls client.
pub trait HttpTransport: Send + Sync {
    fn request(
        &self,
        method: &str,
        url: &str,
        bearer: Option<&str>,
        body: Option<RequestBody>,
    ) -> Result<HttpResponse>;
}

pub struct ReqwestTransport {
    client: reqwest::blocking::Client,
}

impl ReqwestTransport {
    pub fn new() -> Result<Self> {
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(20))
            .user_agent("el-portico/0.1")
            .build()
            .map_err(|_| {
                AppError::new(
                    "network_error",
                    "No se pudo inicializar el cliente HTTP seguro.",
                )
            })?;
        Ok(Self { client })
    }
}

impl HttpTransport for ReqwestTransport {
    fn request(
        &self,
        method: &str,
        url: &str,
        bearer: Option<&str>,
        body: Option<RequestBody>,
    ) -> Result<HttpResponse> {
        let http_method = reqwest::Method::from_bytes(method.as_bytes())
            .map_err(|_| AppError::new("network_error", "Método HTTP no válido."))?;
        let mut request = self.client.request(http_method, url);
        if let Some(token) = bearer {
            request = request.bearer_auth(token);
        }
        request = match body {
            Some(RequestBody::Json(value)) => request.json(&value),
            Some(RequestBody::Form(pairs)) => request.form(&pairs),
            None => request,
        };
        let response = request.send().map_err(|_| {
            AppError::new(
                "network_error",
                "No se pudo conectar con Firebase. Se conservaron los datos locales.",
            )
        })?;
        let status = response.status().as_u16();
        let bytes = response.bytes().map_err(|_| {
            AppError::new(
                "network_error",
                "La respuesta de Firebase se interrumpió. Se conservaron los datos locales.",
            )
        })?;
        let body = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap_or_else(|_| {
                let raw = String::from_utf8_lossy(&bytes);
                let preview: String = raw.chars().take(300).collect();
                serde_json::json!({ "raw": preview })
            })
        };
        Ok(HttpResponse { status, body })
    }
}

pub fn percent_encode_query(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push('%');
            out.push_str(&format!("{:02X}", byte));
        }
    }
    out
}
