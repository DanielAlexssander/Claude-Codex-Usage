//! Salvar, fechar e reabrir com o Claude de verdade, só em janelas que o próprio teste abre.

use super::*;
use crate::recovery::actions::{confirming_gone, reopen_set, save_and_close};
use crate::recovery::codex::Rollouts;
use crate::recovery::{describe, launch, open_now};
use crate::sessions::{TerminalSession, TerminalState, Terminals};
use std::time::Duration;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use terminal_host::protocol::{DIRECT_VAR, SESSION_VAR};

const MARK: &str = "CCU_LIVE_MARK";

/// Só as janelas deste teste têm a marca: um terminal do usuário nunca é tocado.
fn ours(sessions: Vec<TerminalSession>, mark: &str) -> Vec<TerminalSession> {
    let pids: Vec<Pid> = sessions.iter().map(|s| Pid::from_u32(s.pid)).collect();
    let mut system = System::new();
    let details = ProcessRefreshKind::nothing().with_environ(UpdateKind::Always);
    system.refresh_processes_specifics(ProcessesToUpdate::Some(&pids), true, details);
    let wanted = format!("{MARK}={mark}");
    let marked = |pid: u32| {
        system.process(Pid::from_u32(pid)).is_some_and(|p| p.environ().iter().any(|v| v.to_string_lossy() == wanted))
    };
    sessions.into_iter().filter(|s| marked(s.pid)).collect()
}

fn wait_for(terminals: &Terminals, mark: &str, ids: &[String]) -> Vec<TerminalSession> {
    let ready = |s: &TerminalSession| {
        s.state == TerminalState::Idle && s.screen.is_some() && s.resume.session_id.as_ref().is_some_and(|id| ids.contains(id))
    };
    let mut last = Vec::new();
    for _ in 0..60 {
        std::thread::sleep(Duration::from_millis(500));
        last = ours(terminals.read(false), mark);
        if last.len() == ids.len() && last.iter().all(ready) {
            return last;
        }
    }
    let seen: Vec<_> = last.iter().map(|s| (s.pid, s.state, s.starting, s.resume.session_id.clone())).collect();
    panic!("não apareceram prontos: {seen:?}");
}

/// Cria duas conversas curtas (gasta um pouco do uso):
/// `CCU_LIVE_APP=<app.exe> CCU_LIVE_BIN=<pasta vazia> CCU_LIVE_DIR=<projeto>
/// cargo test live_save -- --ignored --nocapture`
#[test]
#[ignore]
fn live_save_close_and_reopen() {
    let dir = std::env::var("CCU_LIVE_DIR").unwrap();
    crate::intercept::install_files_for_test(&crate::intercept::dir().unwrap());
    let mark = format!("salvos-{}", std::process::id());
    std::env::set_var("PATH", crate::intercept::path_for_terminals().unwrap());
    std::env::remove_var(SESSION_VAR);
    let ids: Vec<String> = (1..=2).map(|n| format!("{:08x}-0000-4000-8000-{:012x}", std::process::id(), n)).collect();
    for id in &ids {
        let asked = std::process::Command::new(crate::system_dir::cmd_path())
            .args(["/C", "claude", "-p", "--model", "haiku", "--session-id", id, "Responda apenas: ok"])
            .current_dir(&dir)
            .env(DIRECT_VAR, "1")
            .output()
            .unwrap();
        assert!(asked.status.success(), "{}", String::from_utf8_lossy(&asked.stderr));
    }
    std::env::remove_var(DIRECT_VAR);
    std::env::set_var(MARK, &mark);

    let folder = std::env::temp_dir().join(&mark);
    std::fs::create_dir_all(&folder).unwrap();
    let shelf = Shelf::open(folder.join(SAVES_FILE));
    let terminals = Terminals::default();
    let open_one = |saved: &Saved| crate::terminal::reopen(&launch(saved));
    let close = |pid| confirming_gone(|| crate::closing::end(&terminals, pid), || drop(terminals.read(false)));
    let look = |pid| terminals.read(false).into_iter().find(|s| s.pid == pid).map(|s| s.state);
    let conversation = |id: &String| Saved {
        provider: Provider::Claude,
        profile: 0,
        cwd: dir.clone(),
        session: Some(id.clone()),
        chrome: false,
        code_mode: false,
        title: None,
        last_activity: None,
        reopened_at: None,
    };
    for id in &ids {
        open_one(&conversation(id)).unwrap();
    }

    for round in 1..=2 {
        let sessions = wait_for(&terminals, &mark, &ids);
        println!("volta {round}: abertos {:?}", sessions.iter().map(|s| (s.pid, s.host)).collect::<Vec<_>>());
        std::thread::sleep(Duration::from_secs(2));

        // o que já está aberto não abre de novo
        let set = SaveSet::new(None, round, false, ids.iter().map(conversation).collect());
        let again = reopen_set(&set, None, &open_now(sessions.clone(), &mut Rollouts::default()), open_one).unwrap();
        assert_eq!((again.opened, again.already_open), (0, 2));

        let described = describe(sessions, &mut Rollouts::default());
        let result = save_and_close(&shelf, described, None, false, look, close).unwrap();
        println!("volta {round}: {result:?}");
        assert_eq!((result.closed, result.kept.len(), result.busy.len()), (2, 0, 0));
        assert!(ours(terminals.read(false), &mark).is_empty(), "continuam abertos");
        if round == 2 {
            break;
        }

        // do disco, como depois de reiniciar o app
        let stored = Shelf::open(folder.join(SAVES_FILE)).all().unwrap();
        let back = reopen_set(&stored.list[0], None, &[], open_one).unwrap();
        assert_eq!((back.opened, back.failures.len()), (2, 0));
        assert_eq!(Shelf::open(folder.join(SAVES_FILE)).all().unwrap(), stored, "o salvo continua lá");
    }
    std::fs::remove_dir_all(&folder).unwrap();
}

/// Só lê os terminais abertos; o salvo vai para uma pasta temporária:
/// `cargo test live_open_terminals_are_all_saved -- --ignored --nocapture`.
#[test]
#[ignore = "lê os terminais abertos"]
fn live_open_terminals_are_all_saved() {
    let sessions = crate::sessions::open_sessions(&mut sysinfo::System::new());
    let open = sessions.len();
    let folder = std::env::temp_dir().join(format!("ccu-todos-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let described = describe(sessions, &mut Rollouts::default());
    let result = crate::recovery::actions::save(&Shelf::open(folder.join(SAVES_FILE)), described, None);
    std::fs::remove_dir_all(&folder).unwrap();
    let result = result.unwrap();
    let saved = result.saved.unwrap().terminals.len();
    println!("abertos {open}, salvos {saved}, de fora {}, a conferir {}", result.kept.len(), result.unsure.len());
    assert_eq!(saved, open);
}
