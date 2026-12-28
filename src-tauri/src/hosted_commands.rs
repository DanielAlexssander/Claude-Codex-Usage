//! Comandos da janela dos terminais sobre os que são mantidos por um host (ver `hosted`).

use crate::hosted::Hosted;
use crate::sessions::Terminals;
use crate::{adopt, blocking, closing, focus, monitor, terminal};
use std::path::Path;
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, Manager, State, WebviewWindow};
use terminal_host::protocol::{Request, Size};

/// O mesmo limite de `console_input`: uma colagem grande cabe.
const MAX_INPUT: usize = 100_000;

pub(crate) fn from_monitor(window: &WebviewWindow) -> Result<(), String> {
    if window.label() == monitor::MONITOR { Ok(()) } else { Err("Só a janela dos terminais controla terminais.".into()) }
}

/// Mostra na janela o terminal da sessão `pid`; os eventos chegam pelo canal.
#[tauri::command]
pub async fn attach_terminal(
    app: AppHandle,
    window: WebviewWindow,
    pid: u32,
    cols: u16,
    rows: u16,
    events: Channel<InvokeResponseBody>,
) -> Result<u32, String> {
    from_monitor(&window)?;
    let host = app.state::<Terminals>().host_of(pid)?;
    app.state::<Hosted>().attach(host, Size { cols, rows }.sane(), events).await
}

#[tauri::command]
pub fn write_terminal(window: WebviewWindow, hosted: State<'_, Hosted>, id: u32, data: String) -> Result<(), String> {
    from_monitor(&window)?;
    if data.len() > MAX_INPUT {
        return Err("O texto é grande demais para enviar ao terminal de uma vez.".into());
    }
    hosted.send(id, Request::Input(data.into_bytes()))
}

/// `activate`: volta a usar aqui um terminal que estava em uso na janela dele.
#[tauri::command]
pub fn resize_terminal(
    window: WebviewWindow,
    hosted: State<'_, Hosted>,
    id: u32,
    cols: u16,
    rows: u16,
    activate: bool,
) -> Result<(), String> {
    from_monitor(&window)?;
    let size = Size { cols, rows }.sane();
    hosted.send(id, if activate { Request::Activate(size) } else { Request::Resize(size) })
}

#[tauri::command]
pub fn detach_terminal(hosted: State<'_, Hosted>, id: u32) {
    hosted.detach(id);
}

/// Abre no navegador um link clicado no terminal. O texto vem da saída da IA: só páginas da web.
#[tauri::command]
pub fn open_link(app: AppHandle, window: WebviewWindow, url: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    from_monitor(&window)?;
    let url = web_url(&url).ok_or("Só links http e https são abertos.")?;
    app.opener().open_url(url, None::<&str>).map_err(|e| {
        crate::diag_log(&format!("abrir link: {e}"));
        "Não foi possível abrir o link.".into()
    })
}

fn web_url(text: &str) -> Option<String> {
    let url = tauri::Url::parse(text).ok()?;
    matches!(url.scheme(), "http" | "https").then(|| url.to_string())
}

/// Abre no Explorador a pasta de um terminal da lista.
#[tauri::command]
pub async fn open_terminal_folder(app: AppHandle, window: WebviewWindow, pid: u32) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    from_monitor(&window)?;
    blocking(move || {
        let cwd = folder(&app.state::<Terminals>().session(pid)?.cwd)?;
        app.opener().open_path(cwd, None::<&str>).map_err(|e| {
            crate::diag_log(&format!("abrir pasta do terminal: {e}"));
            "Não foi possível abrir a pasta.".into()
        })
    })
    .await?
}

/// Só pastas: abrir um arquivo o executaria.
fn folder(cwd: &str) -> Result<String, String> {
    if Path::new(cwd).is_dir() { Ok(cwd.into()) } else { Err(format!("A pasta não existe mais: {cwd}")) }
}

/// Abre outro terminal na pasta de um da lista. `target`: um destino do menu "Abrir com IA".
#[tauri::command]
pub async fn open_beside_terminal(app: AppHandle, window: WebviewWindow, pid: u32, target: String) -> Result<(), String> {
    from_monitor(&window)?;
    blocking(move || {
        let cwd = app.state::<Terminals>().session(pid)?.cwd;
        focus::stay_on_monitor(&app, || terminal::open_dir(&target, Path::new(&cwd)), |r| usize::from(r.is_ok()))
    })
    .await?
}

/// Encerra a CLI do terminal e fecha a janela dela.
#[tauri::command]
pub async fn end_terminal(app: AppHandle, window: WebviewWindow, pid: u32) -> Result<(), String> {
    from_monitor(&window)?;
    blocking(move || closing::end(&app.state::<Terminals>(), pid)).await?
}

/// Reabre aqui, na mesma conversa, um terminal que o app só espelhava. Devolve o host novo.
#[tauri::command]
pub async fn adopt_terminal(app: AppHandle, window: WebviewWindow, pid: u32) -> Result<u32, String> {
    from_monitor(&window)?;
    blocking(move || adopt::adopt(&app.state::<Terminals>(), pid)).await?
}

/// Traz a janela do terminal para a frente; um trazido para o app ganha uma.
#[tauri::command]
pub async fn focus_terminal(app: AppHandle, pid: u32) -> Result<(), String> {
    blocking(move || monitor::focus_terminal(&app.state::<Terminals>(), pid)).await?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_existing_folders_are_opened() {
        let dir = std::env::temp_dir().to_string_lossy().into_owned();
        assert_eq!(folder(&dir), Ok(dir));
        let program = std::env::current_exe().unwrap().to_string_lossy().into_owned();
        assert!(folder(&program).unwrap_err().contains(&program));
        assert!(folder("").is_err());
    }

    #[test]
    fn only_web_pages_are_opened_from_a_terminal() {
        assert_eq!(web_url("https://claude.ai/x?a=1").as_deref(), Some("https://claude.ai/x?a=1"));
        for refused in ["file:///C:/Windows/System32/calc.exe", "ms-settings:", "javascript:alert(1)", r"C:\x.exe", "calc.exe"] {
            assert_eq!(web_url(refused), None, "{refused}");
        }
    }
}
