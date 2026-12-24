//! Atalho global e "modo apresentação" do widget.
//!
//!  * Atalho Ctrl+Alt+U (⌘⌥U no macOS) abre/fecha o painel de qualquer lugar.
//!  * Opção "aparecer em transmissão de tela": desligada, o widget, o painel e a janela dos
//!    terminais ficam fora de compartilhamentos de tela, gravações e prints (continuam visíveis
//!    para você). No Windows usa `WDA_EXCLUDEFROMCAPTURE`, no macOS `NSWindowSharingNone`.
//!  * Windows: o widget some enquanto outro app está em tela cheia ou apresentando
//!    (PowerPoint, vídeo em tela cheia, jogo) e volta sozinho depois.

use crate::state::AppState;
use crate::{diag_log, monitor, recover_window, windows};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

#[cfg(target_os = "macos")]
pub const SHORTCUT: &str = "Command+Alt+U";
#[cfg(not(target_os = "macos"))]
pub const SHORTCUT: &str = "Control+Alt+U";

/// o widget está escondido por causa de um app em tela cheia (e não por escolha do usuário)
static HIDDEN_FOR_FULLSCREEN: AtomicBool = AtomicBool::new(false);
/// o atalho não pôde ser registrado (provavelmente outro app já usa a mesma combinação)
pub static SHORTCUT_FAILED: AtomicBool = AtomicBool::new(false);

pub static PROVIDER_SHORTCUT_FAILED: AtomicBool = AtomicBool::new(false);
static PROVIDER_SHORTCUT: Mutex<Option<String>> = Mutex::new(None);

pub const PROFILE_SHORTCUT: &str = "PageDown";
pub static PROFILE_SHORTCUT_FAILED: AtomicBool = AtomicBool::new(false);

// Release PageDown when the widget returns to Claude.
pub fn sync_profile_shortcut(app: &AppHandle) {
    let enabled = app.state::<AppState>().settings.lock().unwrap().provider == "codex";
    let gs = app.global_shortcut();
    let result = match (enabled, gs.is_registered(PROFILE_SHORTCUT)) {
        (true, false) => gs.register(PROFILE_SHORTCUT),
        (false, true) => gs.unregister(PROFILE_SHORTCUT),
        _ => Ok(()),
    };
    PROFILE_SHORTCUT_FAILED.store(result.is_err(), Ordering::Relaxed);
    if let Err(e) = result {
        diag_log(&format!("atalho de conta {PROFILE_SHORTCUT}: {e}"));
    }
}

pub fn plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri_plugin_global_shortcut::Builder::new()
        .with_handler(|app, shortcut: &Shortcut, event| {
            if event.state == ShortcutState::Pressed {
                if PROFILE_SHORTCUT.parse::<Shortcut>().ok().as_ref() == Some(shortcut) {
                    if app.state::<AppState>().settings.lock().unwrap().provider == "codex" {
                        let _ = app.emit_to(windows::WIDGET, "next-codex-profile", ());
                    }
                    return;
                }
                let keys = app.state::<AppState>().settings.lock().unwrap().provider_shortcut.clone();
                if keys.parse::<Shortcut>().ok().as_ref() == Some(shortcut) {
                    crate::toggle_provider(app.clone());
                } else {
                    windows::toggle_panel(app, None);
                }
            }
        })
        .build()
}

/// Aplica as preferências de atalho e de captura de tela. Chamado na inicialização e quando as
/// configurações mudam.
pub fn apply(app: &AppHandle) {
    sync_profile_shortcut(app);
    let (shortcut_on, hide_on_share) = {
        let s = app.state::<AppState>().settings.lock().unwrap().clone();
        (s.shortcut, s.hide_on_share)
    };

    let gs = app.global_shortcut();
    let registered = gs.is_registered(SHORTCUT);
    if shortcut_on && !registered {
        match gs.register(SHORTCUT) {
            Ok(()) => SHORTCUT_FAILED.store(false, Ordering::Relaxed),
            Err(e) => {
                SHORTCUT_FAILED.store(true, Ordering::Relaxed);
                diag_log(&format!("atalho {SHORTCUT} não registrado: {e}"));
            }
        }
    } else if !shortcut_on {
        if registered {
            let _ = gs.unregister(SHORTCUT);
        }
        SHORTCUT_FAILED.store(false, Ordering::Relaxed);
    }

    let keys = app.state::<AppState>().settings.lock().unwrap().provider_shortcut.clone();
    let mut old = PROVIDER_SHORTCUT.lock().unwrap();
    if old.as_ref() != Some(&keys) || PROVIDER_SHORTCUT_FAILED.load(Ordering::Relaxed) {
        if let Some(previous) = old.take() { let _ = gs.unregister(previous.as_str()); }
        match gs.register(keys.as_str()) {
            Ok(()) => { *old = Some(keys); PROVIDER_SHORTCUT_FAILED.store(false, Ordering::Relaxed); }
            Err(e) => {
                PROVIDER_SHORTCUT_FAILED.store(true, Ordering::Relaxed);
                diag_log(&format!("atalho de provedor {keys} não registrado: {e}"));
            }
        }
    }

    // widget, painel e terminais: nenhum aparece na transmissão quando a opção está desligada
    for label in [windows::WIDGET, windows::PANEL, monitor::MONITOR, recover_window::RECOVER] {
        if let Some(w) = app.get_webview_window(label) {
            let _ = w.set_content_protected(hide_on_share);
        }
    }
}

/// Liga/desliga "aparecer em transmissão de tela" (bandeja e configurações usam isto).
pub fn set_visible_on_share(app: &AppHandle, visible: bool) {
    let st = app.state::<AppState>();
    st.settings.lock().unwrap().hide_on_share = !visible;
    st.save_settings_now();
    apply(app);
    crate::tray::sync_checks(app);
    crate::emit_settings(app);
}

/// Windows: algum app em tela cheia / apresentação no primeiro plano?
#[cfg(target_os = "windows")]
fn fullscreen_busy() -> bool {
    use windows_sys::Win32::UI::Shell::{
        SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
    };
    let mut state = 0;
    // SAFETY: chamada simples que só escreve no inteiro passado
    let hr = unsafe { SHQueryUserNotificationState(&mut state) };
    hr >= 0 && matches!(state, QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE)
}

#[cfg(not(target_os = "windows"))]
fn fullscreen_busy() -> bool {
    false
}

/// Verifica a cada 2 s se o widget deve sumir/voltar por causa de tela cheia.
pub fn start_watcher(app: AppHandle) {
    if !cfg!(target_os = "windows") {
        return;
    }
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_secs(2));
        let (want_visible, hide_fs) = {
            let s = app.state::<AppState>().settings.lock().unwrap().clone();
            (s.widget_visible, s.hide_fullscreen)
        };
        let busy = hide_fs && want_visible && fullscreen_busy();
        let hidden = HIDDEN_FOR_FULLSCREEN.load(Ordering::Relaxed);
        if busy && !hidden {
            HIDDEN_FOR_FULLSCREEN.store(true, Ordering::Relaxed);
            let h = app.clone();
            let _ = app.run_on_main_thread(move || windows::set_widget_visible(&h, false));
        } else if !busy && hidden {
            HIDDEN_FOR_FULLSCREEN.store(false, Ordering::Relaxed);
            if want_visible {
                let h = app.clone();
                let _ = app.run_on_main_thread(move || windows::set_widget_visible(&h, true));
            }
        }
    });
}
