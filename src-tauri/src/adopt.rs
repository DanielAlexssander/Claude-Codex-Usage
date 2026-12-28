//! "Trazer para o app": um terminal aberto sem passar pelos comandos interceptados só pode ser
//! espelhado. Aqui a CLI dele é encerrada (como o usuário faria, com Ctrl+C) e a mesma conversa
//! recomeça num terminal que o app mantém.

use crate::closing::{close_cli, start_time, BETWEEN};
use crate::sessions::{TerminalSession, TerminalState, Terminals};
use crate::{hosted, recovery, terminal};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use terminal_host::locate::COMMANDS;

/// Quantos processos subir à procura do `cmd` da janela.
const MAX_ANCESTORS: usize = 5;

const BUSY: &str = "Espere a IA terminar o que está fazendo: trazer para o app encerra e retoma a conversa.";
const STILL_OPEN: &str =
    "A IA não encerrou neste terminal, então nada mudou. Encerre-a na janela original e abra de novo com o comando de sempre.";

fn check(session: &TerminalSession) -> Result<(), String> {
    if session.host.is_some() {
        return Err("Este terminal já está no app.".into());
    }
    if !matches!(session.state, TerminalState::Idle | TerminalState::Limited) {
        return Err(BUSY.into());
    }
    Ok(())
}

/// Bloqueia até a conversa reaparecer. Devolve o host do terminal novo.
pub fn adopt(terminals: &Terminals, pid: u32) -> Result<u32, String> {
    // a lista pode ter alguns segundos: a IA pode ter começado a trabalhar nesse meio-tempo
    terminals.read(false);
    let session = terminals.session(pid)?;
    check(&session)?;
    // antes de encerrar: o que falta para reabrir tem de ser conhecido
    let launch = recovery::launch_of(session)?;
    let mut system = System::new();
    let started = start_time(&mut system, pid).ok_or(crate::sessions::GONE)?;
    let shell = app_shell(&mut system, pid);
    if !close_cli(terminals, &mut system, (pid, started)) {
        return Err(STILL_OPEN.into());
    }
    if let Some(shell) = shell {
        // a janela que o app abriu só para esta CLI não tem mais uso
        std::thread::sleep(BETWEEN);
        if let Err(e) = terminals.leave_shell(shell) {
            crate::diag_log(&format!("fechar a janela original: {e}"));
        }
    }
    let host = terminal::open_hosted(&launch)?;
    hosted::begin(host)?;
    Ok(host)
}

/// O `cmd /K <cli>` que o app abriu para esta sessão, se foi assim que ela nasceu.
fn app_shell(system: &mut System, pid: u32) -> Option<u32> {
    let details = ProcessRefreshKind::nothing().without_tasks().with_cmd(UpdateKind::Always);
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, details);
    let parent = |p: &Pid| system.process(*p)?.parent();
    std::iter::successors(Some(Pid::from_u32(pid)), parent)
        .take(MAX_ANCESTORS)
        .find(|p| {
            let args = system.process(*p).map(|p| p.cmd().iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>());
            args.is_some_and(|args| is_app_shell(&args))
        })
        .map(Pid::as_u32)
}

