use super::*;

const ID: &str = "0a1b2c3d-1111-2222-3333-444455556666";
const FIRST: &str = "2026-12-23T22:03:22.500Z";

fn ms(time: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(time).unwrap().timestamp_millis()
}

fn line(kind: &str, time: &str, extra: &str) -> String {
    format!("{{\"type\":\"{kind}\",\"timestamp\":\"{time}\"{extra}}}\n")
}

struct Projects(PathBuf);

impl Projects {
    fn new(name: &str) -> Self {
        let base = std::env::temp_dir().join(format!("ccu-registro-{name}-{}", std::process::id()));
        std::fs::create_dir_all(base.join("F--projeto")).unwrap();
        Projects(base)
    }
    fn write(&self, text: &str) {
        std::fs::write(self.0.join("F--projeto").join(format!("{ID}.jsonl")), text).unwrap();
    }
    fn read(&self, transcripts: &mut Transcripts) -> Option<i64> {
        self.last(transcripts).answered
    }
    fn last(&self, transcripts: &mut Transcripts) -> Last {
        transcripts.last(std::slice::from_ref(&self.0), ID).unwrap_or_default()
    }
}

impl Drop for Projects {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn compacting_an_idle_conversation_is_not_an_answer() {
    let projects = Projects::new("compacta");
    let mut transcripts = Transcripts::default();
    assert_eq!(projects.read(&mut transcripts), None, "conversa ainda sem registro");

    let task = line("user", "2026-12-23T22:01:18Z", "") + &line("assistant", FIRST, "");
    projects.write(&task);
    assert_eq!(projects.read(&mut transcripts), Some(ms(FIRST)));

    // como o Claude Code grava: o marco, o resumo como texto do usuário, anexos grandes e um aviso
    let attachment = line("attachment", "2026-12-23T22:57:49Z", &format!(",\"x\":\"{}\"", "ã".repeat(60_000)));
    let compacted = task.clone()
        + &line("system", "2026-12-23T22:57:49Z", ",\"subtype\":\"compact_boundary\"")
        + &line("user", "2026-12-23T22:57:48Z", ",\"message\":{\"content\":\"\\\"type\\\":\\\"assistant\\\"\"}")
        + &attachment.repeat(4)
        + &line("assistant", "2026-12-23T22:57:49Z", ",\"isSidechain\":true")
        + &line("system", "2026-12-23T22:57:49Z", ",\"subtype\":\"informational\"");
    projects.write(&compacted);
    assert_eq!(projects.read(&mut transcripts), Some(ms(FIRST)), "a última resposta continua a mesma");

