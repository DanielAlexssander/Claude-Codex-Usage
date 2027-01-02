mod adopt;
mod api;
mod binaries;
mod cli;
mod closing;
mod codex;
mod console;
mod console_input;
mod context_menu;
mod credentials;
mod focus;
mod hosted;
mod hosted_commands;
mod intercept;
mod island;
mod legacy;
mod local_stats;
mod menu_extension;
mod monitor;
mod packed;
mod poller;
mod presentation;
mod recover_window;
mod recovery;
mod renew;
mod saves_commands;
mod screen_reader;
mod screen_rules;
mod sessions;
mod settings;
mod startup;
mod state;
mod status;
mod system_dir;
mod terminal;
mod tray;
mod updates;
mod windows;

use serde::Serialize;
use settings::Settings;
use state::{AppState, Snapshot};
use tauri::{AppHandle, Emitter, Manager, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct SettingsPayload {
    #[serde(flatten)]
    settings: Settings,
    autostart: bool,
    pinned: bool,
    platform: &'static str,
    /// combinação do atalho global e se o registro falhou (combinação já usada por outro app)
    shortcut_keys: &'static str,
    shortcut_failed: bool,
    provider_shortcut_failed: bool,
    profile_shortcut_failed: bool,
    /// "Abrir com IA" no botão direito: o que está ligado (sempre "off" nos outros sistemas)
    context_menu: context_menu::MenuState,
    /// este executável pode instalar a extensão do Windows 11
    context_menu_extension: bool,
    /// este executável traz os comandos claude e codex interceptados, e se a última mudança deles falhou
    intercept_available: bool,
    intercept_failed: bool,
}

fn settings_payload(app: &AppHandle) -> SettingsPayload {
    let st = app.state::<AppState>();
    let settings = st.settings.lock().unwrap().clone();
    SettingsPayload {
        settings,
        autostart: app.autolaunch().is_enabled().unwrap_or(false),
        pinned: st.pinned.load(std::sync::atomic::Ordering::Relaxed),
        platform: std::env::consts::OS,
        shortcut_keys: presentation::SHORTCUT,
        shortcut_failed: presentation::SHORTCUT_FAILED.load(std::sync::atomic::Ordering::Relaxed),
        profile_shortcut_failed: presentation::PROFILE_SHORTCUT_FAILED.load(std::sync::atomic::Ordering::Relaxed),
        provider_shortcut_failed: presentation::PROVIDER_SHORTCUT_FAILED.load(std::sync::atomic::Ordering::Relaxed),
        context_menu: context_menu::current_state(),
        context_menu_extension: menu_extension::available(),
        intercept_available: intercept::available(),
        intercept_failed: intercept::FAILED.load(std::sync::atomic::Ordering::Relaxed),
    }
}

pub(crate) fn emit_settings(app: &AppHandle) {
    let _ = app.emit("settings", settings_payload(app));
}

// ---------------- comandos chamados pelo front-end ----------------

#[tauri::command]
fn get_snapshot(state: tauri::State<'_, AppState>) -> Snapshot {
    state.snapshot.lock().unwrap().clone()
}

#[tauri::command]
fn refresh_now(app: AppHandle) {
    tray::request_refresh(&app);
}

#[tauri::command]
fn get_settings(app: AppHandle) -> SettingsPayload {
    settings_payload(&app)
}

#[tauri::command]
fn update_settings(app: AppHandle, settings: Settings) -> SettingsPayload {
    let st = app.state::<AppState>();
    let new = settings.sanitized();
    let (widget_changed, interval_changed, intercept_changed, updates_changed, visible) = {
        let mut cur = st.settings.lock().unwrap();
        // trocar o estilo (círculo/ilha) ou a borda da ilha reposiciona e redimensiona a janela
        let wc = cur.widget_visible != new.widget_visible
            || cur.widget_style != new.widget_style
            || cur.island_edge != new.island_edge;
        let ic = cur.refresh_secs != new.refresh_secs || cur.service_status != new.service_status;
        let intercept = cur.intercept_commands != new.intercept_commands;
        let updates = cur.update_check != new.update_check || cur.auto_update != new.auto_update;
        let pos = cur.widget_pos; // posição é controlada pelo arrasto, não pelo front
        *cur = Settings { widget_pos: pos, initialized: true, ..new };
        (wc, ic, intercept, updates, cur.widget_visible)
    };
    st.save_settings_now();
    if widget_changed {
        windows::set_widget_visible(&app, visible);
    }
    presentation::apply(&app);
    if intercept_changed {
        apply_intercept(app.clone());
    }
    if interval_changed {
        st.wake.notify_one();
    }
    if updates_changed {
        app.state::<updates::Updates>().wake();
    }
    tray::sync_checks(&app);
    emit_settings(&app);
    settings_payload(&app)
}

/// Instala ou remove os comandos `claude` e `codex` interceptados, sem segurar a interface.
fn apply_intercept(app: AppHandle) {
    if DEV_BUILD {
        diag_log("build de desenvolvimento: os comandos claude e codex não são instalados");
        return;
    }
    tauri::async_runtime::spawn_blocking(move || {
        let enabled = app.state::<AppState>().settings.lock().unwrap().intercept_commands;
        intercept::apply(enabled);
        emit_settings(&app);
    });
}

/// Build de desenvolvimento (`npm run tauri dev`): carrega a interface do servidor do Vite em
/// localhost:1420, que não existe quando o Windows inicia. Esse executável nunca pode ficar
/// registrado para iniciar com o sistema — senão abre "localhost se recusou a se conectar".
pub(crate) const DEV_BUILD: bool = cfg!(debug_assertions);

/// Liga/desliga o "iniciar com o sistema" apontando para ESTE executável.
pub(crate) fn apply_autostart(app: &AppHandle, enabled: bool) {
    if DEV_BUILD && enabled {
        diag_log("build de desenvolvimento: \"iniciar com o sistema\" não é registrado (só no .exe de release)");
        return;
    }
    let al = app.autolaunch();
    let res = if enabled { al.enable() } else { al.disable() };
    if let Err(e) = res {
        diag_log(&format!("iniciar com o sistema ({enabled}): {e}"));
    }
}

#[tauri::command]
fn set_autostart(app: AppHandle, enabled: bool) -> SettingsPayload {
    apply_autostart(&app, enabled);
    tray::sync_checks(&app);
    emit_settings(&app);
    settings_payload(&app)
}

/// Liga/desliga o "Abrir com IA" no botão direito de pastas. Instalar a extensão leva alguns
/// segundos e pode esperar o UAC: roda fora da thread da interface.
#[tauri::command]
async fn set_context_menu(app: AppHandle, enabled: bool) -> Result<SettingsPayload, String> {
    let result = tauri::async_runtime::spawn_blocking(move || {
        context_menu::set_menu(&context_menu::SystemMenus, enabled)
    })
    .await
    .map_err(|e| {
        diag_log(&format!("menu do botão direito: {e}"));
        "Não foi possível mudar o menu do botão direito.".to_string()
    })?;
    // mesmo com erro o estado pode ter mudado (a extensão falhou e ficou o menu de registro)
    emit_settings(&app);
    result.inspect_err(|e| diag_log(e))?;
    Ok(settings_payload(&app))
}

#[tauri::command]
fn set_pinned(app: AppHandle, pinned: bool) {
    app.state::<AppState>().pinned.store(pinned, std::sync::atomic::Ordering::Relaxed);
    emit_settings(&app);
}

#[tauri::command]
fn toggle_provider(app: AppHandle) {
    let st = app.state::<AppState>();
    {
        let mut settings = st.settings.lock().unwrap();
        settings.provider = if settings.provider == "codex" { "claude" } else { "codex" }.into();
    }
    st.save_settings_now();
    presentation::sync_profile_shortcut(&app);
    emit_settings(&app);
}

#[tauri::command]
fn toggle_panel(app: AppHandle) {
    windows::toggle_panel(&app, None);
}

#[tauri::command]
fn hide_panel(app: AppHandle) {
    windows::hide_panel(&app);
}

/// Abre o painel já na tela de configurações (botão da ilha).
#[tauri::command]
fn open_settings(app: AppHandle) {
    windows::show_panel(&app, None);
    let _ = app.emit_to(windows::PANEL, "open-settings", ());
}

/// Abre o Claude Code (CLI) num terminal. Ao iniciar de forma interativa ele renova o login
/// salvo em `~/.claude/.credentials.json`; o app percebe a renovação no próximo ciclo (≤ 30 s).
/// O app em si nunca renova nem grava a credencial.
#[tauri::command]
fn renew_login() -> Result<(), String> {
    diag_log("abrindo o Claude Code no terminal para renovar o login");
    #[cfg(target_os = "windows")]
    let res = terminal::renew_login_command().spawn();
    #[cfg(target_os = "macos")]
    let res = std::process::Command::new("osascript")
        .args(["-e", "tell application \"Terminal\" to do script \"claude\"", "-e", "tell application \"Terminal\" to activate"])
        .spawn();
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let res = std::process::Command::new("x-terminal-emulator").args(["-e", "claude"]).spawn();
    res.map(|_| ()).map_err(|e| format!("Não foi possível abrir o terminal: {e}. Abra um terminal e rode `claude`."))
}

/// Abre a CLI do provedor ativo (Claude Code ou Codex) num terminal, na pasta de um projeto
/// recente da aba "Projetos". `mode`: "normal", "chrome" ou "code-mode" (os dois últimos só no Claude).
/// `async` porque pode criar a janela dos terminais.
#[tauri::command]
async fn open_project(app: AppHandle, path: String, mode: Option<String>, codex_profile: Option<usize>) -> Result<(), String> {
    terminal::open_project(&app, &path, mode.as_deref().unwrap_or("normal"), codex_profile.unwrap_or(0))
}

#[tauri::command]
fn reset_widget_position(app: AppHandle) {
    windows::default_widget_position(&app);
}

/// Sessões do Claude e do Codex abertas agora. A leitura bloqueia (processo auxiliar), então
/// roda fora da thread da interface.
#[tauri::command]
async fn get_terminals(app: AppHandle, window: tauri::WebviewWindow) -> Result<Vec<sessions::TerminalSession>, String> {
    // minimizada (ou já fechada) não há o que desenhar: nenhum console é lido
    let paused = window.is_minimized().unwrap_or(true);
    tauri::async_runtime::spawn_blocking(move || {
        let terminals = app.state::<sessions::Terminals>();
        let list = terminals.read(paused);
        // a leitura pode ter esperado na fila enquanto a janela era fechada
        terminals.stop_if_closed(app.get_webview_window(monitor::MONITOR).is_some());
        list
    })
        .await
        .map_err(|e| {
            diag_log(&format!("leitura dos terminais: {e}"));
            "Não foi possível ler os terminais.".into()
        })
}

/// `async` porque cria janela: num comando síncrono isso trava no Windows.
#[tauri::command]
async fn open_monitor(app: AppHandle) -> Result<(), String> {
    monitor::open(&app)
}

#[tauri::command]
fn is_monitor_fullscreen(app: AppHandle) -> Result<bool, String> {
    monitor::is_fullscreen(&app)
}

#[tauri::command]
fn toggle_monitor_fullscreen(app: AppHandle) -> Result<bool, String> {
    monitor::toggle_fullscreen(&app)
}

/// Digita num terminal o que o usuário digitou na janela dos terminais (e só nela).
#[tauri::command]
async fn type_in_terminal(
    app: AppHandle,
    window: tauri::WebviewWindow,
    pid: u32,
    keys: Vec<console_input::KeyInput>,
) -> Result<(), String> {
    if window.label() != monitor::MONITOR {
        return Err("Só a janela de agentes controla terminais.".into());
    }
    blocking(move || app.state::<sessions::Terminals>().type_keys(pid, keys)).await?
}

/// A tela de um terminal só, lida com mais frequência enquanto ele é controlado.
#[tauri::command]
async fn get_terminal_screen(app: AppHandle, pid: u32) -> Result<Option<console::TerminalScreen>, String> {
    blocking(move || {
        let terminals = app.state::<sessions::Terminals>();
        let screen = terminals.screen(pid);
        terminals.stop_if_closed(app.get_webview_window(monitor::MONITOR).is_some());
        screen
    })
    .await?
}

/// Terminais que estavam abertos quando o computador desligou e ainda não foram reabertos.
#[tauri::command]
fn get_lost_terminals(recovery: tauri::State<'_, recovery::Recovery>) -> Vec<recovery::LostTerminal> {
    recovery.lost()
}

#[tauri::command]
async fn reopen_lost_terminals(app: AppHandle, window: tauri::WebviewWindow) -> Result<recovery::Reopened, String> {
    app.state::<AppState>().hold_panel();
    let in_monitor = window.label() == monitor::MONITOR;
    blocking(move || recovery::reopen_and_report(&app, in_monitor)).await
}

#[tauri::command]
fn discard_lost_terminals(app: AppHandle) {
    app.state::<recovery::Recovery>().discard();
    recovery::emit(&app);
}

/// Fecha a pergunta sobre os terminais perdidos.
#[tauri::command]
fn close_recover(app: AppHandle) {
    recover_window::close(&app);
}

/// Roda fora da thread da interface algo que bloqueia.
pub(crate) async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|e| {
        diag_log(&format!("tarefa interrompida: {e}"));
        "Não foi possível concluir a operação.".into()
    })
}

