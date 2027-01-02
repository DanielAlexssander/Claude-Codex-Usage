//! Intercepta os comandos `claude` e `codex`: uma pasta do app, no começo do PATH do usuário, tem um
//! executável com o nome de cada um. Ele abre a CLI de verdade num terminal que o app também mostra
//! (ver a crate `terminal-host`), não importa de onde o comando foi chamado.
//!
//! Só o PATH do usuário (`HKEY_CURRENT_USER`) muda, sem administrador, e a opção o devolve ao que era.

// fora do Windows só as funções vazias são usadas
#![cfg_attr(not(target_os = "windows"), allow(dead_code))]

use crate::{binaries, diag_log, packed};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use terminal_host::locate::{real_program, COMMANDS};
use terminal_host::protocol::HOST_EXE;

#[cfg(not(test))]
const APP_ID: &str = "com.claudeusage.widget";
/// O PATH de antes da primeira mudança, para quem quiser conferir ou refazer à mão.
const BACKUP_FILE: &str = "path-anterior.txt";

#[cfg(terminal_host_embedded)]
const PAYLOAD: Option<&[u8]> = Some(include_bytes!(concat!(env!("OUT_DIR"), "/claude-codex-terminal.exe.br")));
#[cfg(not(terminal_host_embedded))]
const PAYLOAD: Option<&[u8]> = None;

/// A última mudança falhou (para a interface).
pub static FAILED: AtomicBool = AtomicBool::new(false);

/// Uma operação de cada vez.
static LOCK: Mutex<()> = Mutex::new(());

/// Se este executável traz os comandos.
pub fn available() -> bool {
    PAYLOAD.is_some()
}

/// A pasta dos comandos.
pub fn dir() -> Option<PathBuf> {
    // os testes nunca usam a pasta de verdade
    #[cfg(test)]
    return std::env::var_os("CCU_LIVE_BIN").map(PathBuf::from);
    #[cfg(not(test))]
    dirs::data_local_dir().map(|d| d.join(APP_ID).join("bin"))
}

/// O executável que mantém os terminais, se está instalado.
pub fn host_exe() -> Option<PathBuf> {
    dir().map(|d| d.join(HOST_EXE)).filter(|exe| exe.is_file())
}

/// PATH para os terminais que o app abre: o dele pode ser de antes da instalação dos comandos. `None`
/// com a opção desligada.
pub fn path_for_terminals() -> Option<OsString> {
    let dir = dir().filter(|d| COMMANDS.iter().any(|c| d.join(format!("{c}.exe")).is_file()))?;
    let path = std::env::var_os("PATH").unwrap_or_default();
    let others = std::env::split_paths(&path).filter(|p| !same_dir(&p.to_string_lossy(), &dir));
    std::env::join_paths(std::iter::once(dir.clone()).chain(others)).ok()
}

/// Liga ou desliga conforme a opção (bloqueia). Chamado no início do app e quando a opção muda.
pub fn apply(enabled: bool) {
    let _guard = LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(dir) = dir().filter(|_| cfg!(windows)) else { return };
    let result = match PAYLOAD {
        Some(payload) if enabled => packed::unpack(payload).and_then(|program| install(&dir, &program)),
        // esta versão veio sem os comandos: os de uma anterior continuam valendo
        None if enabled => return,
        _ => uninstall(&dir),
    };
    FAILED.store(result.is_err(), Ordering::Relaxed);
    if let Err(e) = result {
        diag_log(&format!("comandos claude e codex: {e}"));
    }
}

fn install(dir: &Path, program: &[u8]) -> std::io::Result<()> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    if write_commands(dir, program, |name| real_program(name, &path, dir).is_some())? {
        diag_log("comandos claude e codex: instalados ou atualizados");
    }
    change_user_path(|path| with_dir_first(path, dir))
}

/// Só os arquivos, sem mexer no PATH, para os testes com as CLIs de verdade.
#[cfg(test)]
pub fn install_files_for_test(dir: &Path) {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let program = packed::unpack(PAYLOAD.expect("rode build-terminal.ps1")).unwrap();
    write_commands(dir, &program, |name| real_program(name, &path, dir).is_some()).unwrap();
}

