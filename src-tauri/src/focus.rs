//! Abrir um terminal pelo app não tira o usuário da janela em que ele está: a que nasce é minimizada, e o
//! foco volta para a que estava na frente. `start /MIN` não serve: o Windows abriria o console clássico no
//! lugar do Windows Terminal.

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
/// O Windows Terminal, ao terminar de abrir, mostra de novo a janela minimizada. Quieta por esse tempo,
/// quem a mostrar foi o usuário.
const SETTLES: Duration = Duration::from_secs(1);
const INSISTS_AT_MOST: Duration = Duration::from_secs(5);

/// Uma janela em que o app mexeu: quando foi a primeira vez e a última.
struct Handled {
    window: isize,
    first: Instant,
    last: Instant,
}

impl Handled {
    fn settled(&self, now: Instant) -> bool {
        now.duration_since(self.last) >= SETTLES || now.duration_since(self.first) >= INSISTS_AT_MOST
    }
}

/// Decide em que janelas mexer, sem depender do Windows.
struct Keeper {
    existing: HashSet<isize>,
    created: Vec<Handled>,
    tabbed: Vec<Handled>,
}

impl Keeper {
    fn new(existing: HashSet<isize>) -> Self {
        Self { existing, created: Vec::new(), tabbed: Vec::new() }
    }

    /// Se `shown`, um terminal à mostra, deve ser minimizado: só os que o app abriu, até `expected` janelas.
    fn minimizes(&mut self, shown: isize, expected: usize, now: Instant) -> bool {
        let known = self.created.iter().any(|h| h.window == shown);
        if self.existing.contains(&shown) || (!known && self.created.len() >= expected) {
            return false;
        }
        insists(&mut self.created, shown, now)
    }

    /// Se o foco deve sair de `front`: um terminal de antes que ganhou uma aba. Minimizá-lo esconderia as
    /// outras abas. `opened`: quando o último terminal foi aberto.
    fn takes_back(&mut self, front: isize, opened: Instant, now: Instant) -> bool {
        self.existing.contains(&front)
            && now.duration_since(opened) < TAB_APPEARS
            && insists(&mut self.tabbed, front, now)
    }

    /// As `expected` janelas já apareceram e ficaram minimizadas.
    fn done(&self, expected: usize, now: Instant) -> bool {
        self.created.len() >= expected && self.created.iter().all(|h| h.settled(now))
    }
}

/// Anota mais uma vez em `window`; `false` se ela já tinha sossegado.
fn insists(handled: &mut Vec<Handled>, window: isize, now: Instant) -> bool {
    match handled.iter_mut().find(|h| h.window == window) {
        Some(h) if h.settled(now) => return false,
        Some(h) => h.last = now,
        None => handled.push(Handled { window, first: now, last: now }),
    }
    true
}

/// Abre a janela "Agentes" (ou a traz para a frente), roda `open`, que abre um ou mais terminais, e
/// minimiza os que aparecem. `opened`: quantos `open` abriu. Bloqueia só durante `open`.
pub fn stay_on_monitor<T>(app: &AppHandle, open: impl FnOnce() -> T, opened: impl FnOnce(&T) -> usize) -> T {
    // fora do Windows essa janela não lê os terminais: o foco fica com o que abriu
    if !cfg!(windows) {
        return open();
    }
    if let Err(e) = monitor::open(app) {
        crate::diag_log(&format!("foco: {e}"));
        return open();
    }
    let app = app.clone();
    watching(move || monitor::bring_back(&app), open, opened)
}

/// O mesmo, sem abrir a janela "Agentes". Um terminal que nasce como aba de uma janela já aberta fica à mostra.
pub fn keep_minimized<T>(open: impl FnOnce() -> T, opened: impl FnOnce(&T) -> usize) -> T {
    if !cfg!(windows) {
        return open();
    }
    watching(|| true, open, opened)
}

fn watching<T>(
    bring_back: impl Fn() -> bool + Send + 'static,
    open: impl FnOnce() -> T,
    opened: impl FnOnce(&T) -> usize,
) -> T {
    let (count, finished) = mpsc::channel();
    let keeper = Keeper::new(windows::terminals());
    std::thread::spawn(move || watch(keeper, &finished, bring_back));
    let result = open();
    // o vigia pode já ter saído, se a janela foi fechada
    let _ = count.send(opened(&result));
    result
}

/// `bring_back` devolve o foco à janela "Agentes"; `false` se ela não está mais aberta.
fn watch(mut keeper: Keeper, finished: &mpsc::Receiver<usize>, bring_back: impl Fn() -> bool) {
    let mut expected = None;
    let mut opened = Instant::now();
    while expected.is_none() || opened.elapsed() < APPEARS {
        if expected.is_none() {
            match finished.recv_timeout(POLL) {
                Ok(count) => expected = Some(count),
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
            }
            opened = Instant::now();
        } else {
            std::thread::sleep(POLL);
        }
        let now = Instant::now();
        for shown in windows::shown_terminals() {
            if keeper.minimizes(shown, expected.unwrap_or(usize::MAX), now) {
                windows::minimize(shown);
            }
        }
        if windows::front_terminal().is_some_and(|front| keeper.takes_back(front, opened, now)) && !bring_back() {
            return;
        }
        if expected.is_some_and(|count| keeper.done(count, now)) {
            return;
        }
    }
}