fn is_app_shell(args: &[String]) -> bool {
    let [program, flag, command, ..] = args else { return false };
    program.to_lowercase().ends_with("cmd.exe") && flag.eq_ignore_ascii_case("/K") && COMMANDS.contains(&command.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_window_opened_by_the_app_is_closed() {
        let args = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(is_app_shell(&args(&[r"C:\Windows\System32\cmd.exe", "/K", "claude", "--chrome"])));
        assert!(!is_app_shell(&args(&[r"C:\Windows\System32\cmd.exe"])), "um cmd do usuário fica aberto");
        assert!(!is_app_shell(&args(&["cmd.exe", "/K", "meu-script"])));
        assert!(!is_app_shell(&args(&["powershell.exe", "-NoExit", "claude"])));
    }

    #[test]
    fn a_busy_or_kept_terminal_is_refused() {
        let idle = crate::sessions::sample_session();
        assert!(check(&idle).is_ok());
        assert_eq!(check(&TerminalSession { state: TerminalState::Working, ..idle.clone() }).unwrap_err(), BUSY);
        assert!(check(&TerminalSession { state: TerminalState::Unknown, ..idle.clone() }).is_err());
        assert!(check(&TerminalSession { host: Some(3), ..idle }).is_err());
    }

    /// Com o Claude de verdade, numa janela que o próprio teste abre (nada é enviado à IA):
    /// `CCU_LIVE_APP=<app.exe> CCU_LIVE_BIN=<pasta vazia> CCU_LIVE_DIR=<projeto>
    /// cargo test live_adopt -- --ignored --nocapture`
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn live_adopt() {
        use std::time::Duration;
        use std::os::windows::process::CommandExt;
        use terminal_host::protocol::{Viewer, DIRECT_VAR};
        let dir = std::env::var("CCU_LIVE_DIR").unwrap();
        crate::intercept::install_files_for_test(&crate::intercept::dir().unwrap());
        let terminals = Terminals::default();
        let before: Vec<u32> = terminals.read(false).iter().map(|s| s.pid).collect();
        let cmd = crate::system_dir::cmd_path();
        std::process::Command::new(&cmd)
            .args(["/C", "start"]).raw_arg("\"teste-ccu\"").arg(&cmd).args(["/K", "claude"])
            .current_dir(&dir).env(DIRECT_VAR, "1").creation_flags(0x0800_0000).status().unwrap();
        let wait = |what: &str, find: &dyn Fn(&TerminalSession) -> bool| {
            for _ in 0..40 {
                std::thread::sleep(Duration::from_millis(500));
                if let Some(s) = terminals.read(false).into_iter().find(|s| find(s)) {
                    return s;
                }
            }
            panic!("não apareceu: {what}");
        };
        // só a janela deste teste tem a variável: um terminal do usuário nunca é tocado
        let ours = |pid: u32| {
            let mut system = System::new();
            let details = ProcessRefreshKind::nothing().with_environ(UpdateKind::Always);
            system.refresh_processes_specifics(ProcessesToUpdate::Some(&[Pid::from_u32(pid)]), true, details);
            system.process(Pid::from_u32(pid)).is_some_and(|p| p.environ().iter().any(|v| v.to_string_lossy() == format!("{DIRECT_VAR}=1")))
        };
        let first = wait("a sessão aberta", &|s| !before.contains(&s.pid) && s.state == TerminalState::Idle && s.screen.is_some() && ours(s.pid));
        assert_eq!(first.host, None);
        std::thread::sleep(Duration::from_secs(2));
        let shell = app_shell(&mut System::new(), first.pid).expect("o cmd da janela");
        println!("aberta: {} no cmd {shell}", first.pid);

        let host = adopt(&terminals, first.pid).unwrap();
        println!("host novo: {host}");
        let second = wait("a sessão no app", &|s| s.host == Some(host));
        assert!(!second.has_window, "ninguém mostra este terminal numa janela");
        assert_eq!(second.project, first.project);
        assert_eq!(start_time(&mut System::new(), shell), None, "a janela original fechou");
        assert!(second.screen.is_some(), "o cartão mostra a tela");

        terminal::show_hosted(host, "teste ccu").unwrap();
        wait("a janela nova", &|s| s.host == Some(host) && s.has_window);
        let window = hosted::window_viewer(host).unwrap();
        assert!(terminals.window_of_process(window).is_some(), "a janela pode ser trazida para a frente");
        assert_eq!(hosted::statuses(&[host])[&host].attached[0].viewer, Viewer::Window);

        tauri::async_runtime::block_on(hosted::end(host)).unwrap();
        std::thread::sleep(Duration::from_secs(1));
        assert!(terminals.read(false).iter().all(|s| s.host != Some(host)), "encerrado pelo app");
    }
}