#[tauri::command]
fn quit_app(app: AppHandle) {
    app.state::<AppState>().save_settings_now();
    app.exit(0);
}

/// O registro de inicialização aponta para um executável de desenvolvimento (`target\debug`)?
/// Só o próprio build de desenvolvimento chama isto, para não apagar o registro do .exe de release.
fn is_dev_autostart_entry() -> bool {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let out = std::process::Command::new("reg")
            .args(["query", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        let Ok(out) = out else { return false };
        let txt = String::from_utf8_lossy(&out.stdout).to_lowercase();
        let exe = std::env::current_exe()
            .map(|p| p.display().to_string().to_lowercase())
            .unwrap_or_default();
        !exe.is_empty() && txt.contains(&exe)
    }
    #[cfg(not(target_os = "windows"))]
    {
        true
    }
}

// ---------------- bootstrap ----------------

/// Registro de diagnóstico em `%LOCALAPPDATA%\com.claudeusage.widget\erro.log` (ou equivalente):
/// o .exe de release não tem console, então falhas na inicialização ficariam invisíveis.
pub(crate) fn diag_log(msg: &str) {
    // os testes não escrevem no registro do app instalado
    if cfg!(test) {
        return;
    }
    let Some(dir) = dirs::data_local_dir().map(|d| d.join("com.claudeusage.widget")) else { return };
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("erro.log");
    // mantém o arquivo pequeno
    if std::fs::metadata(&path).map(|m| m.len() > 256 * 1024).unwrap_or(false) {
        let _ = std::fs::remove_file(&path);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        use std::io::Write;
        let _ = writeln!(f, "[{}] {}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"), msg);
    }
}