    let next = "2026-12-23T23:10:00Z";
    projects.write(&(compacted + &line("assistant", next, "") + "{\"type\":\"assis"));
    assert_eq!(projects.read(&mut transcripts), Some(ms(next)), "a linha pela metade não atrapalha");
}

#[test]
fn running_out_of_usage_is_not_an_answer() {
    let projects = Projects::new("limite");
    let mut transcripts = Transcripts::default();
    let limit = |extra: &str| line("assistant", "2026-12-24T04:13:36Z", &format!(",\"error\":\"rate_limit\",\"isApiErrorMessage\":true{extra}"));
    let reached = limit(",\"apiError\":\"usage_limit_reached\",\"quotaLimits\":{\"status\":\"rejected\",\"resetsAt\":1798088400}");
    let task = line("assistant", FIRST, "");

    // como o Claude Code grava: o aviso, uma informação e o pedido de continuar que ele deixa pronto
    let stopped = task.clone() + &reached + &line("system", "2026-12-24T04:13:37Z", "") + &line("user", "2026-12-24T04:13:38Z", ",\"isMeta\":true");
    projects.write(&stopped);
    let limited = Last { answered: Some(ms(FIRST)), limit: Some(Limit { resets_at: Some(1_798_088_400_000), scheduled_at: None }), asked_again: false };
    assert_eq!(projects.last(&mut transcripts), limited);

    projects.write(&reached);
    assert_eq!(projects.last(&mut transcripts), Last { answered: None, ..limited }, "logo no primeiro pedido");

    let next = "2026-12-24T06:00:00Z";
    projects.write(&(stopped + &line("assistant", next, "")));
    assert_eq!(projects.last(&mut transcripts), Last { answered: Some(ms(next)), ..Last::default() }, "voltou a responder");

    // um ajudante sem uso não para a conversa, e outro erro da API não é falta de uso
    projects.write(&(task + &line("assistant", next, ",\"isSidechain\":true,\"apiError\":\"usage_limit_reached\"") + &limit("")));
    assert_eq!(projects.last(&mut transcripts).limit, None);
}

/// Perto do limite o Claude responde normalmente e só depois agenda a continuação, sem erro nenhum.
#[test]
fn a_task_scheduled_to_continue_has_not_ended() {
    let projects = Projects::new("continua");
    let mut transcripts = Transcripts::default();
    let said = "2026-12-30T00:32:55.335Z";
    let notice = |time: &str, text: &str| line("system", time, &format!(",\"subtype\":\"informational\",\"content\":\"{text}\""));
    let answered = line("assistant", FIRST, "");
    let scheduled = answered.clone()
        + &line("system", said, ",\"subtype\":\"stop_hook_summary\"")
        + &notice(said, "Usage limit reached · set to continue automatically at 11:10pm")
        + &line("system", said, ",\"subtype\":\"turn_duration\"");
    projects.write(&scheduled);
    let last = projects.last(&mut transcripts);
    let limit = last.limit.expect("a tarefa parou no meio");
    assert_eq!((last.answered, limit.scheduled_at), (Some(ms(FIRST)), Some(ms(said))));
    assert!(limit.resets_at.is_some_and(|at| at > ms(said) - 600_000), "a hora do aviso, no fuso do computador");

    let cancelled = scheduled.clone() + &notice("2026-12-30T00:38:21Z", "Automatic continue cancelled · /rate-limit-options to wait again");
    projects.write(&cancelled);
    assert_eq!(projects.last(&mut transcripts).limit, Some(Limit { scheduled_at: None, ..limit }), "sem uso, mas não continua");

    // pedido de novo pelo menu, e mais um pedido recusado depois
    let menu = "2026-12-30T00:39:49Z";
    let asked = ",\"message\":{\"content\":\"<local-command-stdout>Claude Code will continue automatically at 11:10pm. Keep this session open\"}";
    let refused = ",\"apiError\":\"usage_limit_reached\",\"quotaLimits\":{\"resetsAt\":1798088400}";
    let again = cancelled + &line("user", menu, asked) + &line("assistant", "2026-12-30T00:40:27Z", refused);
    projects.write(&again);
    let expected = Limit { resets_at: Some(1_798_088_400_000), scheduled_at: Some(ms(menu)) };
    assert_eq!(projects.last(&mut transcripts).limit, Some(expected));

    let back = again + &notice("2026-12-30T02:11:27Z", "Usage limit reset · Continuing automatically");
    projects.write(&back);
    assert_eq!(projects.last(&mut transcripts), Last { answered: Some(ms(FIRST)), ..Last::default() }, "o uso voltou");

    projects.write(&(scheduled + &line("assistant", "2026-12-30T00:50:00Z", "")));
    assert_eq!(projects.last(&mut transcripts).limit, None, "respondeu depois");
}

/// Com ajudantes em segundo plano, o Claude fica "ocupado" sem uso e não grava que vai continuar.
#[test]
fn a_request_after_the_limit_means_it_is_working_again() {
    let projects = Projects::new("pedido");
    let mut transcripts = Transcripts::default();
    let at = "2026-12-30T03:39:08Z";
    let request = line("api-request", at, ",\"querySource\":\"repl_main_thread\"");
    let refused = line("assistant", at, ",\"apiError\":\"usage_limit_reached\",\"quotaLimits\":{\"resetsAt\":1798614600}");
    let helper = line("user", "2026-12-30T03:41:25Z", ",\"message\":{\"content\":\"<task-notification>\"}");
    let stopped = line("assistant", FIRST, "") + &request + &refused + &line("system", at, ",\"subtype\":\"turn_duration\"") + &helper;
    projects.write(&stopped);
    let last = projects.last(&mut transcripts);
    assert_eq!((last.limit.and_then(|l| l.resets_at), last.asked_again), (Some(1_798_614_600_000), false));

    let trying = stopped + &request;
    projects.write(&trying);
    assert!(projects.last(&mut transcripts).asked_again);
    projects.write(&(trying + &refused));
    assert!(!projects.last(&mut transcripts).asked_again, "recusado de novo");
}

#[test]
fn only_conversation_ids_become_file_names() {
    let projects = Projects::new("id");
    let mut transcripts = Transcripts::default();
    projects.write(&line("assistant", FIRST, ""));
    for id in ["", "..", r"..\F--projeto\x", "0a1b2c3d"] {
        assert_eq!(transcripts.last(std::slice::from_ref(&projects.0), id), None, "{id}");
    }
    assert!(projects.read(&mut transcripts).is_some());
    transcripts.keep_only(&[]);
    assert!(transcripts.known.is_empty());
}

/// O que se lê de uma conversa de verdade (só leitura; o arquivo tem o nome da conversa):
/// `CCU_LIVE_FILE=<conversa.jsonl> cargo test live_last_of_a_conversation -- --ignored --nocapture`
#[test]
#[ignore]
fn live_last_of_a_conversation() {
    println!("{:?}", last_answer(Path::new(&std::env::var("CCU_LIVE_FILE").unwrap())).unwrap());
}

/// Dois Claudes de verdade na mesma pasta, em janelas que o próprio teste abre. O primeiro recebe pedidos
/// curtos (gasta um pouco do uso); as leituras vão para `CCU_LIVE_OUT`, uma por linha, para as regras
/// da interface: `CCU_LIVE_OUT=<arquivo> CCU_LIVE_APP=<app.exe> CCU_LIVE_BIN=<pasta vazia>
/// CCU_LIVE_DIR=<projeto> cargo test live_same_project -- --ignored --nocapture`
#[cfg(windows)]
#[test]
#[ignore]
fn live_same_project() {
    use crate::console_input::KeyInput;
    use crate::sessions::{screen_reader, TerminalSession, TerminalState, Terminals};
    use std::io::Write;
    use std::os::windows::process::CommandExt;
    use std::time::{Duration, Instant};
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    use terminal_host::protocol::{send, Request, Size, Viewer, DIRECT_VAR, SESSION_VAR};
    const MARK: &str = "CCU_LIVE_MARK";
    /// `ESCAPE` de `terminal-keys.ts`
    const ESCAPE: &[u8] = b"\x1b[27;1;27;1;0;1_\x1b[27;1;27;0;0;1_";

    let dir = std::env::var("CCU_LIVE_DIR").unwrap();
    let mut out = File::create(std::env::var("CCU_LIVE_OUT").unwrap()).unwrap();
    crate::intercept::install_files_for_test(&crate::intercept::dir().unwrap());
    let path = crate::intercept::path_for_terminals().unwrap();
    let mark = std::process::id().to_string();
    let cmd = crate::system_dir::cmd_path();
    for _ in 0..2 {
        let mut start = std::process::Command::new(&cmd);
        start.args(["/C", "start"]).raw_arg("\"teste-ccu\"").arg(&cmd).args(["/K", "claude", "--model", "haiku"]);
        start.current_dir(&dir).env("PATH", &path).env_remove(SESSION_VAR).env_remove(DIRECT_VAR).env(MARK, &mark);
        start.creation_flags(0x0800_0000).status().unwrap();
    }
    // só as janelas deste teste têm a marca: um terminal do usuário nunca é tocado
    let ours = |pid: u32| {
        let mut system = System::new();
        let details = ProcessRefreshKind::nothing().with_environ(UpdateKind::Always);
        system.refresh_processes_specifics(ProcessesToUpdate::Some(&[Pid::from_u32(pid)]), true, details);
        let wanted = format!("{MARK}={mark}");
        system.process(Pid::from_u32(pid)).is_some_and(|p| p.environ().iter().any(|v| v.to_string_lossy() == wanted))
    };
    let terminals = Terminals::default();
    let mine = (0..60)
        .find_map(|_| {
            std::thread::sleep(Duration::from_millis(500));
            let idle = |s: &TerminalSession| s.state == TerminalState::Idle && s.screen.is_some() && ours(s.pid);
            let found: Vec<TerminalSession> = terminals.read(false).into_iter().filter(idle).collect();
            (found.len() == 2).then_some(found)
        })
        .expect("os dois terminais");
    let (first, second) = (mine[0].clone(), mine[1].clone());
    let host = first.host.unwrap();
    println!("A={} B={} mesma pasta: {}", first.pid, second.pid, first.root == second.root);
    std::thread::sleep(Duration::from_secs(3));

    let mut step = |name: &str, limit: u64, done: &dyn Fn(TerminalState) -> bool| -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(limit) {
            let read: Vec<TerminalSession> =
                terminals.read(false).into_iter().filter(|s| [first.pid, second.pid].contains(&s.pid)).collect();
            let light: Vec<TerminalSession> = read.iter().map(|s| TerminalSession { screen: None, ..s.clone() }).collect();
            writeln!(out, "{}", serde_json::json!({ "step": name, "sessions": light })).unwrap();
            if done(read.iter().find(|s| s.pid == first.pid).unwrap().state) {
                println!("{name}: {:?}", start.elapsed());
                return true;
            }
            std::thread::sleep(Duration::from_millis(400));
        }
        println!("{name}: não em {limit} s");
        false
    };
    let (working, idle) = (|s| s == TerminalState::Working, |s| s == TerminalState::Idle);
    let nothing = |_| false;

