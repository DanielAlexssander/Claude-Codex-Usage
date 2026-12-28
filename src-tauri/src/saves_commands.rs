//! Comandos da janela dos terminais sobre os conjuntos salvos (ver `recovery`).

use crate::hosted_commands::from_monitor;
use crate::recovery::{self, Recovery, ReopenedSet, SaveResult, SavedSet};
use crate::sessions::Terminals;
use crate::{blocking, focus, monitor};
use tauri::{AppHandle, Manager, WebviewWindow};

/// Roda fora da thread da interface e, com erro ou sem, avisa da lista como ficou.
async fn run<T: Send + 'static>(
    app: AppHandle,
    work: impl FnOnce(&AppHandle) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    blocking(move || {
        let result = work(&app);
        recovery::emit_saved(&app);
        // quem salvou pode ter lido os terminais depois de a janela ser fechada
        app.state::<Terminals>().stop_if_closed(app.get_webview_window(monitor::MONITOR).is_some());
        result
    })
    .await?
}

#[tauri::command]
pub async fn get_saved_terminals(app: AppHandle, window: WebviewWindow) -> Result<Vec<SavedSet>, String> {
    from_monitor(&window)?;
    blocking(move || app.state::<Recovery>().saved_sets()).await?
}

#[tauri::command]
pub async fn save_terminals(app: AppHandle, window: WebviewWindow, name: Option<String>) -> Result<SaveResult, String> {
    from_monitor(&window)?;
    run(app, move |app| app.state::<Recovery>().save_now(&app.state::<Terminals>(), name)).await
}

#[tauri::command]
pub async fn save_and_close_terminals(
    app: AppHandle,
    window: WebviewWindow,
    name: Option<String>,
    force: bool,
) -> Result<SaveResult, String> {
    from_monitor(&window)?;
    run(app, move |app| {
        let result = app.state::<Recovery>().save_and_close_all(&app.state::<Terminals>(), name, force);
        recovery::emit(app);
        result
    })
    .await
}

#[tauri::command]
pub async fn reopen_saved_terminals(
    app: AppHandle,
    window: WebviewWindow,
    id: String,
    index: Option<usize>,
) -> Result<ReopenedSet, String> {
    from_monitor(&window)?;
    run(app, move |app| {
        let reopen = || app.state::<Recovery>().reopen_saved(&id, index);
        let result = focus::stay_on_monitor(app, reopen, |r| r.as_ref().map_or(0, |set| set.opened));
        // o que abriu sai dos perdidos
        recovery::emit(app);
        result
    })
    .await
}

#[tauri::command]
pub async fn rename_saved_terminals(
    app: AppHandle,
    window: WebviewWindow,
    id: String,
    name: Option<String>,
) -> Result<(), String> {
    from_monitor(&window)?;
    run(app, move |app| app.state::<Recovery>().rename_saved(&id, name)).await
}

#[tauri::command]
pub async fn delete_saved_terminals(app: AppHandle, window: WebviewWindow, id: String) -> Result<(), String> {
    from_monitor(&window)?;
    run(app, move |app| app.state::<Recovery>().delete_saved(&id)).await
}
