// En Windows oculta la consola negra detrás de la ventana Tauri v2.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod engine;
mod winhttp;

use engine::{EngineManager, EngineStatus, UpdateCheckResult};
use std::sync::Arc;
use tauri::{AppHandle, Manager, RunEvent, State, WindowEvent};

struct AppState {
    engine: Arc<EngineManager>,
}

#[tauri::command]
fn get_engine_status(state: State<'_, AppState>) -> EngineStatus {
    state.engine.status()
}

#[tauri::command]
fn set_offline_mode(offline: bool, state: State<'_, AppState>) -> Result<EngineStatus, String> {
    state.engine.set_offline_mode(offline)
}

#[tauri::command]
async fn start_studio_engine(state: State<'_, AppState>) -> Result<String, String> {
    let eng = Arc::clone(&state.engine);
    tauri::async_runtime::spawn_blocking(move || eng.start_studio())
        .await
        .map_err(|e| format!("Error interno de tarea: {e}"))?
}

#[tauri::command]
async fn install_engine_zip(
    zip_path: String,
    expected_sha256: Option<String>,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<EngineStatus, String> {
    let eng = Arc::clone(&state.engine);
    tauri::async_runtime::spawn_blocking(move || {
        eng.install_from_local_zip(&zip_path, expected_sha256.as_deref(), &app)
    })
    .await
    .map_err(|e| format!("Error interno de tarea: {e}"))?
}

#[tauri::command]
async fn download_and_install_engine(
    manifest_url: Option<String>,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<EngineStatus, String> {
    let eng = Arc::clone(&state.engine);
    tauri::async_runtime::spawn_blocking(move || {
        eng.download_and_install_engine(manifest_url.as_deref(), &app)
    })
    .await
    .map_err(|e| format!("Error interno de tarea: {e}"))?
}

#[tauri::command]
async fn check_for_updates(
    manifest_url: Option<String>,
    state: State<'_, AppState>,
) -> Result<UpdateCheckResult, String> {
    let eng = Arc::clone(&state.engine);
    tauri::async_runtime::spawn_blocking(move || eng.check_updates(manifest_url.as_deref()))
        .await
        .map_err(|e| format!("Error interno de tarea: {e}"))?
}

#[tauri::command]
fn get_saved_prefs() -> serde_json::Value {
    EngineManager::load_saved_prefs()
}

#[tauri::command]
async fn reset_app(
    mode: String,
    state: State<'_, AppState>,
) -> Result<serde_json::Value, String> {
    let eng = Arc::clone(&state.engine);
    tauri::async_runtime::spawn_blocking(move || eng.reset_app(&mode))
        .await
        .map_err(|e| format!("Error interno de tarea: {e}"))?
}

#[tauri::command]
async fn install_desktop_update(
    app: AppHandle,
    manifest_url: Option<String>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let eng = Arc::clone(&state.engine);
    tauri::async_runtime::spawn_blocking(move || {
        eng.download_and_run_desktop_update(&app, manifest_url.as_deref())
    })
    .await
    .map_err(|e| format!("Error interno de tarea: {e}"))?
}

fn main() {
    let engine = Arc::new(EngineManager::default());
    let engine_for_events = Arc::clone(&engine);

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState { engine })
        .invoke_handler(tauri::generate_handler![
            get_engine_status,
            set_offline_mode,
            start_studio_engine,
            install_engine_zip,
            download_and_install_engine,
            check_for_updates,
            get_saved_prefs,
            reset_app,
            install_desktop_update,
        ])
        .on_window_event(move |_window, event| {
            if matches!(event, WindowEvent::CloseRequested { .. } | WindowEvent::Destroyed) {
                engine_for_events.stop_engine();
            }
        })
        .build(tauri::generate_context!())
        .expect("error iniciando SonoraSync Desktop");

    let engine_on_exit = app.state::<AppState>().engine.clone();
    app.run(move |_app_handle, event| {
        if matches!(event, RunEvent::Exit | RunEvent::ExitRequested { .. }) {
            engine_on_exit.stop_engine();
        }
    });
}
