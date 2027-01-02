use super::*;
use terminal_host::protocol::HOST_FLAG;

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn a_read_that_ends_after_the_window_closed_releases_the_reader() {
    let terminals = Terminals::default();
    terminals.reading.lock().unwrap().failing = true; // marca o estado de uma leitura
    terminals.stop_if_closed(true);
    assert!(terminals.reading.lock().unwrap().failing, "janela aberta: nada muda");
    terminals.stop_if_closed(false);
    assert!(!terminals.reading.lock().unwrap().failing, "janela fechada: estado solto");
}

#[test]
fn codex_without_arguments_or_with_a_prompt_has_a_screen() {
    assert!(is_codex_tui(&args(&[])));
    assert!(is_codex_tui(&args(&["resume", "--last"])));
    assert!(is_codex_tui(&args(&["conserte o teste"])));
    assert!(is_codex_tui(&args(&["-m", "exec", "--search"])));
    assert!(is_codex_tui(&args(&["-c", "model=x", "--full-auto"])));
}

#[test]
fn codex_subcommands_without_screen_are_filtered() {
    for sub in ["app-server", "exec", "e", "mcp-server", "mcp", "login", "logout", "sandbox", "review", "proto"] {
        assert!(!is_codex_tui(&args(&[sub])), "{sub}");
    }
    assert!(!is_codex_tui(&args(&["-c", "features.x=true", "app-server", "--listen"])));
    assert!(!is_codex_tui(&args(&["--config", "a=b", "-c", "c=d", "app-server"])));
    assert!(!is_codex_tui(&args(&["--config=a=b", "exec", "oi"])));
}

#[test]
fn codex_account_comes_from_the_home_folder() {
    assert_eq!(codex_account(Some(Path::new("/home/a/.codex1"))), "codex1");
    assert_eq!(codex_account(Some(Path::new("/home/a/.codex"))), "codex");
    assert_eq!(codex_account(Some(Path::new("/home/a/conta-extra/"))), "conta-extra");
    assert_eq!(codex_account(None), "codex");
    assert_eq!(codex_account(Some(Path::new(""))), "codex");
}

// ---------------- descoberta ----------------

