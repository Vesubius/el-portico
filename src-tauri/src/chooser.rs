use crate::error::{AppError, Result};
use std::path::PathBuf;

/// Native recovery-file picker. Implementations must only be invoked from the
/// explicit `choose_recovery_file` action and return a path chosen by the user;
/// renderer input is never accepted as a path.
pub trait RecoveryFileChooser: Send + Sync {
    fn choose_recovery_file(&self) -> Result<Option<PathBuf>>;
}

/// The Linux desktop build invokes a single native open-file dialog. No shell,
/// renderer-supplied arguments, file contents, or filesystem bridge.
#[cfg(target_os = "linux")]
pub struct DesktopChooser;

#[cfg(target_os = "linux")]
impl RecoveryFileChooser for DesktopChooser {
    fn choose_recovery_file(&self) -> Result<Option<PathBuf>> {
        use std::process::{Command, Stdio};
        let failed = || AppError::new("file_chooser_failed", "No se pudo elegir el archivo. Podés ingresar el código a mano.");
        let output = Command::new("/usr/bin/zenity")
            .args(["--file-selection", "--title=Elegí tu archivo de recuperación"])
            .stdin(Stdio::null()).stderr(Stdio::null()).output()
            .map_err(|_| AppError::new("file_chooser_unavailable", "Selector no disponible. Podés ingresar el código a mano."))?;
        match output.status.code() {
            Some(0) => {
                let text = std::str::from_utf8(&output.stdout).map_err(|_| failed())?;
                Ok(Some(PathBuf::from(text.strip_suffix('\n').unwrap_or(text))))
            }
            Some(1) => Ok(None),
            _ => Err(failed()),
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub use UnsupportedFileChooser as DesktopChooser;

/// Safe fallback used by tests or platforms without a native chooser.
pub struct UnsupportedFileChooser;

impl RecoveryFileChooser for UnsupportedFileChooser {
    fn choose_recovery_file(&self) -> Result<Option<PathBuf>> {
        Err(AppError::new(
            "file_chooser_unavailable",
            "El selector nativo de archivos no está disponible en esta plataforma.",
        ))
    }
}
