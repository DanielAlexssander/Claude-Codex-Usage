//! Abrir um terminal pelo app não tira o usuário da janela "Terminais". O Windows passa o foco para a
//! janela que nasce; quando isso acontece, o app volta para a frente.

use crate::monitor;
use std::collections::HashSet;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};
use tauri::AppHandle;

const POLL: Duration = Duration::from_millis(40);
/// Tempo para a janela do último terminal aparecer.
const APPEARS: Duration = Duration::from_secs(8);
/// Com o Windows Terminal em abas a janela já existia. Só logo depois de abrir: mais tarde, quem a trouxe
/// para a frente foi o usuário.
const TAB_APPEARS: Duration = Duration::from_secs(3);
/// A janela que nasce pode pedir o foco mais de uma vez; depois disso, quem a escolheu foi o usuário.
const INSISTS: Duration = Duration::from_millis(700);

/// Decide quando devolver o foco, sem depender do Windows.
struct Keeper {
    existing: HashSet<isize>,
    /// janelas de que o foco já foi tirado, e quando foi a primeira vez
    handled: Vec<(isize, Instant)>,
}

impl Keeper {
    fn new(existing: HashSet<isize>) -> Self {
        Self { existing, handled: Vec::new() }
    }

    /// `front`: o terminal que está na frente agora. `opened`: quando o último terminal foi aberto.
    fn takes_back(&mut self, front: isize, opened: Instant, now: Instant) -> bool {
        if let Some((_, first)) = self.handled.iter().find(|(window, _)| *window == front) {
            return now.duration_since(*first) < INSISTS;
        }
        if self.existing.contains(&front) && now.duration_since(opened) >= TAB_APPEARS {
            return false;
        }
        self.handled.push((front, now));
        true
    }
}

/// Abre a janela "Terminais" (ou a traz para a frente), roda `open`, que abre um ou mais terminais, e a
/// mantém na frente enquanto eles aparecem. Bloqueia só durante `open`.
pub fn stay_on_monitor<T>(app: &AppHandle, open: impl FnOnce() -> T) -> T {
    // fora do Windows essa janela não lê os terminais: o foco fica com o que abriu
    if !cfg!(windows) {
        return open();
    }
    if let Err(e) = monitor::open(app) {
        crate::diag_log(&format!("foco: {e}"));
        return open();
    }
    let (done, finished) = mpsc::channel::<()>();
    let keeper = Keeper::new(windows::terminals());
    let app = app.clone();
    std::thread::spawn(move || watch(&app, keeper, &finished));
    let result = open();
    // o vigia pode já ter saído, se a janela foi fechada
    let _ = done.send(());
    result
}

fn watch(app: &AppHandle, mut keeper: Keeper, finished: &mpsc::Receiver<()>) {
    let mut opening = true;
    let mut opened = Instant::now();
    while opening || opened.elapsed() < APPEARS {
        if opening {
            match finished.recv_timeout(POLL) {
                Ok(()) | Err(RecvTimeoutError::Disconnected) => opening = false,
                Err(RecvTimeoutError::Timeout) => {}
            }
            opened = Instant::now();
        } else {
            std::thread::sleep(POLL);
        }
        let Some(front) = windows::front_terminal() else { continue };
        if keeper.takes_back(front, opened, Instant::now()) && !monitor::bring_back(app) {
            return;
        }
    }
}

#[cfg(target_os = "windows")]
mod windows {
    use std::collections::HashSet;
    use windows_sys::core::BOOL;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, TRUE};
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetClassNameW, GetForegroundWindow, IsWindowVisible};

    /// Windows Terminal e console clássico.
    const CLASSES: [&str; 2] = ["CASCADIA_HOSTING_WINDOW_CLASS", "ConsoleWindowClass"];

    fn is_terminal(window: HWND) -> bool {
        let mut name = [0u16; 64];
        // SAFETY: o tamanho informado é o do próprio vetor; uma janela que não existe mais devolve 0.
        let len = unsafe { GetClassNameW(window, name.as_mut_ptr(), name.len() as i32) };
        let name = String::from_utf16_lossy(&name[..usize::try_from(len).unwrap_or(0)]);
        CLASSES.contains(&name.as_str())
    }

    /// O terminal que está na frente, se é um terminal.
    pub fn front_terminal() -> Option<isize> {
        // SAFETY: consulta sem ponteiros.
        let front = unsafe { GetForegroundWindow() };
        (!front.is_null() && is_terminal(front)).then_some(front as isize)
    }

    /// Janelas de terminal abertas agora.
    pub fn terminals() -> HashSet<isize> {
        unsafe extern "system" fn add(window: HWND, found: LPARAM) -> BOOL {
            // SAFETY: `found` é o `HashSet` de `terminals`, vivo durante o `EnumWindows`, que é síncrono.
            let found = unsafe { &mut *(found as *mut HashSet<isize>) };
            // SAFETY: consulta sem ponteiros.
            if unsafe { IsWindowVisible(window) } != 0 && is_terminal(window) {
                found.insert(window as isize);
            }
            TRUE
        }
        let mut found = HashSet::new();
        // SAFETY: a rotina só usa o ponteiro durante esta chamada.
        unsafe { EnumWindows(Some(add), &raw mut found as LPARAM) };
        found
    }
}

#[cfg(not(target_os = "windows"))]
mod windows {
    use std::collections::HashSet;

    pub fn front_terminal() -> Option<isize> {
        None
    }
    pub fn terminals() -> HashSet<isize> {
        HashSet::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD: isize = 1;
    const NEW: isize = 2;

    #[test]
    fn only_the_window_that_was_just_opened_loses_the_focus() {
        let opened = Instant::now();
        let at = |ms| opened + Duration::from_millis(ms);
        let mut keeper = Keeper::new(HashSet::from([OLD]));
        assert!(keeper.takes_back(NEW, opened, at(5_000)), "o Windows Terminal pode demorar a abrir");
        assert!(keeper.takes_back(NEW, opened, at(5_400)), "pediu o foco de novo ao terminar de abrir");
        assert!(!keeper.takes_back(NEW, opened, at(6_000)), "o usuário clicou nela");
        assert!(!keeper.takes_back(OLD, opened, at(6_000)), "o usuário foi para outro terminal");
    }

    #[test]
    fn a_new_tab_in_an_open_window_also_loses_the_focus() {
        let opened = Instant::now();
        let mut keeper = Keeper::new(HashSet::from([OLD]));
        assert!(keeper.takes_back(OLD, opened, opened + Duration::from_secs(1)));
    }
}
