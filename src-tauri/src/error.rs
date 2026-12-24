use serde::{Deserialize, Serialize};
use std::fmt;

/// Stable, serializable error returned by every journal action.
/// `code` is machine-readable; `message` is safe to show to the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppError {
    pub code: String,
    pub message: String,
}

impl AppError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for AppError {}

impl From<std::io::Error> for AppError {
    fn from(err: std::io::Error) -> Self {
        AppError::new(
            "storage_error",
            format!("No se pudo acceder al almacenamiento local ({})", err.kind()),
        )
    }
}

pub type Result<T> = std::result::Result<T, AppError>;
