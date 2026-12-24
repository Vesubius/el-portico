use crate::error::{AppError, Result};
use crate::storage::Storage;
use crate::transport::{HttpTransport, RequestBody};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};

const DEFAULT_AUTH_BASE: &str = "https://identitytoolkit.googleapis.com/v1";
const DEFAULT_TOKEN_URL: &str = "https://securetoken.googleapis.com/v1/token";
const DEFAULT_FIRESTORE_BASE: &str = "https://firestore.googleapis.com/v1";
const DEFAULT_EXPIRES_IN_SECONDS: u64 = 3600;

/// Bundled public Firebase web client configuration for distribution.
/// These are public web client identifiers (not admin credentials or private
/// keys); environment variables override them for isolated tests/emulators.
pub const DEFAULT_FIREBASE_PROJECT_ID: &str = "el-portico-e82a0";
pub const DEFAULT_FIREBASE_API_KEY: &str = "AIzaSyDqrR3nEThWUfLL742KjVL-UxFxQ92UCr8";

#[derive(Clone, Debug)]
pub struct FirebaseConfig {
    pub api_key: String,
    pub project_id: String,
    pub auth_base: String,
    pub token_url: String,
    pub firestore_base: String,
}

impl FirebaseConfig {
    pub fn from_env() -> Self {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    /// Resolve configuration from an injectable lookup function. Production
    /// uses `from_env`; tests use this to verify bundled defaults and isolated
    /// overrides without touching process env or contacting Firebase.
    pub fn from_lookup<F>(lookup: F) -> Self
    where
        F: Fn(&str) -> Option<String>,
    {
        let read = |key: &str| {
            lookup(key)
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        };
        let api_key =
            read("EL_PORTICO_FIREBASE_API_KEY").unwrap_or_else(|| DEFAULT_FIREBASE_API_KEY.to_string());
        let project_id = read("EL_PORTICO_FIREBASE_PROJECT_ID")
            .unwrap_or_else(|| DEFAULT_FIREBASE_PROJECT_ID.to_string());

        let auth_emulator = read("EL_PORTICO_FIREBASE_AUTH_EMULATOR_HOST");
        let firestore_emulator = read("EL_PORTICO_FIRESTORE_EMULATOR_HOST");

        let auth_base = read("EL_PORTICO_FIREBASE_AUTH_BASE_URL").unwrap_or_else(|| {
            match &auth_emulator {
                Some(host) => format!("http://{host}/identitytoolkit.googleapis.com/v1"),
                None => DEFAULT_AUTH_BASE.to_string(),
            }
        });

        let token_url = read("EL_PORTICO_FIREBASE_TOKEN_URL").unwrap_or_else(|| {
            match &auth_emulator {
                Some(host) => format!("http://{host}/securetoken.googleapis.com/v1/token"),
                None => DEFAULT_TOKEN_URL.to_string(),
            }
        });

        let firestore_base = read("EL_PORTICO_FIRESTORE_BASE_URL").unwrap_or_else(|| {
            match &firestore_emulator {
                Some(host) => format!("http://{host}/v1"),
                None => DEFAULT_FIRESTORE_BASE.to_string(),
            }
        });

        Self {
            api_key,
            project_id,
            auth_base: auth_base.trim_end_matches('/').to_string(),
            token_url: token_url.trim_end_matches('/').to_string(),
            firestore_base: firestore_base.trim_end_matches('/').to_string(),
        }
    }

    pub fn new(
        api_key: impl Into<String>,
        project_id: impl Into<String>,
        auth_base: impl Into<String>,
        token_url: impl Into<String>,
        firestore_base: impl Into<String>,
    ) -> Self {
        Self {
            api_key: api_key.into(),
            project_id: project_id.into(),
            auth_base: auth_base.into().trim_end_matches('/').to_string(),
            token_url: token_url.into().trim_end_matches('/').to_string(),
            firestore_base: firestore_base.into().trim_end_matches('/').to_string(),
        }
    }

    pub fn is_configured(&self) -> bool {
        !self.api_key.is_empty() && !self.project_id.is_empty()
    }
}

#[derive(Clone, Debug)]
pub struct AuthSession {
    pub uid: String,
    pub email: Option<String>,
    pub id_token: String,
    pub refresh_token: String,
    pub expires_at: Instant,
}

impl AuthSession {
    pub fn is_near_expiry(&self) -> bool {
        Instant::now() + Duration::from_secs(60) >= self.expires_at
    }
}

pub struct AuthClient {
    transport: Arc<dyn HttpTransport>,
    config: FirebaseConfig,
}

impl AuthClient {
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

