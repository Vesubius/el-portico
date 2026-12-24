use crate::error::AppError;
use crate::service::JournalService;
use serde_json::Value;
use std::sync::Arc;

/// The single bridge command used by the web UI:
///   invoke("journal", { action, payload })
///
/// Every mutation returns `{}` unless the contract names response fields;
/// the frontend refetches `state` after mutations. `seal_now` exits the app
/// only after the backend reports a successful durable seal.
#[tauri::command]
pub async fn journal(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<JournalService>>,
    action: String,
    payload: Option<Value>,
) -> Result<Value, AppError> {
    let service = state.inner().clone();
    let action_for_task = action.clone();
    let payload = payload.unwrap_or(Value::Null);
    let result = tauri::async_runtime::spawn_blocking(move || {
        service.handle(&action_for_task, payload)
    })
    .await
    .map_err(|_| AppError::new("internal_error", "No se pudo ejecutar la acción."))?;

    if result.is_ok() && action == "seal_now" {
        app.exit(0);
    }
    result
}