fn uninstall(dir: &Path) -> std::io::Result<()> {
    // primeiro o PATH: sem os arquivos, uma entrada que sobrasse não faria mal nenhum
    change_user_path(|path| without_dir(path, dir))?;
    if !dir.is_dir() {
        return Ok(());
    }
    for command in COMMANDS {
        binaries::remove(dir, &format!("{command}.exe"))?;
    }
    // o host fica: terminais abertos ainda podem precisar dele
    binaries::delete_old(dir)
}

/// Um executável para cada CLI que existe neste computador; `true` se algum mudou.
fn write_commands(dir: &Path, program: &[u8], exists: impl Fn(&str) -> bool) -> std::io::Result<bool> {
    std::fs::create_dir_all(dir)?;
    binaries::delete_old(dir)?;
    // o host antes: um comando novo não pode encontrar um host antigo
    let mut changed = binaries::replace(dir, HOST_EXE, program)?;
    for command in COMMANDS {
        let file = format!("{command}.exe");
        if exists(command) {
            changed |= binaries::replace(dir, &file, program)?;
        } else {
            binaries::remove(dir, &file)?;
        }
    }
    Ok(changed)
}

// ---------------- PATH do usuário ----------------

fn same_dir(entry: &str, dir: &Path) -> bool {
    let normal = |text: &str| text.trim().trim_matches('"').trim_end_matches(['\\', '/']).to_lowercase();
    normal(entry) == normal(&dir.to_string_lossy())
}

/// O PATH com a pasta no começo; `None` se já está assim. As outras entradas ficam como estavam.
fn with_dir_first(path: &str, dir: &Path) -> Option<String> {
    let first = path.split(';').next().is_some_and(|p| same_dir(p, dir));
    let count = path.split(';').filter(|p| same_dir(p, dir)).count();
    if first && count == 1 {
        return None;
    }
    let rest = without_dir(path, dir).unwrap_or_else(|| path.to_string());
    Some(if rest.is_empty() { dir.display().to_string() } else { format!("{};{rest}", dir.display()) })
}

/// O PATH sem a pasta; `None` se ela não está nele.
fn without_dir(path: &str, dir: &Path) -> Option<String> {
    let kept: Vec<&str> = path.split(';').filter(|p| !same_dir(p, dir)).collect();
    (kept.len() != path.split(';').count()).then(|| kept.join(";"))
}

#[cfg(target_os = "windows")]
fn change_user_path(change: impl Fn(&str) -> Option<String>) -> std::io::Result<()> {
    let (path, kind) = user_path::read()?;
    let Some(new) = change(&path) else { return Ok(()) };
    if let Some(file) = dir().and_then(|d| Some(d.parent()?.join(BACKUP_FILE))).filter(|f| !f.exists()) {
        std::fs::write(file, &path)?;
    }
    user_path::write(&new, kind)?;
    // avisar os programas abertos pode esperar por um que não responde
    std::thread::spawn(user_path::announce);
    Ok(())
}

#[cfg(not(target_os = "windows"))]
fn change_user_path(_change: impl Fn(&str) -> Option<String>) -> std::io::Result<()> {
    Ok(())
}