    pub fn sign_up(&self, email: &str, password: &str) -> Result<AuthSession> {
        self.ensure_configured()?;
        let url = format!(
            "{}/accounts:signUp?key={}",
            self.config.auth_base, self.config.api_key
        );
        self.send_credentials(&url, email, password)
    }

    pub fn sign_in(&self, email: &str, password: &str) -> Result<AuthSession> {
        self.ensure_configured()?;
        let url = format!(
            "{}/accounts:signInWithPassword?key={}",
            self.config.auth_base, self.config.api_key
        );
        self.send_credentials(&url, email, password)
    }

    fn send_credentials(&self, url: &str, email: &str, password: &str) -> Result<AuthSession> {
        let body = json!({
            "email": email,
            "password": password,
            "returnSecureToken": true
        });
        let response = self
            .transport
            .request("POST", url, None, Some(RequestBody::Json(body)))?;
        if response.status != 200 {
            return Err(map_auth_error(response.status, &response.body));
        }
        parse_auth_response(&response.body, None)
    }

    pub fn refresh(&self, refresh_token: &str, email: Option<&str>) -> Result<AuthSession> {
        self.ensure_configured()?;
        let url = format!("{}?key={}", self.config.token_url, self.config.api_key);
        let body = RequestBody::Form(vec![
            ("grant_type".into(), "refresh_token".into()),
            ("refresh_token".into(), refresh_token.into()),
        ]);
        let response = self.transport.request("POST", &url, None, Some(body))?;
        if response.status != 200 {
            return Err(map_auth_error(response.status, &response.body));
        }
        parse_auth_response(&response.body, email.map(|e| e.to_string()))
    }
}

fn parse_auth_response(value: &Value, email_fallback: Option<String>) -> Result<AuthSession> {
    let id_token = value
        .get("idToken")
        .or_else(|| value.get("id_token"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(auth_failed)?;
    let refresh_token = value
        .get("refreshToken")
        .or_else(|| value.get("refresh_token"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(auth_failed)?;
    let uid = value
        .get("localId")
        .or_else(|| value.get("user_id"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(auth_failed)?;
    if !Storage::is_valid_uid(uid) {
        return Err(AppError::new(
            "auth_failed",
            "Firebase devolvió un identificador de cuenta no válido.",
        ));
    }
    let email = value
        .get("email")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or(email_fallback);
    let expires_in = value
        .get("expiresIn")
        .or_else(|| value.get("expires_in"))
        .and_then(|v| {
            v.as_str()
                .and_then(|s| s.parse::<u64>().ok())
                .or_else(|| v.as_u64())
        })
        .unwrap_or(DEFAULT_EXPIRES_IN_SECONDS);
    Ok(AuthSession {
        uid: uid.to_string(),
        email,
        id_token: id_token.to_string(),
        refresh_token: refresh_token.to_string(),
        expires_at: Instant::now() + Duration::from_secs(expires_in.max(1)),
    })
}

fn auth_failed() -> AppError {
    AppError::new(
        "auth_failed",
        "No se pudo completar la autenticación con Firebase.",
    )
}

fn map_auth_error(status: u16, body: &Value) -> AppError {
    let message = body
        .get("error")
        .and_then(|e| e.get("message"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if message.contains("EMAIL_EXISTS") {
        AppError::new("auth_email_exists", "Ya existe una cuenta con ese correo.")
    } else if message.contains("INVALID_LOGIN_CREDENTIALS")
        || message.contains("INVALID_PASSWORD")
        || message.contains("EMAIL_NOT_FOUND")
        || message.contains("USER_DISABLED")
    {
        AppError::new(
            "auth_invalid_credentials",
            "Correo o contraseña incorrectos.",
        )
    } else if message.contains("WEAK_PASSWORD") {
        AppError::new(
            "auth_weak_password",
            "La contraseña es demasiado débil (mínimo 6 caracteres).",
        )
    } else if status == 429 {
        AppError::new(
            "auth_rate_limited",
            "Demasiados intentos. Esperá un momento y volvé a intentar.",
        )
    } else {
        AppError::new(
            "auth_failed",
            "No se pudo completar la autenticación con Firebase.",
        )
    }
}
