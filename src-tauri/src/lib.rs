pub mod auth;
pub mod chooser;
pub mod commands;
pub mod crypto;
pub mod error;
pub mod firestore;
pub mod model;
pub mod service;
pub mod storage;
pub mod transport;

use crate::auth::FirebaseConfig;
use crate::error::Result;
use crate::service::JournalService;
use crate::storage::Storage;
use crate::transport::ReqwestTransport;
use std::path::PathBuf;
use std::sync::Arc;

/// Build the production service rooted at the platform app-data directory.
pub fn create_service(data_dir: PathBuf) -> Result<Arc<JournalService>> {
    let storage = Storage::new(data_dir.join("accounts"));
    let transport = Arc::new(ReqwestTransport::new()?);
    let config = FirebaseConfig::from_env();
    Ok(Arc::new(JournalService::with_chooser(
        storage, transport, config, Arc::new(chooser::DesktopChooser),
    )))
}
