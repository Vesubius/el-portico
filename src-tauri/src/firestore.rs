use crate::auth::FirebaseConfig;
use crate::error::{AppError, Result};
use crate::transport::{percent_encode_query, HttpTransport, RequestBody};
use serde_json::{json, Value};
use std::sync::Arc;

/// Minimal Firestore REST client. Every document payload is an opaque encrypted
/// envelope string; the profile document holds only `{"schema": 1}`.
pub struct FirestoreClient {
    transport: Arc<dyn HttpTransport>,
    config: FirebaseConfig,
}

impl FirestoreClient {
    pub fn new(transport: Arc<dyn HttpTransport>, config: FirebaseConfig) -> Self {
        Self { transport, config }
    }

    fn ensure_configured(&self) -> Result<()> {
        if !self.config.is_configured() {
            return Err(AppError::new(
                "firebase_not_configured",
                "Firebase no está configurado. Definí EL_PORTICO_FIREBASE_API_KEY y EL_PORTICO_FIREBASE_PROJECT_ID.",
            ));
        }
        Ok(())
    }

    fn project_base(&self) -> Result<String> {
        self.ensure_configured()?;
        Ok(format!(
            "{}/projects/{}/databases/(default)/documents",
            self.config.firestore_base, self.config.project_id
        ))
    }

    fn user_base(&self, uid: &str) -> Result<String> {
        Ok(format!("{}/users/{}", self.project_base()?, uid))
    }

    pub fn get_profile(&self, uid: &str, token: &str) -> Result<bool> {
        let url = format!("{}/users/{}", self.project_base()?, uid);
        let response = self
            .transport
            .request("GET", &url, Some(token), None)?;
        match response.status {
            200 => Ok(true),
            404 => Ok(false),
            401 | 403 => Err(auth_failed()),
            status => Err(firestore_status_error(status)),
        }
    }

    /// Create the per-user profile document. Returns an `account_exists` error
    /// if another device already claimed this Firebase account.
    pub fn create_profile(&self, uid: &str, token: &str) -> Result<()> {
        let url = format!(
            "{}/users?documentId={}",
            self.project_base()?,
            percent_encode_query(uid)
        );
        let body = json!({
            "fields": {
                "schema": { "integerValue": "1" }
            }
        });
        let response = self
            .transport
            .request("POST", &url, Some(token), Some(RequestBody::Json(body)))?;
        match response.status {
            200 => Ok(()),
            409 => Err(AppError::new(
                "account_exists",
                "Esta cuenta ya tiene una clave de recuperación. No se reemplazó.",
            )),
            401 | 403 => Err(auth_failed()),
            status => Err(firestore_status_error(status)),
        }
    }

    pub fn get_document_payload(
        &self,
        uid: &str,
        token: &str,
        relative_path: &str,
    ) -> Result<Option<String>> {
        let url = format!("{}/{}", self.user_base(uid)?, relative_path);
        let response = self.transport.request("GET", &url, Some(token), None)?;
        match response.status {
            200 => extract_payload(&response.body).map(Some),
            404 => Ok(None),
            401 | 403 => Err(auth_failed()),
            status => Err(firestore_status_error(status)),
        }
    }

    pub fn put_document_payload(
        &self,
        uid: &str,
        token: &str,
        relative_path: &str,
        payload: &str,
    ) -> Result<()> {
        let url = format!("{}/{}", self.user_base(uid)?, relative_path);
        let body = payload_document(payload);
        let response = self
            .transport
            .request("PATCH", &url, Some(token), Some(RequestBody::Json(body)))?;
        match response.status {
            200 | 201 => Ok(()),
            401 | 403 => Err(auth_failed()),
            status => Err(firestore_status_error(status)),
        }
    }

    /// Create-only write used for immutable journal entries. Returns false if
    /// the remote document already exists (never overwrites it).
    pub fn create_document_payload(
        &self,
        uid: &str,
        token: &str,
        collection: &str,
        doc_id: &str,
        payload: &str,
    ) -> Result<bool> {
        let url = format!(
            "{}/{}?documentId={}",
            self.user_base(uid)?,
            collection,
            percent_encode_query(doc_id)
        );
        let body = payload_document(payload);
        let response = self
            .transport
            .request("POST", &url, Some(token), Some(RequestBody::Json(body)))?;
        match response.status {
            200 | 201 => Ok(true),
            409 => Ok(false),
            401 | 403 => Err(auth_failed()),
            status => Err(firestore_status_error(status)),
        }
    }

    pub fn list_collection_payloads(
        &self,
        uid: &str,
        token: &str,
        collection: &str,
    ) -> Result<Vec<(String, String)>> {
        let mut results = Vec::new();
        let mut page_token: Option<String> = None;
        let base = format!("{}/{}", self.user_base(uid)?, collection);
        for _page in 0..1000 {
            let mut url = format!("{base}?pageSize=300");
            if let Some(token_value) = &page_token {
                url.push_str("&pageToken=");
                url.push_str(&percent_encode_query(token_value));
            }
            let response = self.transport.request("GET", &url, Some(token), None)?;
            match response.status {
                200 => {}
                404 => return Ok(results),
                401 | 403 => return Err(auth_failed()),
                status => return Err(firestore_status_error(status)),
            }
            if let Some(documents) = response.body.get("documents").and_then(Value::as_array) {
                for document in documents {
                    let name = document
                        .get("name")
                        .and_then(Value::as_str)
                        .ok_or_else(invalid_remote_data)?;
                    let doc_id = name
                        .rsplit('/')
                        .next()
                        .filter(|id| !id.is_empty())
                        .ok_or_else(invalid_remote_data)?;
                    let payload = extract_payload(document).map_err(|_| invalid_remote_data())?;
                    results.push((doc_id.to_string(), payload));
                }
            }
            page_token = response
                .body
                .get("nextPageToken")
                .and_then(Value::as_str)
                .filter(|t| !t.is_empty())
                .map(str::to_string);
            if page_token.is_none() {
                return Ok(results);
            }
        }
        Err(AppError::new(
            "firestore_error",
            "La colección remota tiene demasiadas páginas para sincronizar.",
        ))
    }
}

fn payload_document(payload: &str) -> Value {
    json!({
        "fields": {
            "payload": { "stringValue": payload }
        }
    })
}

fn extract_payload(document: &Value) -> Result<String> {
    document
        .get("fields")
        .and_then(|fields| fields.get("payload"))
        .and_then(|field| field.get("stringValue"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(invalid_remote_data)
}

fn invalid_remote_data() -> AppError {
    AppError::new(
        "invalid_remote_data",
        "Firestore devolvió un documento cifrado con un formato inválido.",
    )
}

fn auth_failed() -> AppError {
    AppError::new(
        "auth_failed",
        "Firebase rechazó la sesión. Volvé a iniciar sesión.",
    )
}

fn firestore_status_error(status: u16) -> AppError {
    AppError::new(
        "firestore_error",
        format!("Firestore respondió con estado {status}. Se conservaron los datos locales."),
    )
}
