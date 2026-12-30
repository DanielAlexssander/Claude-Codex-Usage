//! A passagem da versão antiga para a nova: a antiga abre a nova e sai; a nova espera por isso.
//!
//! O reinício do Tauri não serve aqui: ele abre o app por um caminho `\\?\C:\…`, que iria parar no
//! registro do "iniciar com o sistema" e no menu do botão direito.

use crate::diag_log;
use std::ffi::OsString;
use std::path::Path;
use std::process::Command;

const UPDATED_FROM: &str = "--updated-from";
const AUTOSTART: &str = "--autostart";
#[cfg(windows)]
const WAIT_MS: u32 = 20_000;

/// Abre a versão nova. Ela entra calada (`--autostart`), sem abrir o painel por cima do usuário.
pub fn relaunch(exe: &Path) {
    let pid = std::process::id().to_string();
    match Command::new(exe).args([AUTOSTART, UPDATED_FROM, &pid]).spawn() {
        Ok(_) => diag_log("atualização: abrindo a versão nova"),
        Err(e) => diag_log(&format!("atualização: a versão nova não abriu: {e}")),
    }
}

/// O processo que abriu este depois de se atualizar, se foi o caso.
pub fn previous(args: &[OsString]) -> Option<u32> {
    let at = args.iter().position(|a| a == UPDATED_FROM)?;
    args.get(at + 1)?.to_str()?.parse().ok()
}

/// Espera a versão antiga sair: até lá ela ainda segura a instância única, o atalho e o arquivo.
#[cfg(windows)]
pub fn wait_for(pid: u32) {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
    // SAFETY: só pede para esperar o processo; um pid que já saiu devolve nulo, tratado abaixo
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if handle.is_null() {
        return;
    }
    // SAFETY: o identificador é válido e é fechado uma única vez, logo depois da espera
    let ended = unsafe {
        let ended = WaitForSingleObject(handle, WAIT_MS) == WAIT_OBJECT_0;
        CloseHandle(handle);
        ended
    };
    if !ended {
        diag_log("atualização: a versão antiga demorou a sair");
    }
}

#[cfg(not(windows))]
pub fn wait_for(_pid: u32) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn finds_who_opened_the_new_version() {
        assert_eq!(previous(&args(&[AUTOSTART, UPDATED_FROM, "1234"])), Some(1234));
        for list in [&[][..], &[AUTOSTART], &[UPDATED_FROM], &[UPDATED_FROM, "x"], &["1234"]] {
            assert_eq!(previous(&args(list)), None, "{list:?}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn waits_until_the_previous_process_ends() {
        let mut child = Command::new(r"C:\Windows\System32\PING.EXE")
            .args(["-n", "2", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        wait_for(child.id());
        assert!(child.try_wait().unwrap().is_some());
        // quem já saiu não faz esperar
        wait_for(child.id());
    }
}
