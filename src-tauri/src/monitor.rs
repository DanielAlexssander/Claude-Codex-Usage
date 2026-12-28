//! Janela "Terminais de IA": o painel que espelha os terminais abertos.

use crate::diag_log;
use crate::hosted::{self, Hosted};
use crate::sessions::{Terminals, GONE};
use crate::terminal;
use crate::state::AppState;
use std::collections::HashMap;
use std::sync::Mutex;
use tauri::window::Color;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};

pub const MONITOR: &str = "monitor";
const URL: &str = "index.html?view=monitor";
const TITLE: &str = "Terminais de IA";
const SIZE: (f64, f64) = (1280.0, 800.0); // px lógicos
const MIN_SIZE: (f64, f64) = (720.0, 480.0);
/// Mesmo fundo da interface (#151614), para a janela não piscar em branco ao abrir.
const BACKGROUND: Color = Color(0x15, 0x16, 0x14, 0xff);

/// Uma abertura por vez: enquanto o WebView2 é criado a janela ainda não aparece na lista, e um
/// segundo clique tentaria criar outra.
static OPENING: Mutex<()> = Mutex::new(());

const NOT_FOCUSED: &str = "Não foi possível trazer esse terminal para a frente.";

/// Abre a janela dos terminais (maximizada) ou traz à frente a que já existe.
/// Cria janela: chame só de comando `async` ou de tarefa assíncrona (no Windows, trava nos eventos;
/// e quem espera `OPENING` não pode ser a thread principal, de que a criação precisa).
pub fn open(app: &AppHandle) -> Result<(), String> {
    let _opening = OPENING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let result = match app.get_webview_window(MONITOR) {
        Some(window) => raise(&window),
        None => create(app),
    };
    result.map_err(|e| {
        diag_log(&format!("janela dos terminais: {e}"));
        "Não foi possível abrir a janela dos terminais.".into()
    })
}

fn raise(window: &WebviewWindow) -> tauri::Result<()> {
    window.unminimize()?;
    window.show()?;
    window.set_focus()
}

/// Devolve o foco à janela já aberta. `false` se ela foi fechada ou minimizada pelo usuário.
pub fn bring_back(app: &AppHandle) -> bool {
    let Some(window) = app.get_webview_window(MONITOR) else { return false };
    if window.is_minimized().unwrap_or(true) {
        return false;
    }
    window.set_focus().map_err(|e| diag_log(&format!("foco nos terminais: {e}"))).is_ok()
}

/// Fechar destrói a janela e encerra o leitor de terminais; o app continua na bandeja.
fn create(app: &AppHandle) -> tauri::Result<()> {
    let hide_on_share = app.state::<AppState>().settings.lock().unwrap().hide_on_share;
    let window = WebviewWindowBuilder::new(app, MONITOR, WebviewUrl::App(URL.into()))
        .title(TITLE)
        .inner_size(SIZE.0, SIZE.1)
        .min_inner_size(MIN_SIZE.0, MIN_SIZE.1)
        .resizable(true)
        .decorations(true)
        .maximized(true)
        .background_color(BACKGROUND)
        // o conteúdo dos terminais segue a opção "aparecer em transmissão de tela"
        .content_protected(hide_on_share)
        .build()?;
    let app = app.clone();
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Destroyed) {
            app.state::<Hosted>().detach_all();
            let app = app.clone();
            // `stop` espera a leitura em andamento: não pode segurar a thread da interface
            tauri::async_runtime::spawn_blocking(move || app.state::<Terminals>().stop());
        }
    });
    Ok(())
}

fn open_window(app: &AppHandle) -> Result<WebviewWindow, String> {
    app.get_webview_window(MONITOR).ok_or_else(|| "A janela dos terminais não está aberta.".into())
}

pub fn is_fullscreen(app: &AppHandle) -> Result<bool, String> {
    open_window(app)?.is_fullscreen().map_err(|e| {
        diag_log(&format!("tela cheia dos terminais: {e}"));
        "Não foi possível consultar a tela cheia.".into()
    })
}

/// Liga/desliga a tela cheia e devolve o novo estado.
pub fn toggle_fullscreen(app: &AppHandle) -> Result<bool, String> {
    let window = open_window(app)?;
    let toggled = window.is_fullscreen().and_then(|on| window.set_fullscreen(!on).map(|_| !on));
    toggled.map_err(|e| {
        diag_log(&format!("tela cheia dos terminais: {e}"));
        "Não foi possível alternar a tela cheia.".into()
    })
}

/// Janela do terminal `pid` na última leitura; só pids listados são aceitos.
fn window_of(windows: &HashMap<u32, Option<isize>>, pid: u32) -> Result<isize, &'static str> {
    windows.get(&pid).ok_or(GONE)?.ok_or(NOT_FOCUSED)
}

/// Traz para a frente a janela em que o terminal `pid` aparece. O mantido por um host está na janela de
/// quem o mostra e, se ninguém mostra, ganha uma nova. Bloqueia.
pub fn focus_terminal(terminals: &Terminals, pid: u32) -> Result<(), String> {
    let session = terminals.session(pid)?;
    let Some(host) = session.host else {
        return Ok(window_of(&terminals.windows(), pid).and_then(bring_to_front)?);
    };
    match hosted::window_viewer(host) {
        Some(viewer) => Ok(terminals.window_of_process(viewer).ok_or(NOT_FOCUSED).and_then(bring_to_front)?),
        None => terminal::show_hosted(host, &session.project),
    }
}

#[cfg(target_os = "windows")]
fn bring_to_front(hwnd: isize) -> Result<(), &'static str> {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IsIconic, IsWindow, SetForegroundWindow, ShowWindowAsync, SW_RESTORE,
    };
    let window = hwnd as HWND;
    // SAFETY: estas funções aceitam qualquer valor de HWND; janela que não existe mais é recusada.
    // `ShowWindowAsync` não espera o outro programa, que pode estar travado.
    unsafe {
        if IsWindow(window) == 0 {
            return Err(GONE);
        }
        if IsIconic(window) != 0 {
            ShowWindowAsync(window, SW_RESTORE);
        }
        if SetForegroundWindow(window) == 0 {
            return Err(NOT_FOCUSED);
        }
    }
    Ok(())
}

#[cfg(not(target_os = "windows"))]
fn bring_to_front(_hwnd: isize) -> Result<(), &'static str> {
    Err(NOT_FOCUSED)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_listed_terminals_with_a_window_can_be_focused() {
        let windows = HashMap::from([(1, Some(42)), (2, None)]);
        assert_eq!(window_of(&windows, 1), Ok(42));
        assert_eq!(window_of(&windows, 2), Err(NOT_FOCUSED));
        assert_eq!(window_of(&windows, 3), Err(GONE));
    }
}
