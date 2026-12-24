//! A pergunta "deseja reabrir?" que aparece quando o computador desligou com terminais abertos.

use crate::diag_log;
use crate::state::AppState;
use tauri::window::Color;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

pub const RECOVER: &str = "recover";
const URL: &str = "index.html?view=recover";
const TITLE: &str = "Reabrir terminais";
const SIZE: (f64, f64) = (480.0, 440.0); // px lógicos
/// Mesmo fundo da interface (#151614), para a janela não piscar em branco ao abrir.
const BACKGROUND: Color = Color(0x15, 0x16, 0x14, 0xff);

/// Cria a janela: nunca na thread principal (ver `monitor::open`).
pub fn open(app: &AppHandle) {
    if app.get_webview_window(RECOVER).is_some() {
        return;
    }
    let hide_on_share = app.state::<AppState>().settings.lock().unwrap().hide_on_share;
    let window = WebviewWindowBuilder::new(app, RECOVER, WebviewUrl::App(URL.into()))
        .title(TITLE)
        .inner_size(SIZE.0, SIZE.1)
        .resizable(false)
        .maximizable(false)
        .center()
        .always_on_top(true)
        .background_color(BACKGROUND)
        // a lista mostra pastas e assuntos: segue a opção "aparecer em transmissão de tela"
        .content_protected(hide_on_share)
        .build();
    if let Err(e) = window {
        // a lista continua no painel e na janela dos terminais
        diag_log(&format!("pergunta sobre os terminais: {e}"));
    }
}

pub fn close(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(RECOVER) {
        if let Err(e) = window.close() {
            diag_log(&format!("pergunta sobre os terminais: {e}"));
        }
    }
}
