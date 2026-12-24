#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use tauri::Manager;

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let data_dir = app
                .path()
                .app_data_dir()
                .map_err(|err| format!("no se pudo resolver app_data_dir: {err}"))?;
            let service = el_portico_lib::create_service(data_dir)
                .map_err(|err| format!("no se pudo iniciar el backend: {err}"))?;
            app.manage(service);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![el_portico_lib::commands::journal])
        .run(tauri::generate_context!())
        .expect("error al iniciar El pórtico");
}