#[cfg(target_os = "windows")]
mod windows {
    use std::collections::HashSet;
    use windows_sys::core::BOOL;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, TRUE};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetForegroundWindow, IsIconic, IsWindowVisible, ShowWindowAsync, SW_MINIMIZE,
    };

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

    /// As que não estão minimizadas.
    pub fn shown_terminals() -> HashSet<isize> {
        // SAFETY: consulta sem ponteiros.
        terminals().into_iter().filter(|&window| unsafe { IsIconic(window as HWND) } == 0).collect()
    }

    /// Minimiza e passa o foco à janela que estava na frente antes. Não espera o outro programa.
    pub fn minimize(window: isize) {
        // SAFETY: aceita qualquer valor de HWND; janela que não existe mais é recusada.
        unsafe { ShowWindowAsync(window as HWND, SW_MINIMIZE) };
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
    pub fn shown_terminals() -> HashSet<isize> {
        HashSet::new()
    }
    pub fn minimize(_window: isize) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD: isize = 1;
    const NEW: isize = 2;

    const OTHER: isize = 3;

    #[test]
    fn only_the_windows_the_app_opened_are_minimized() {
        let now = Instant::now();
        let mut keeper = Keeper::new(HashSet::from([OLD]));
        assert!(!keeper.minimizes(OLD, 1, now), "já estava aberta");
        assert!(keeper.minimizes(NEW, 1, now));
        assert!(!keeper.minimizes(OTHER, 1, now), "o usuário abriu outra enquanto isso");
    }

    #[test]
    fn insists_until_the_window_settles_and_then_leaves_it_to_the_user() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut keeper = Keeper::new(HashSet::new());
        assert!(!keeper.done(1, at(0)), "ainda não apareceu");
        assert!(keeper.minimizes(NEW, 1, at(0)));
        assert!(keeper.minimizes(NEW, 1, at(900)), "o Windows Terminal a mostrou de novo");
        assert!(!keeper.done(1, at(1_800)));
        assert!(keeper.done(1, at(1_900)));
        assert!(!keeper.minimizes(NEW, 1, at(2_000)), "o usuário a abriu");
    }

    #[test]
    fn gives_up_on_a_window_that_does_not_stay_minimized() {
        let start = Instant::now();
        let mut keeper = Keeper::new(HashSet::new());
        let insisted = (0..200).filter(|i| keeper.minimizes(NEW, 1, start + POLL * *i)).count();
        assert_eq!(insisted as u32, INSISTS_AT_MOST.as_millis() as u32 / POLL.as_millis() as u32);
    }

    #[test]
    fn a_new_tab_in_an_open_window_only_loses_the_focus() {
        let opened = Instant::now();
        let mut keeper = Keeper::new(HashSet::from([OLD]));
        assert!(keeper.takes_back(OLD, opened, opened + Duration::from_secs(1)));
        assert!(!keeper.takes_back(OLD, opened, opened + TAB_APPEARS), "o usuário foi para ela");
        assert!(!keeper.takes_back(NEW, opened, opened), "a que nasceu é minimizada");
    }

    /// Abre um terminal de verdade, que fecha sozinho.
    #[cfg(windows)]
    fn open_real_terminal() {
        use std::os::windows::process::CommandExt;
        let mut cmd = std::process::Command::new(crate::system_dir::cmd_path());
        cmd.args(["/C", "start"]).raw_arg("\"teste ccu\"").args(["cmd", "/C", "ping -n 12 127.0.0.1 >nul"]);
        cmd.creation_flags(0x0800_0000).status().unwrap();
    }

    /// Abre dois terminais de verdade, que fecham sozinhos: `cargo test live_new_terminals -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore = "abre janelas"]
    fn live_new_terminals_end_minimized() {
        let before = windows::terminals();
        let shown = windows::shown_terminals();
        let (count, finished) = mpsc::channel();
        let keeper = Keeper::new(before.clone());
        let watcher = std::thread::spawn(move || watch(keeper, &finished, || true));
        for _ in 0..2 {
            open_real_terminal();
        }
        count.send(2).unwrap();
        let started = Instant::now();
        watcher.join().unwrap();
        println!("sossegou em {:?}", started.elapsed());
        assert_eq!(windows::terminals().difference(&before).count(), 2, "as duas abriram");
        assert_eq!(windows::shown_terminals().difference(&before).count(), 0, "e ficaram minimizadas");
        assert!(shown.is_subset(&windows::shown_terminals()), "as que já estavam abertas não mudaram");
        assert!(windows::front_terminal().is_none_or(|front| before.contains(&front)));
    }

    /// Como na volta de uma queda de luz, sem a janela "Agentes": quatro terminais de verdade, que fecham
    /// sozinhos. `cargo test live_reopened_terminals -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore = "abre janelas"]
    fn live_reopened_terminals_end_minimized_without_the_agents_window() {
        let before = windows::terminals();
        let shown = windows::shown_terminals();
        let opened = keep_minimized(
            || {
                for _ in 0..4 {
                    open_real_terminal();
                    std::thread::sleep(Duration::from_millis(400));
                }
                4
            },
            |count| *count,
        );
        assert_eq!(opened, 4, "devolve o resultado de quem abriu");
        std::thread::sleep(Duration::from_secs(4));
        assert_eq!(windows::terminals().difference(&before).count(), 4, "as quatro abriram");
        assert_eq!(windows::shown_terminals().difference(&before).count(), 0, "e ficaram minimizadas");
        assert!(shown.is_subset(&windows::shown_terminals()), "as que já estavam abertas não mudaram");
    }
}