    // uma tecla na janela original: dali em diante ela fala com o terminal no formato do Windows
    let window = crate::hosted::window_viewer(host).unwrap();
    let key = |name: &str| KeyInput::Press { key: name.into(), ctrl: false, alt: false, shift: false };
    let typed = terminals.control.lock().unwrap().type_keys(
        window,
        vec![KeyInput::Text { text: "x".into() }, key("Backspace")],
        screen_reader::start_helper,
    );
    assert_eq!(typed, Ok(true));
    std::thread::sleep(Duration::from_millis(500));

    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let mut app = runtime.block_on(async {
        let mut app = terminal_host::pipe::connect(host, Duration::from_secs(3)).await.unwrap();
        send(&mut app, &Request::Hello { viewer: Viewer::App, size: Size { cols: 120, rows: 30 } }.encode()).await.unwrap();
        app
    });
    let mut write = |bytes: &[u8]| runtime.block_on(send(&mut app, &Request::Input(bytes.to_vec()).encode())).unwrap();
    let mut ask = |text: &str| {
        write(text.as_bytes());
        std::thread::sleep(Duration::from_millis(600));
        write(b"\r");
    };
    step("parados", 3, &nothing);
    ask("Responda apenas: ok");
    assert!(step("tarefa: trabalhando", 20, &working));
    assert!(step("tarefa: parado", 60, &idle));
    step("depois da tarefa", 4, &nothing);
    ask("/compact");
    let compacted = step("compactar: trabalhando", 15, &working) && step("compactar: parado", 90, &idle);
    step("depois de compactar", 4, &nothing);
    ask("Escreva, sem ferramentas, os números de 1 a 400 por extenso");
    assert!(step("longa: trabalhando", 20, &working));
    std::thread::sleep(Duration::from_secs(2));
    write(b"\x1b");
    let lone = step("Esc sozinho interrompe", 4, &idle);
    write(ESCAPE);
    let full = step("Esc completo interrompe", 6, &idle);
    for s in [&first, &second] {
        assert_eq!(crate::closing::end(&terminals, s.pid), Ok(()));
        println!("conversa do teste: {}", s.resume.session_id.as_deref().unwrap_or_default());
    }
    println!("compactou={compacted} esc sozinho={lone} esc completo={full}");
    assert!(compacted && full);
}
