//! Falhas do clique vão para o mesmo `erro.log` do app: o Explorer não mostra nada. O corte por
//! tamanho do arquivo fica com o app.

use std::io::Write;
use std::path::PathBuf;
use windows::Win32::System::SystemInformation::GetLocalTime;

/// Pasta de dados do app dentro de `%LOCALAPPDATA%`.
const APP_DATA_DIR: &str = "com.claudeusage.widget";
const LOG_FILE: &str = "erro.log";

pub fn failure(message: &str) {
    // se nem o log puder ser gravado não há outro lugar: o erro do clique já volta ao Explorer
    let _ = append(message);
}

fn append(message: &str) -> std::io::Result<()> {
    let Some(local) = std::env::var_os("LOCALAPPDATA") else { return Ok(()) };
    let dir = PathBuf::from(local).join(APP_DATA_DIR);
    std::fs::create_dir_all(&dir)?;
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(dir.join(LOG_FILE))?;
    // SAFETY: só lê o relógio e devolve a estrutura por valor
    let now = unsafe { GetLocalTime() };
    writeln!(
        file,
        "[{:04}-{:02}-{:02} {:02}:{:02}:{:02}] menu do botão direito: {}",
        now.wYear,
        now.wMonth,
        now.wDay,
        now.wHour,
        now.wMinute,
        now.wSecond,
        message.replace(['\r', '\n'], " ")
    )
}