struct TempDir(PathBuf);
impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("claude-usage-sessions-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
    fn write(&self, file: &str, content: &str) {
        std::fs::write(self.0.join(file), content).unwrap();
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn proc(name: &str, parent: u32, started_secs: u64) -> ProcInfo {
    ProcInfo { name: name.into(), parent: Some(parent), started_secs, ..ProcInfo::default() }
}

fn claude_json(pid: u32, started: i64, extra: &str) -> String {
    format!(r#"{{"pid":{pid},"cwd":"/dev/meu-projeto","startedAt":{started}{extra}}}"#)
}

const OWN: u32 = 500;

#[test]
fn reads_only_live_interactive_claude_sessions() {
    let dir = TempDir::new("claude");
    dir.write(
        "10.json",
        &claude_json(10, 2000, r#","kind":"interactive","entrypoint":"cli","name":"assunto","status":"busy","statusUpdatedAt":2500"#),
    );
    dir.write("11.json", &claude_json(11, 1000, "")); // sem kind/entrypoint: vale
    dir.write("12.json", "{ isto não é json");
    dir.write("13.json", &claude_json(13, 1, "")); // pid morto
    dir.write("14.json", &claude_json(14, 1, r#","kind":"background""#));
    dir.write("15.json", &claude_json(15, 1, r#","entrypoint":"sdk-ts""#));
    dir.write("16.json", &claude_json(16, 1, "")); // pid reaproveitado por outro programa
    dir.write("nota.txt", &claude_json(17, 1, ""));
    let procs = HashMap::from([
        (10, proc("claude.exe", 1, 2)),
        (11, proc("node.exe", 1, 1)),
        (14, proc("claude.exe", 1, 1)),
        (15, proc("claude.exe", 1, 1)),
        (16, proc("notepad.exe", 1, 1)),
        (17, ProcInfo { args: args(&["-p"]), ..proc("claude.exe", 1, 1) }),
    ]);

    let found = discover(&[dir.0.clone(), dir.0.join("não-existe")], &procs, OWN);

    assert_eq!(found.iter().map(|s| s.pid).collect::<Vec<_>>(), [11, 10]);
    let session = &found[1];
    assert_eq!(session.provider, Provider::Claude);
    assert_eq!(session.account, None);
    assert_eq!(session.project, "meu-projeto");
    assert_eq!(session.cwd, "/dev/meu-projeto");
    assert_eq!(session.title.as_deref(), Some("assunto"));
    assert_eq!(session.state, TerminalState::Working);
    assert_eq!(session.state_since, Some(2500));
    assert_eq!(session.started_at, Some(2000));
}

fn codex_proc(parent: u32, started_secs: u64, argv: &[&str]) -> ProcInfo {
    ProcInfo {
        args: args(argv),
        cwd: Some("/dev/api".into()),
        codex_home: Some("/home/a/.codex2".into()),
        ..proc("codex.exe", parent, started_secs)
    }
}

#[test]
fn lists_codex_tuis_and_skips_daemons_and_children() {
    let procs = HashMap::from([
        (20, codex_proc(1, 9, &[])),
        (21, codex_proc(20, 10, &[])), // filho de outro codex listado
        (22, codex_proc(1, 3, &["app-server"])),
        (23, codex_proc(22, 4, &[])), // filho de um codex que não é listado: vale
        (24, ProcInfo { never_ran: true, ..codex_proc(1, 5, &[]) }), // criado suspenso e abandonado
    ]);

    let found = discover(&[], &procs, OWN);

    assert_eq!(found.iter().map(|s| s.pid).collect::<Vec<_>>(), [23, 20]);
    let session = &found[1];
    assert_eq!(session.provider, Provider::Codex);
    assert_eq!(session.account.as_deref(), Some("codex2"));
    assert_eq!(session.project, "api");
    assert_eq!(session.state, TerminalState::Unknown);
    assert_eq!(session.started_at, Some(9000));
    assert_eq!(session.state_since, None);
}

#[test]
fn a_parked_terminal_shows_the_state_of_its_background_session() {
    let dir = TempDir::new("parado");
    let parked = r#","kind":"interactive","status":"idle","statusUpdatedAt":3000,"sessionId":"velha","parkedJobId":"j1""#;
    let job = |status: &str| {
        format!(r#","kind":"bg","status":"{status}","statusUpdatedAt":9000,"sessionId":"nova","updatedAt":9500,"jobId":"j1""#)
    };
    dir.write("60.json", &claude_json(60, 2000, parked));
    dir.write("61.json", &claude_json(61, 2500, &job("busy")));
    let terminal = proc("claude.exe", 1, 2);
    let both = HashMap::from([(60, terminal.clone()), (61, proc("claude.exe", 1, 2))]);
    let read = |procs: &HashMap<u32, ProcInfo>| discover(std::slice::from_ref(&dir.0), procs, OWN);

    let found = read(&both);
    assert_eq!(found.iter().map(|s| s.pid).collect::<Vec<_>>(), [60], "a de segundo plano não é outro terminal");
    assert_eq!((found[0].state, found[0].state_since), (TerminalState::Working, Some(9000)));
    assert_eq!(found[0].resume.session_id.as_deref(), Some("nova"), "é ela que volta depois de uma queda de luz");
    assert_eq!(found[0].resume.replaces.as_deref(), Some("velha"), "os salvos trocam uma pela outra");
    assert_eq!(found[0].started_at, Some(2000), "continua o mesmo terminal");

    dir.write("61.json", &claude_json(61, 2500, &job("waiting")));
    assert_eq!(read(&both)[0].state, TerminalState::Waiting);
    // a sessão em segundo plano acabou: vale o arquivo do terminal
    let alone = read(&HashMap::from([(60, terminal)]));
    assert_eq!((alone[0].state, alone[0].resume.session_id.as_deref()), (TerminalState::Idle, Some("velha")));
    assert_eq!(alone[0].resume.replaces, None);
}

#[test]
fn a_terminal_showing_a_background_conversation_is_listed_with_its_data() {
    let dir = TempDir::new("anexado");
    let job = r#","kind":"bg","jobId":"638730fb","sessionId":"nova","status":"busy","statusUpdatedAt":9000,"updatedAt":9500,"name":"assunto""#;
    dir.write("61.json", &claude_json(61, 500, job));
    let claude = |parent, started, argv: &[&str]| ProcInfo {
        args: args(argv),
        cwd: Some("/home/a".into()),
        ..proc("claude.exe", parent, started)
    };
    let procs = HashMap::from([
        (61, claude(1, 0, &[])), // a sessão em segundo plano
        // reaberto com `--resume`: quem mostra a conversa é um filho
        (70, ProcInfo { code_mode: true, ..claude(1, 10, &["--resume", "638730fb-2a55", "--chrome"]) }),
        (71, claude(70, 11, &["attach", "638730fb"])),
        (80, claude(1, 20, &["attach", "638730fb"])), // `claude attach` direto
        (90, claude(1, 30, &["attach", "sumiu"])),    // sem sessão viva
    ]);

    let found = discover(std::slice::from_ref(&dir.0), &procs, OWN);

    let listed: Vec<_> = found.iter().map(|s| (s.pid, s.starting)).collect();
    assert_eq!(listed, [(70, false), (80, false), (90, true)]);
    let shown = &found[0];
    assert_eq!((shown.state, shown.state_since), (TerminalState::Working, Some(9000)));
    assert_eq!((shown.title.as_deref(), shown.cwd.as_str()), (Some("assunto"), "/dev/meu-projeto"));
    assert_eq!(shown.started_at, Some(10_000), "é o processo do terminal");
    let expected = Resume { session_id: Some("nova".into()), chrome: true, code_mode: true, last_activity: Some(9500), ..Resume::default() };
    assert_eq!(shown.resume, expected);
    assert_eq!(found[1].resume.session_id.as_deref(), Some("nova"));
}

#[test]
fn a_claude_still_starting_already_tells_which_conversation_it_resumes() {
    const ID: &str = "638730fb-2a55-4c1e-9d0b-0123456789ab";
    let claude = |started, argv: &[&str]| ProcInfo { args: args(argv), ..proc("claude.exe", 1, started) };
    let procs = HashMap::from([(10, claude(1, &["--resume", ID])), (11, claude(2, &["--resume"]))]);

    let found = discover(&[], &procs, OWN);

    let resumed: Vec<_> = found.iter().map(|s| (s.starting, s.resume.session_id.as_deref())).collect();
    assert_eq!(resumed, [(true, Some(ID)), (true, None)]);
}

#[test]
fn lists_a_claude_that_still_asks_something_before_the_session() {
    let dir = TempDir::new("confiar");
    dir.write("50.json", &claude_json(50, 1000, r#","kind":"bg""#));
    dir.write("51.json", &claude_json(51, 1000, "")); // sobrou de outro processo com o mesmo pid
    dir.write("52.json", &claude_json(52, 52_000, ""));
    let claude = |parent, started, argv: &[&str]| ProcInfo {
        args: args(argv),
        cwd: Some("/home/a".into()),
        ..proc("claude.exe", parent, started)
    };
    let procs = HashMap::from([
        (50, claude(1, 1, &[])),                           // em segundo plano
        (51, claude(1, 51, &["--chrome"])),                // esperando a resposta
        (52, claude(1, 52, &[])),                          // já com sessão
        (53, claude(52, 53, &["--ant-search-server"])),    // auxiliar
        (54, claude(1, 54, &["daemon", "run"])),
        (55, claude(1, 55, &["-p", "oi"])),
        (56, claude(1, 56, &["--bg-pty-host", "x"])),
        (57, ProcInfo { intercepted: true, ..claude(1, 57, &[]) }),
    ]);

    let found = discover(std::slice::from_ref(&dir.0), &procs, OWN);

    let listed: Vec<_> = found.iter().map(|s| (s.pid, s.starting)).collect();
    assert_eq!(listed, [(51, true), (52, false)]);
    let waiting = &found[0];
    assert_eq!((waiting.provider, waiting.account.as_deref(), waiting.project.as_str()), (Provider::Claude, None, "a"));
    assert!(waiting.resume.chrome);
    assert_eq!(waiting.state, TerminalState::Unknown);
}

#[test]
fn a_claude_without_a_session_needs_a_screen_and_waits_on_a_question() {
    let starting = || vec![TerminalSession { starting: true, ..session(Provider::Claude, TerminalState::Unknown) }];
    let read = |text: &[&str]| join(starting(), vec![snapshot("claude", text)], &HashMap::new(), |_| false).0;
    assert_eq!(read(&[" Trust this folder?", " ❯ No, exit", "   Yes, I trust this folder"])[0].state, TerminalState::Waiting);
    assert_eq!(read(&["carregando"])[0].state, TerminalState::Unknown);

    let (sessions, windows) = join(starting(), vec![], &HashMap::new(), |_| false);
    assert!(sessions.is_empty() && windows.is_empty(), "sem tela pode ser um processo auxiliar");
    let (sessions, _) = join(starting(), vec![], &HashMap::from([(1, Some(7))]), |_| false);
    assert_eq!(sessions.len(), 1, "uma leitura que falhou não tira o terminal da lista");
}

#[test]
fn skips_processes_started_by_the_app_itself() {
    let dir = TempDir::new("proprio");
    dir.write("31.json", &claude_json(31, 1, ""));
    let procs = HashMap::from([
        (OWN, proc("claude-usage.exe", 1, 100)),
        (30, proc("cmd.exe", OWN, 101)),
        (31, proc("claude.exe", 30, 102)),
        (32, codex_proc(30, 103, &[])),
        // o pai morreu e o pid dele foi reaproveitado pelo app, que nasceu depois: não é filho
        (33, codex_proc(OWN, 50, &[])),
    ]);

    let found = discover(std::slice::from_ref(&dir.0), &procs, OWN);

    assert_eq!(found.iter().map(|s| s.pid).collect::<Vec<_>>(), [33]);
}

// ---------------- uso esgotado ----------------

#[test]
fn a_scheduled_task_waits_for_the_usage_and_then_resumes() {
    use transcript::{Last, Limit};
    const RESETS: i64 = 1_000_000;
    let read = |scheduled_at: Option<i64>, now: i64| {
        let limit = Some(Limit { resets_at: Some(RESETS), scheduled_at });
        let got = with_last(session(Provider::Claude, TerminalState::Idle), Last { answered: Some(5), limit, asked_again: false }, now);
        (got.state, got.continues, got.resets_at)
    };
    use TerminalState::{Idle, Limited};
    assert_eq!(read(Some(10), 20), (Limited, true, Some(RESETS)));
    assert_eq!(read(None, 20), (Limited, false, Some(RESETS)), "sem uso, mas não continua sozinho");
    assert_eq!(read(Some(0), 20), (Limited, false, Some(RESETS)), "agendado por um processo que já fechou");

    assert_eq!(read(Some(10), RESETS + 90_000), (Limited, true, Some(RESETS)), "o Claude ainda vai continuar");
    assert_eq!(read(Some(10), RESETS + RESUMES_WITHIN_MS), (Idle, false, None), "não continuou");
    assert_eq!(read(None, RESETS), (Idle, false, None));
}

#[test]
fn a_busy_claude_without_usage_is_not_working() {
    use transcript::{Last, Limit};
    let read = |footer: &str, asked_again: bool, now: i64| {
        let busy = TerminalSession {
            activity: Some("2 agents".into()),
            screen: snapshot("", &["> ", footer]).screen,
            ..session(Provider::Claude, TerminalState::Working)
        };
        let limit = Some(Limit { resets_at: Some(1_000), scheduled_at: None });
        let got = with_last(busy, Last { answered: Some(5), limit, asked_again }, now);
        (got.state, got.continues, got.activity.is_some())
    };
    use TerminalState::{Limited, Working};
    assert_eq!(read("", false, 20), (Limited, false, false));
    assert_eq!(read("  Continuing automatically at 4:10am", false, 20), (Limited, true, false));
    assert_eq!(read("", true, 20), (Working, false, true), "um pedido novo está em andamento");
    assert_eq!(read("", false, 1_000), (Working, false, true), "o uso já voltou");
}

// ---------------- junção com a tela ----------------

fn session(provider: Provider, state: TerminalState) -> TerminalSession {
    TerminalSession {
        pid: 1,
        provider,
        account: None,
        project: "p".into(),
        cwd: "/p".into(),
        root: "/p".into(),
        resume: Resume::default(),
        title: None,
        state,
        state_since: None,
        answered_at: None,
        resets_at: None,
        continues: false,
        starting: false,
        started_at: Some(1),
        activity: None,
        screen: None,
        host: None,
        has_window: true,
    }
}

fn snapshot(title: &str, text: &[&str]) -> ConsoleSnapshot {
    let lines = text.iter().map(|l| vec![(l.to_string(), -1, -1)]).collect();
    ConsoleSnapshot {
        pid: 1,
        hwnd: Some(7),
        title: Some(title.into()),
        screen: Some(TerminalScreen { cols: 80, rows: text.len() as u16, cursor: None, lines }),
        typed: None,
        processes: vec![],
    }
}

#[test]
fn screen_fills_codex_title_state_and_activity() {
    let read = snapshot("⠋ api", &["• Working (3s • esc to interrupt)"]);
    let got = apply_screen(session(Provider::Codex, TerminalState::Unknown), Some(read.clone()), false);
    assert_eq!(got.title.as_deref(), Some("api"));
    assert_eq!(got.state, TerminalState::Working);
    assert_eq!(got.activity.as_deref(), Some("Working (3s • esc to interrupt)"));
    assert_eq!(got.screen, read.screen);
}

#[test]
fn codex_does_not_blink_between_two_readings_of_the_same_task() {
    let read = |known: &BusyCodex, title: &str, text: &str| {
        let found = vec![session(Provider::Codex, TerminalState::Unknown)];
        let (sessions, _) = join(found, vec![snapshot(title, &[text])], &HashMap::new(), |s| was_busy(s, known, 2));
        (sessions[0].state, busy_codex(&sessions, known))
    };
    let line = "• Working (3s • esc to interrupt)";
    let (starting, known) = read(&HashMap::new(), "⠋ api", "carregando");
    let (working, known) = read(&known, "⠋ api", line);
    let (writing, known) = read(&known, "⠙ api", "• A resposta");
    let (more, known) = read(&known, "⠹ api", "• A resposta continua");
    let (ended, known) = read(&known, "api", "• A resposta completa");
    use TerminalState::{Idle, Working};
    assert_eq!([starting, working, writing, more, ended], [Idle, Working, Working, Working, Idle]);
    assert_eq!(known, HashMap::from([(1, false)]));
}

#[test]
fn codex_seen_for_the_first_time_in_the_middle_of_an_answer_is_working() {
    let codex = session(Provider::Codex, TerminalState::Unknown);
    assert!(!was_busy(&codex, &HashMap::new(), CODEX_STARTUP_MS), "recém-aberto");
    assert!(was_busy(&codex, &HashMap::new(), CODEX_STARTUP_MS + 2));
    // uma leitura que falhou não faz esquecer a tarefa
    assert_eq!(busy_codex(&[codex], &HashMap::from([(1, true)])), HashMap::from([(1, true)]));
}

#[test]
fn claude_activity_only_appears_while_working() {
    let read = snapshot("título do console", &["✻ Forming… (2s)"]);
    let busy = apply_screen(session(Provider::Claude, TerminalState::Working), Some(read.clone()), false);
    assert_eq!(busy.activity.as_deref(), Some("Forming… (2s)"));
    assert_eq!(busy.title, None, "o título do Claude vem do arquivo da sessão");
    let idle = apply_screen(session(Provider::Claude, TerminalState::Idle), Some(read), false);
    assert_eq!((idle.state, idle.activity), (TerminalState::Idle, None));
}

#[test]
fn unreadable_screen_keeps_claude_status_and_leaves_codex_unknown() {
    let claude = apply_screen(session(Provider::Claude, TerminalState::Working), None, false);
    assert_eq!((claude.state, claude.screen), (TerminalState::Working, None));
    let codex = apply_screen(session(Provider::Codex, TerminalState::Unknown), None, false);
    assert_eq!(codex.state, TerminalState::Unknown);
}

#[test]
fn session_serializes_in_the_contract_shape() {
    let json = serde_json::to_value(session(Provider::Codex, TerminalState::Waiting)).unwrap();
    assert_eq!(json["provider"], "codex");
    assert_eq!(json["state"], "waiting");
    assert_eq!(json["startedAt"], 1);
    assert!(json["stateSince"].is_null() && json["screen"].is_null() && json["account"].is_null());
}

#[test]
fn only_two_variables_are_taken_from_the_environment() {
    let env = |list: &[&str]| list.iter().map(OsString::from).collect::<Vec<_>>();
    let value = |list: &[&str]| variable(&env(list), "CODEX_HOME");
    assert_eq!(value(&["PATH=/bin", "Codex_Home=/home/a/.codex3"]).as_deref(), Some("/home/a/.codex3"));
    assert_eq!(value(&["CODEX_HOMEX=/x", "sem-igual"]), None);
}

#[test]
fn claude_session_knows_how_to_be_reopened() {
    let dir = TempDir::new("retomar");
    dir.write("10.json", &claude_json(10, 2000, r#","sessionId":"abc","updatedAt":9000"#));
    let claude = ProcInfo { args: args(&["--chrome"]), code_mode: true, ..proc("claude.exe", 1, 2) };

    let found = discover(std::slice::from_ref(&dir.0), &HashMap::from([(10, claude)]), OWN);

    let expected = Resume { session_id: Some("abc".into()), chrome: true, code_mode: true, last_activity: Some(9000), ..Resume::default() };
    assert_eq!(found[0].resume, expected);
}

#[test]
fn project_root_is_the_repository_that_holds_the_folder() {
    let dir = TempDir::new("raiz");
    let deep = dir.0.join("repo").join("src").join("lib");
    std::fs::create_dir_all(&deep).unwrap();
    std::fs::create_dir_all(dir.0.join("repo").join(".git")).unwrap();
    let text = |p: &Path| p.to_string_lossy().into_owned();
    assert_eq!(project_root(&text(&deep)), text(&dir.0.join("repo")));
    // sem repositório, a própria pasta; caminho de rede nem é consultado
    assert_eq!(project_root(&text(&dir.0)), text(&dir.0));
    assert_eq!(project_root(r"\\servidor\x"), r"\\servidor\x");
}

#[test]
fn only_listed_terminals_receive_keys() {
    let terminals = Terminals::default();
    let keys = vec![KeyInput::Text { text: "oi".into() }];
    assert_eq!(terminals.type_keys(1, keys).unwrap_err(), GONE);
    assert!(terminals.screen(1).is_err());
}

#[test]
fn joins_screens_by_pid_and_remembers_each_window() {
    let other = TerminalSession { pid: 2, ..session(Provider::Codex, TerminalState::Unknown) };
    let found = vec![session(Provider::Claude, TerminalState::Idle), other];

    let (sessions, windows) = join(found, vec![snapshot("t", &["oi"])], &HashMap::new(), |_| false);

    assert_eq!(sessions.iter().map(|s| (s.pid, s.screen.is_some())).collect::<Vec<_>>(), [(1, true), (2, false)]);
    assert_eq!(windows, HashMap::from([(1, Some(7)), (2, None)]));
}

#[test]
fn state_since_is_dropped_when_the_screen_overrides_the_status() {
    let prompt = [" Do you want to proceed?", " ❯ 1. Yes", " Esc to cancel"];
    let since = |state| TerminalSession { state_since: Some(5), ..session(Provider::Claude, state) };

    let overridden = apply_screen(since(TerminalState::Working), Some(snapshot("t", &prompt)), false);
    assert_eq!((overridden.state, overridden.state_since), (TerminalState::Waiting, None));
    let already = apply_screen(since(TerminalState::Waiting), Some(snapshot("t", &prompt)), false);
    assert_eq!((already.state, already.state_since), (TerminalState::Waiting, Some(5)));
}

#[test]
fn rejects_session_files_older_than_the_process_that_holds_the_pid() {
    let dir = TempDir::new("antigo");
    dir.write("40.json", &claude_json(40, 1000, ""));
    dir.write("41.json", &claude_json(41, 1000, ""));
    let procs = HashMap::from([
        (40, proc("claude.exe", 1, 6)), // nasceu 5 s depois: dentro da tolerância
        (41, proc("node.exe", 1, 7)),   // pid reaproveitado
    ]);

    let found = discover(std::slice::from_ref(&dir.0), &procs, OWN);

    assert_eq!(found.iter().map(|s| s.pid).collect::<Vec<_>>(), [40]);
}

#[test]
fn repeated_pid_keeps_only_the_newest_file() {
    let dir = TempDir::new("repetido");
    dir.write("a.json", &claude_json(10, 1000, ""));
    dir.write("b.json", &claude_json(10, 3000, ""));
    dir.write("11.json", &claude_json(11, 2000, ""));
    let procs = HashMap::from([(10, proc("claude.exe", 1, 1)), (11, proc("claude.exe", 1, 1))]);

    let found = discover(std::slice::from_ref(&dir.0), &procs, OWN);

    let got: Vec<_> = found.iter().map(|s| (s.pid, s.started_at)).collect();
    assert_eq!(got, [(11, Some(2000)), (10, Some(3000))]);
}

#[test]
fn failed_read_keeps_the_last_known_window_of_listed_terminals() {
    let listed = |pid| TerminalSession { pid, ..session(Provider::Codex, TerminalState::Unknown) };
    let previous = HashMap::from([(1, Some(7)), (2, Some(8)), (3, Some(9)), (4, Some(10))]);
    let failed = ConsoleSnapshot { pid: 1, hwnd: None, title: None, screen: None, typed: None, processes: vec![] };
    let hidden = ConsoleSnapshot { hwnd: None, pid: 3, ..snapshot("t", &["oi"]) };

    let (_, windows) = join(vec![listed(1), listed(2), listed(3)], vec![failed, hidden], &previous, |_| false);

    // 1 falhou e 2 não respondeu: mantêm a janela; 3 foi lido e não tem janela; 4 saiu da lista
    assert_eq!(windows, HashMap::from([(1, Some(7)), (2, Some(8)), (3, None)]));
}

#[cfg(target_os = "windows")]
#[test]
fn reused_process_list_forgets_dead_processes() {
    let mut child = std::process::Command::new("ping")
        .args(["-n", "30", "127.0.0.1"])
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let pid = child.id();
    let mut system = System::new();
    let alive = system_processes(&mut system).contains_key(&pid);
    child.kill().unwrap();
    child.wait().unwrap();

    assert!(alive);
    assert!(!system_processes(&mut system).contains_key(&pid));
}

#[test]
fn minimized_window_gets_the_last_list_without_reading() {
    let terminals = Terminals::default();
    let listed = session(Provider::Claude, TerminalState::Idle);
    let windows = HashMap::from([(1, Some(7))]);
    assert!(terminals.read_with(true, |_, _| panic!("minimizada não lê")).is_empty());

    let read = terminals.read_with(false, |_, _| (vec![listed.clone()], windows.clone()));
    let paused = terminals.read_with(true, |_, _| panic!("minimizada não lê"));

    assert_eq!((read, paused), (vec![listed.clone()], vec![listed]));
    assert_eq!(terminals.windows(), windows);
    // janela fechada: a lista, que carrega as telas, não fica na memória
    terminals.stop();
    assert!(terminals.read_with(true, |_, _| panic!("minimizada não lê")).is_empty());
}

// ---------------- comandos interceptados ----------------

fn host_proc(parent: u32, started_secs: u64, flag: &str) -> ProcInfo {
    ProcInfo { args: args(&[flag, "codex.cmd"]), ..proc(HOST_EXE, parent, started_secs) }
}

#[test]
fn a_terminal_kept_by_a_host_is_recognized_and_its_command_is_not_listed() {
    let shim = ProcInfo { intercepted: true, ..codex_proc(1, 1, &[]) };
    let procs = HashMap::from([
        (30, shim),
        (31, host_proc(30, 2, HOST_FLAG)),
        (36, host_proc(31, 2, "--exec")), // auxiliar que abre os `.cmd`: mesmo executável, mas não atende
        (32, proc("cmd.exe", 36, 3)),
        (33, codex_proc(32, 4, &[])), // a CLI de verdade
        (34, proc("cmd.exe", 33, 5)),
        (35, codex_proc(34, 6, &[])), // aberta em outra janela por algo que roda na CLI
        (40, codex_proc(1, 7, &[])),  // aberta sem passar pelo comando
    ]);

    let found = discover(&[], &procs, OWN);

    let hosts: Vec<_> = found.iter().map(|s| (s.pid, s.host)).collect();
    assert_eq!(hosts, [(33, Some(31)), (35, None), (40, None)]);
}

#[test]
fn only_a_kept_terminal_can_be_without_a_window() {
    use terminal_host::protocol::{Attached, Size};
    let base = codex_session(1, &codex_proc(1, 1, &[]));
    let session = |pid, host| TerminalSession { pid, host, ..base.clone() };
    let status = |attached| Status { size: Size { cols: 80, rows: 24 }, attached };
    let statuses = HashMap::from([
        (10, status(vec![Attached { viewer: Viewer::App, pid: 5 }])),
        (11, status(vec![Attached { viewer: Viewer::App, pid: 5 }, Attached { viewer: Viewer::Window, pid: 6 }])),
    ]);
    let sessions = vec![session(1, Some(10)), session(2, Some(11)), session(3, Some(12)), session(4, None)];
    let shown: Vec<bool> = with_windows(sessions, &statuses).iter().map(|s| s.has_window).collect();
    assert_eq!(shown, [false, true, true, true]);
}

/// O que o app vê agora nesta máquina, sem mexer em nada: `CCU_LIVE_BIN=<pasta dos comandos>
/// cargo test live_list -- --ignored --nocapture`.
#[cfg(windows)]
#[test]
#[ignore = "lê os terminais abertos"]
fn live_list() {
    let mut system = System::new();
    let procs = system_processes(&mut system);
    for (pid, p) in procs.iter().filter(|(_, p)| is_listed_codex(p) || p.name == HOST_EXE) {
        println!("{pid} {} pai={:?} args={:?} cwd={:?}", p.name, p.parent, p.args, p.cwd);
    }
    let found = open_sessions(&mut system);
    let statuses = hosted::statuses(&found.iter().filter_map(|s| s.host).collect::<Vec<_>>());
    for s in with_windows(found, &statuses) {
        let answers = s.host.map(|h| statuses.contains_key(&h));
        println!("== {} {:?} {:?} {:?} iniciando={} host={:?} responde={answers:?} janela={}", s.pid, s.provider, s.project, s.state, s.starting, s.host, s.has_window);
    }
}

/// Acompanha por `CCU_LIVE_SECS` os Codex abertos nesta máquina, só lendo, e escreve cada mudança de
/// estado: `CCU_LIVE_APP=<app.exe> CCU_LIVE_SECS=40 cargo test live_codex -- --ignored --nocapture`
#[cfg(windows)]
#[test]
#[ignore]
fn live_codex_states() {
    let secs: u64 = std::env::var("CCU_LIVE_SECS").unwrap().parse().unwrap();
    let terminals = Terminals::default();
    let start = Instant::now();
    let mut last: HashMap<u32, (TerminalState, bool)> = HashMap::new();
    while start.elapsed().as_secs() < secs {
        for s in terminals.read(false).into_iter().filter(|s| s.provider == Provider::Codex) {
            let now = (s.state, s.activity.is_some());
            if last.insert(s.pid, now) != Some(now) {
                println!("{:.1}s {} {:?} linha={}", start.elapsed().as_secs_f32(), s.pid, now.0, now.1);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(400));
    }
}

/// Um Claude de verdade parado na pergunta "Trust this folder?", com e sem passar pelo app, em janelas
/// que o próprio teste abre. Nada é aceito nem enviado: `CCU_LIVE_APP=<app.exe> CCU_LIVE_BIN=<pasta vazia>
/// CCU_LIVE_DIR=<pasta pessoal> cargo test live_trust -- --ignored --nocapture`
#[cfg(windows)]
#[test]
#[ignore]
fn live_trust_question() {
    use std::os::windows::process::CommandExt;
    use std::time::Duration;
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, UpdateKind};
    use terminal_host::protocol::{DIRECT_VAR, SESSION_VAR};
    const MARK: &str = "CCU_LIVE_MARK";
    crate::intercept::install_files_for_test(&crate::intercept::dir().unwrap());
    let path = crate::intercept::path_for_terminals().unwrap();
    let cmd = crate::system_dir::cmd_path();
    for direct in [false, true] {
        let mark = format!("{}-{direct}", std::process::id());
        let mut start = std::process::Command::new(&cmd);
        start.args(["/C", "start"]).raw_arg("\"teste-ccu\"").arg(&cmd).args(["/K", "claude"]);
        start.current_dir(std::env::var("CCU_LIVE_DIR").unwrap());
        start.env("PATH", &path).env_remove(SESSION_VAR).env_remove(DIRECT_VAR).env(MARK, &mark);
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
        let terminals = Terminals::default();
        let begin = Instant::now();
        let mut last = None;
        let shown = loop {
            assert!(begin.elapsed().as_secs() < 25, "não apareceu; último: {last:?}");
            std::thread::sleep(Duration::from_millis(300));
            let Some(s) = terminals.read(false).into_iter().find(|s| s.provider == Provider::Claude && ours(s.pid)) else { continue };
            let now = (s.state, s.starting);
            if last.replace(now) != Some(now) {
                println!("{:.1}s {now:?} host={:?} {}", begin.elapsed().as_secs_f32(), s.host, s.project);
            }
            if s.state == TerminalState::Waiting {
                break s;
            }
        };
        for line in line_texts(shown.screen.as_ref().unwrap()).iter().filter(|l| !l.trim().is_empty()) {
            println!("   |{line}");
        }
        assert!(shown.starting);
        assert_eq!(shown.host.is_some(), !direct);
        assert_eq!(crate::closing::end(&terminals, shown.pid), Ok(()));
        assert!(!terminals.read(false).iter().any(|s| s.pid == shown.pid));
        println!("direto={direct}: encerrado");
    }
}