#[cfg(target_os = "windows")]
mod user_path {
    use std::io;
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE,
        KEY_SET_VALUE, REG_EXPAND_SZ, REG_SZ,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
    };

    const TIMEOUT_MS: u32 = 2_000;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn check(code: u32) -> io::Result<()> {
        if code == ERROR_SUCCESS { Ok(()) } else { Err(io::Error::from_raw_os_error(code as i32)) }
    }

    struct Key(HKEY);

    impl Key {
        fn open(access: u32) -> io::Result<Self> {
            let mut key: HKEY = std::ptr::null_mut();
            // SAFETY: nome terminado em zero e destino local; a chave é fechada no `Drop`
            check(unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, wide("Environment").as_ptr(), 0, access, &mut key) })?;
            Ok(Key(key))
        }
    }

    impl Drop for Key {
        fn drop(&mut self) {
            // SAFETY: aberta em `open` e fechada uma vez
            unsafe { RegCloseKey(self.0) };
        }
    }

    /// O texto como está guardado (com `%VARIÁVEIS%`) e o tipo dele. Qualquer falha que não seja a
    /// ausência do valor é erro: gravar por cima apagaria o PATH do usuário.
    pub fn read() -> io::Result<(String, u32)> {
        let (key, name) = (Key::open(KEY_QUERY_VALUE)?, wide("Path"));
        let (mut kind, mut size) = (0u32, 0u32);
        let null = std::ptr::null_mut();
        // SAFETY: com destino nulo a chamada só informa o tipo e o tamanho
        let code = unsafe { RegQueryValueExW(key.0, name.as_ptr(), null, &mut kind, null.cast(), &mut size) };
        if code == ERROR_FILE_NOT_FOUND {
            return Ok((String::new(), REG_EXPAND_SZ));
        }
        check(code)?;
        if kind != REG_SZ && kind != REG_EXPAND_SZ {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "o PATH do usuário não é um texto"));
        }
        let mut units = vec![0u16; (size as usize).div_ceil(2)];
        // SAFETY: o buffer tem o tamanho informado
        check(unsafe { RegQueryValueExW(key.0, name.as_ptr(), null, &mut kind, units.as_mut_ptr().cast(), &mut size) })?;
        units.truncate(size as usize / 2);
        let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
        let text = String::from_utf16(&units[..end]).map_err(|_| io::Error::from(io::ErrorKind::InvalidData))?;
        Ok((text, kind))
    }

    pub fn write(path: &str, kind: u32) -> io::Result<()> {
        let (key, name, data) = (Key::open(KEY_SET_VALUE)?, wide("Path"), wide(path));
        // SAFETY: texto terminado em zero com o tamanho, em bytes, do próprio buffer
        check(unsafe { RegSetValueExW(key.0, name.as_ptr(), 0, kind, data.as_ptr().cast(), (data.len() * 2) as u32) })
    }

    /// Os terminais abertos daqui em diante já usam o PATH novo, sem sair da conta.
    pub fn announce() {
        let area = wide("Environment");
        // SAFETY: o texto vive durante a chamada, que não espera quem está travado
        unsafe {
            SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                0,
                area.as_ptr() as isize,
                SMTO_ABORTIFHUNG,
                TIMEOUT_MS,
                std::ptr::null_mut(),
            )
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIR: &str = r"C:\Users\ana\AppData\Local\app\bin";

    #[test]
    fn the_folder_goes_first_and_the_rest_of_the_path_is_untouched() {
        let dir = Path::new(DIR);
        let old = r"%USERPROFILE%\bin;;C:\a b\;C:\x";
        let new = with_dir_first(old, dir).unwrap();
        assert_eq!(new, format!("{DIR};{old}"));
        assert_eq!(with_dir_first(&new, dir), None, "já está certo");
        assert_eq!(without_dir(&new, dir).as_deref(), Some(old), "volta ao que era");
        assert_eq!(without_dir(old, dir), None);
        assert_eq!(with_dir_first("", dir).as_deref(), Some(DIR));
    }

    #[test]
    fn a_misplaced_or_repeated_entry_is_moved() {
        let dir = Path::new(DIR);
        let messy = format!(r"C:\x;{}\;C:\y;{DIR}", DIR.to_uppercase());
        assert_eq!(with_dir_first(&messy, dir).unwrap(), format!(r"{DIR};C:\x;C:\y"));
    }

    #[cfg(terminal_host_embedded)]
    #[test]
    fn the_embedded_commands_unpack_to_the_built_executable() {
        let built = include_bytes!("../terminal-host/dist/claude-codex-terminal.exe");
        let embedded = PAYLOAD.unwrap();
        assert_eq!(packed::unpack(embedded).unwrap(), built);
        assert!(embedded.len() < built.len() / 2, "vai comprimido");
    }

    #[test]
    fn only_installed_clis_get_a_command() {
        let dir = std::env::temp_dir().join(format!("ccu-comandos-{}", std::process::id()));
        assert!(write_commands(&dir, b"v1", |name| name != "codex3").unwrap());
        assert!(dir.join("claude.exe").is_file() && dir.join(HOST_EXE).is_file() && !dir.join("codex3.exe").exists());
        assert!(!write_commands(&dir, b"v1", |name| name != "codex3").unwrap());
        assert!(write_commands(&dir, b"v2", |name| name == "claude").unwrap());
        assert_eq!(std::fs::read(dir.join("claude.exe")).unwrap(), b"v2");
        assert!(!dir.join("codex.exe").exists(), "a CLI foi desinstalada");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Só leitura: o PATH de verdade tem de voltar inteiro.
    #[cfg(target_os = "windows")]
    #[test]
    fn reads_the_real_user_path() {
        let (path, _) = user_path::read().unwrap();
        assert!(!path.contains('\0'));
    }
}
