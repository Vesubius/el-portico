use crate::error::AppError;
use crate::service::JournalService;
use serde_json::Value;
use std::sync::Arc;

/// The single bridge command used by the web UI:
///   invoke("journal", { action, payload })
///
/// Every mutation returns `{}` unless the contract names response fields;
/// the frontend refetches `state` after mutations. `seal_now` resolves after
/// the backend reports a successful durable seal and draft clear; it never
/// closes the application, and the frontend returns to the reader view.
#[tauri::command]
pub async fn journal(
    state: tauri::State<'_, Arc<JournalService>>,
    action: String,
    payload: Option<Value>,
) -> Result<Value, AppError> {
    let service = state.inner().clone();
    let payload = payload.unwrap_or(Value::Null);
    tauri::async_runtime::spawn_blocking(move || service.handle(&action, payload))
        .await
        .map_err(|_| AppError::new("internal_error", "No se pudo ejecutar la acción."))?
}
