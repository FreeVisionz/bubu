use std::sync::Arc;

use tauri::{AppHandle, Manager, State};

use crate::backend::{AppEntry, AppKind};
use crate::config::Settings;
use crate::state::{AppState, ImportOutcome, LibrarySummary, StateDto};

type Shared = Arc<AppState>;

fn shared(app: &AppHandle) -> Shared {
    app.state::<Shared>().inner().clone()
}

#[tauri::command]
pub fn get_state(state: State<'_, Shared>) -> StateDto {
    state.state_dto()
}

#[tauri::command]
pub async fn play_sound(app: AppHandle, id: String) -> Result<(), String> {
    let state = shared(&app);
    // A cold clip decodes on this blocking worker, never on Tauri's main thread.
    tauri::async_runtime::spawn_blocking(move || state.play_sound(&id))
        .await
        .map_err(|e| format!("playback task failed: {e}"))?
}

#[tauri::command]
pub fn stop_sound(state: State<'_, Shared>, id: String) {
    state.stop_sound(&id);
}

#[tauri::command]
pub fn stop_all(state: State<'_, Shared>) {
    state.stop_all();
}

#[tauri::command]
pub fn set_volumes(state: State<'_, Shared>, local: u8, remote: u8) {
    state.set_volumes(local, remote);
}

#[tauri::command]
pub async fn update_settings(app: AppHandle, settings: Settings) -> Result<(), String> {
    let state = shared(&app);
    tauri::async_runtime::spawn_blocking(move || state.update_settings(settings))
        .await
        .map_err(|e| format!("settings task failed: {e}"))?
}

#[tauri::command]
pub fn bind_sound_key(
    state: State<'_, Shared>,
    id: String,
    code: Option<String>,
) -> Result<(), String> {
    state.bind_sound_key(&id, code)
}

#[tauri::command]
pub fn bind_stop_key(state: State<'_, Shared>, code: Option<String>) -> Result<(), String> {
    state.bind_stop_key(code)
}

#[tauri::command]
pub async fn import_files(
    app: AppHandle,
    paths: Vec<String>,
) -> Result<Vec<ImportOutcome>, String> {
    let state = shared(&app);
    tauri::async_runtime::spawn_blocking(move || state.import_files(&paths))
        .await
        .map_err(|e| format!("import task failed: {e}"))
}

#[tauri::command]
pub async fn remove_sound(app: AppHandle, id: String) -> Result<(), String> {
    let state = shared(&app);
    tauri::async_runtime::spawn_blocking(move || state.remove_sound(&id))
        .await
        .map_err(|e| format!("remove task failed: {e}"))?
}

#[tauri::command]
pub async fn list_apps(app: AppHandle) -> Result<Vec<AppEntry>, String> {
    let state = shared(&app);
    tauri::async_runtime::spawn_blocking(move || state.list_apps())
        .await
        .map_err(|e| format!("app scan failed: {e}"))
}

#[tauri::command]
pub async fn attach_app(
    app: AppHandle,
    id: String,
    kind: AppKind,
    attach: bool,
) -> Result<Vec<AppEntry>, String> {
    let state = shared(&app);
    tauri::async_runtime::spawn_blocking(move || state.attach_app(&id, kind, attach))
        .await
        .map_err(|e| format!("attach task failed: {e}"))?
}

#[tauri::command]
pub async fn import_folder(app: AppHandle, path: String) -> Result<Vec<ImportOutcome>, String> {
    let state = shared(&app);
    tauri::async_runtime::spawn_blocking(move || state.import_folder(&path))
        .await
        .map_err(|e| format!("folder import task failed: {e}"))?
}

#[tauri::command]
pub async fn refresh_library(app: AppHandle) -> Result<LibrarySummary, String> {
    let state = shared(&app);
    tauri::async_runtime::spawn_blocking(move || state.refresh_library())
        .await
        .map_err(|e| format!("library refresh task failed: {e}"))?
}

#[tauri::command]
pub async fn clear_library(app: AppHandle) -> Result<usize, String> {
    let state = shared(&app);
    tauri::async_runtime::spawn_blocking(move || state.clear_library())
        .await
        .map_err(|e| format!("library clear task failed: {e}"))?
}

#[tauri::command]
pub async fn export_debug(app: AppHandle, path: String) -> Result<(), String> {
    let state = shared(&app);
    tauri::async_runtime::spawn_blocking(move || state.export_debug(&path))
        .await
        .map_err(|e| format!("export task failed: {e}"))?
}

#[tauri::command]
pub fn restart_app(app: AppHandle) {
    // request_restart runs cleanup + RunEvent::Exit (backend shutdown) before
    // re-executing the binary, so the new backend preference takes effect.
    app.request_restart();
}
