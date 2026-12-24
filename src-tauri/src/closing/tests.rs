use super::*;

fn shell(line: &[&str]) -> bool {
    is_interactive_shell(&line.iter().map(|s| s.to_string()).collect::<Vec<_>>())
}

#[test]
fn only_shells_waiting_for_commands_are_closed() {
    for open in [
        &[r"C:\Windows\System32\cmd.exe"][..],
        &[r"C:\Windows\System32\cmd.exe", "/K", "claude", "--chrome"],
        &["CMD.EXE", "/d", "/k", "codex"],
        &["powershell.exe"],
        &["powershell.exe", "-NoLogo", "-ExecutionPolicy", "Bypass"],
        &[r"C:\Program Files\PowerShell\7\pwsh.exe", "-noexit", "-command", "try { . x.ps1 } catch {}"],
        &[r"C:\Program Files\Git\bin\bash.exe", "--login", "-i"],
        &["bash"],
    ] {
        assert!(shell(open), "{open:?}");
    }
    for script in [
        &["cmd.exe", "/d", "/s", "/c", "npm run ia"][..],
        &["cmd.exe", "/C", "meu.bat"],
        &["powershell.exe", "-File", "ia.ps1"],
        &["powershell.exe", "-ExecutionPolicy", "Bypass", "ia.ps1"],
        &["pwsh.exe", "-c", "claude"],
        &["bash.exe", "-c", "claude"],
        &["bash.exe", "ia.sh"],
        &["node.exe", "index.js"],
        &["explorer.exe"],
        &[],
    ] {
        assert!(!shell(script), "{script:?}");
    }
}

#[test]
fn the_shells_around_the_cli_are_closed_from_the_inside_out() {
    let (cli, node, inner, outer, script, far) = ((9, 90), (8, 80), (7, 70), (6, 60), (5, 50), (4, 40));
    let chain = [(cli, false), (node, false), (inner, true), (outer, true), (script, false), (far, true)];
    assert_eq!(split(&chain), Around { inner: vec![cli, node], shells: vec![inner, outer] });
    assert_eq!(split(&[(cli, false)]), Around { inner: vec![cli], shells: vec![] }, "janela só da CLI: fecha sozinha");
}

/// Com o Claude de verdade, em janelas que o próprio teste abre (nada é enviado à IA):
/// `CCU_LIVE_APP=<app.exe> CCU_LIVE_BIN=<pasta vazia> CCU_LIVE_DIR=<projeto>
/// cargo test live_end -- --ignored --nocapture`
#[cfg(windows)]
#[test]
#[ignore]
fn live_end() {
    use crate::sessions::{TerminalSession, TerminalState};
    use std::os::windows::process::CommandExt;
    use terminal_host::protocol::{DIRECT_VAR, SESSION_VAR};
    const MARK: &str = "CCU_LIVE_MARK";
    let dir = std::env::var("CCU_LIVE_DIR").unwrap();
    crate::intercept::install_files_for_test(&crate::intercept::dir().unwrap());
    let path = crate::intercept::path_for_terminals().unwrap();
    let terminals = Terminals::default();
    let cmd = crate::system_dir::cmd_path();
    let cmd_text = cmd.to_str().unwrap();
    let nested = ["powershell.exe", "-NoProfile", "-NoExit", "-Command", "cmd /K claude"];
    for (name, line, direct, shells) in [
        ("mantido, no cmd", &[cmd_text, "/K", "claude"][..], false, 1),
        ("mantido, no PowerShell", &["powershell.exe", "-NoProfile", "-NoExit", "-Command", "claude"], false, 1),
        ("mantido, cmd dentro do PowerShell", &nested, false, 2),
        ("espelhado, no cmd", &[cmd_text, "/K", "claude"], true, 1),
    ] {
        let mark = format!("{}-{}", std::process::id(), name.len());
        let mut start = std::process::Command::new(&cmd);
        start.args(["/C", "start"]).raw_arg("\"teste-ccu\"").args(line);
        start.current_dir(&dir).env("PATH", &path).env_remove(SESSION_VAR).env_remove(DIRECT_VAR).env(MARK, &mark);
        if direct {
            start.env(DIRECT_VAR, "1");
        }
        start.creation_flags(0x0800_0000).status().unwrap();
        // só a janela deste teste tem a marca: um terminal do usuário nunca é tocado
        let ours = |pid: u32| {
            let mut system = System::new();
            let details = ProcessRefreshKind::nothing().with_environ(UpdateKind::Always);
            system.refresh_processes_specifics(ProcessesToUpdate::Some(&[Pid::from_u32(pid)]), true, details);
            let wanted = format!("{MARK}={mark}");
            system.process(Pid::from_u32(pid)).is_some_and(|p| p.environ().iter().any(|v| v.to_string_lossy() == wanted))
        };
        let ready = |s: &TerminalSession| s.state == TerminalState::Idle && s.screen.is_some() && ours(s.pid);
        let session = (0..60)
            .find_map(|_| {
                std::thread::sleep(Duration::from_millis(500));
                terminals.read(false).into_iter().find(ready)
            })
            .unwrap_or_else(|| panic!("{name}: não apareceu"));
        assert_eq!(session.host.is_some(), !direct, "{name}");
        std::thread::sleep(Duration::from_secs(2));
        let mut system = System::new();
        let shown = session.host.map_or(vec![session.pid], hosted::window_viewers);
        let window = around(&terminals, &mut system, shown[0]);
        println!("{name}: {window:?}");
        assert_eq!(window.shells.len(), shells, "{name}");

        let at = std::time::Instant::now();
        assert_eq!(end(&terminals, session.pid), Ok(()), "{name}");
        println!("{name}: fechou em {:?}", at.elapsed());
        for (pid, started) in window.inner.into_iter().chain(window.shells) {
            assert_ne!(start_time(&mut system, pid), Some(started), "{name}: {pid} continua aberto");
        }
    }
}