/// Mesmas pastas que `app_config_dir()` / `app_cache_dir()` do Tauri (%APPDATA% e %LOCALAPPDATA%
/// no Windows; Application Support e Caches no macOS), calculadas antes do app existir.
fn app_dirs() -> (std::path::PathBuf, std::path::PathBuf) {
    const ID: &str = "com.claudeusage.widget";
    let config = dirs::config_dir().unwrap_or_else(std::env::temp_dir).join(ID);
    let cache = dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join(ID);
    (config, cache)
}

pub fn run() {
    // subcomandos (menu do botão direito) rodam sem o Tauri nem a instância única
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if let Some(code) = cli::handle(&args) {
        std::process::exit(code);
    }
    updates::wait_for_previous(&args);
    std::panic::set_hook(Box::new(|info| {
        startup::fatal(&format!("Erro inesperado (v{})", env!("CARGO_PKG_VERSION")), &info.to_string());
    }));
    diag_log(&format!(
        "iniciando v{} (pid {}){}",
        env!("CARGO_PKG_VERSION"),
        std::process::id(),
        startup::free_memory_mb().map(|m| format!(" · memória livre {m} MB")).unwrap_or_default()
    ));

    // Sem o WebView2 a janela não tem como existir: avisa em vez de sumir em silêncio.
    if !startup::check_webview() {
        std::process::exit(1);
    }

    // O estado é registrado ANTES de criar as janelas: no Tauri 2 o `setup` só roda depois que o
    // loop de eventos inicia, e a interface pode chamar comandos (get_settings, get_snapshot)
    // antes disso — o que causava "state() called before manage()" e fechava o app.
    let (config_dir, cache_dir) = app_dirs();
    diag_log(&format!("config: {} · cache: {}", config_dir.display(), cache_dir.display()));

    let app = tauri::Builder::default()
        .manage(recovery::Recovery::new(&config_dir))
        .manage(AppState::new(config_dir, cache_dir))
        .manage(sessions::Terminals::default())
        .manage(hosted::Hosted::default())
        .manage(updates::Updates::default())
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            diag_log("app aberto de novo enquanto já rodava: mostrando o painel desta instância");
            windows::show_panel(app, None);
        }))
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, Some(vec!["--autostart"])))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(presentation::plugin())
        // o WebView acabou de se acoplar à janela: some com o "fantasma" (ver windows::hide_ghost)
        .on_page_load(|webview, _| {
            if let Some(w) = webview.app_handle().get_webview_window(webview.label()) {
                windows::hide_ghost(&w);
                windows::suspend_if_hidden(&w);
            }
        })
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let handle = app.handle().clone();

            // Iniciar com o sistema
            {
                let st = app.state::<AppState>();
                let first = !st.settings.lock().unwrap().initialized;
                let enabled = app.autolaunch().is_enabled().unwrap_or(false);
                if DEV_BUILD {
                    // Um build de desenvolvimento antigo pode ter se registrado (versões anteriores
                    // faziam isso na primeira execução): remove, para o Windows não abrir a página
                    // de localhost ao ligar. O .exe de release se registra de novo ao abrir.
                    if enabled && is_dev_autostart_entry() {
                        let _ = app.autolaunch().disable();
                        diag_log("removido o registro de inicialização do build de desenvolvimento");
                    }
                } else {
                    // o app se chamava "Claude Usage": a entrada antiga sai e, se existia, a opção
                    // continua ligada com o nome atual (sem abrir duas vezes no login)
                    let had_old = legacy::take_old_autostart();
                    if had_old {
                        diag_log("registro antigo de inicialização (\"Claude Usage\") migrado para o nome atual");
                    }
                    if first || enabled || had_old {
                        // primeira execução: liga; nas outras, regrava o caminho deste .exe (ele pode ter
                        // sido movido, renomeado ou o registro podia apontar para um build de desenvolvimento)
                        apply_autostart(app.handle(), true);
                    }
                }
                if first {
                    st.settings.lock().unwrap().initialized = true;
                    st.save_settings_now();
                }
            }

            // menu do botão direito: se o .exe mudou de lugar, regrava o caminho
            if !DEV_BUILD {
                for result in [context_menu::refresh_exe_path(), menu_extension::refresh_on_start()] {
                    if let Err(e) = result {
                        diag_log(&format!("menu do botão direito: {e}"));
                    }
                }
            }

            // comandos claude e codex: cópias novas quando o app foi atualizado
            apply_intercept(handle.clone());

            tray::create(&handle)?;

            if app.state::<AppState>().settings.lock().unwrap().widget_visible {
                windows::set_widget_visible(&handle, true);
            } else {
                // sem widget: mostra o painel uma vez para o usuário saber que o app abriu
                let launched_by_autostart = std::env::args().any(|a| a == "--autostart");
                if !launched_by_autostart {
                    windows::show_panel(&handle, None);
                }
            }

            // Eventos de janela
            if let Some(widget) = app.get_webview_window(windows::WIDGET) {
                let h = handle.clone();
                widget.on_window_event(move |ev| {
                    if let WindowEvent::Moved(pos) = ev {
                        let st = h.state::<AppState>();
                        let mut s = st.settings.lock().unwrap();
                        // a ilha é posicionada pelo app: só o arrasto do círculo vira posição salva
                        if s.widget_style == "circle" {
                            s.widget_pos = Some((pos.x, pos.y));
                            drop(s);
                            st.mark_settings_dirty();
                        }
                    }
                });
            }
            if let Some(panel) = app.get_webview_window(windows::PANEL) {
                let h = handle.clone();
                panel.on_window_event(move |ev| match ev {
                    WindowEvent::Focused(false) => {
                        let st = h.state::<AppState>();
                        if !st.pinned.load(std::sync::atomic::Ordering::Relaxed) && !st.panel_held() {
                            windows::hide_panel(&h);
                        }
                    }
                    WindowEvent::CloseRequested { api, .. } => {
                        api.prevent_close();
                        windows::hide_panel(&h);
                    }
                    _ => {}
                });
            }

            presentation::apply(&handle);
            presentation::start_watcher(handle.clone());
            island::start_watcher(handle.clone());
            recovery::start(handle.clone());
            updates::start(handle.clone());
            tauri::async_runtime::spawn(poller::run(handle));
            startup::UI_READY.store(true, std::sync::atomic::Ordering::Relaxed);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_snapshot,
            refresh_now,
            get_settings,
            update_settings,
            set_autostart,
            set_context_menu,
            set_pinned,
            toggle_panel,
            toggle_provider,
            hide_panel,
            open_settings,
            reset_widget_position,
            renew_login,
            open_project,
            get_terminals,
            open_monitor,
            is_monitor_fullscreen,
            toggle_monitor_fullscreen,
            hosted_commands::focus_terminal,
            hosted_commands::attach_terminal,
            hosted_commands::write_terminal,
            hosted_commands::resize_terminal,
            hosted_commands::detach_terminal,
            hosted_commands::end_terminal,
            hosted_commands::open_terminal_folder,
            hosted_commands::open_beside_terminal,
            hosted_commands::open_link,
            hosted_commands::adopt_terminal,
            type_in_terminal,
            get_terminal_screen,
            get_lost_terminals,
            reopen_lost_terminals,
            discard_lost_terminals,
            close_recover,
            saves_commands::get_saved_terminals,
            saves_commands::save_terminals,
            saves_commands::save_and_close_terminals,
            saves_commands::reopen_saved_terminals,
            saves_commands::rename_saved_terminals,
            saves_commands::delete_saved_terminals,
            updates::get_update,
            updates::check_update,
            updates::install_update,
            updates::open_update_page,
            quit_app
        ])
        .build(tauri::generate_context!());
    let app = match app {
        Ok(a) => a,
        Err(e) => {
            startup::fatal("Não foi possível criar a janela do app", &e.to_string());
            std::process::exit(1);
        }
    };
    diag_log("janela e bandeja criadas");
    app.run(|app, event| match event {
            tauri::RunEvent::ExitRequested { api, code, .. } => {
                // Fechar janelas não encerra o app (ele vive na bandeja); só "Sair" encerra.
                if code.is_none() {
                    api.prevent_exit();
                }
            }
            tauri::RunEvent::Exit => {
                diag_log("encerrado");
                if let Some(recovery) = app.try_state::<recovery::Recovery>() {
                    recovery.mark_clean_exit();
                }
                if let Some(terminals) = app.try_state::<sessions::Terminals>() {
                    terminals.try_stop();
                }
                if let Some(st) = app.try_state::<AppState>() {
                    st.save_settings_now();
                    st.save_cache();
                }
                // por último: a versão nova lê o que acabou de ser salvo
                if let Some(updates) = app.try_state::<updates::Updates>() {
                    updates.relaunch_if_updated();
                }
            }
            _ => {}
        });
}
