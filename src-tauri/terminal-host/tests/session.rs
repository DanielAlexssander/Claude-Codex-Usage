//! O caminho inteiro com processos de verdade: a "janela" é um pseudoterminal em que roda o comando
//! interceptado, e a CLI é uma cópia do `cmd.exe`.
#![cfg(all(windows, feature = "host"))]

use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use terminal_host::launch::start_host;
use terminal_host::pipe;
use terminal_host::protocol::{send, Event, ATTACH_FLAG, Request, Size, Status, Viewer, DIRECT_VAR, HOST_EXE, SESSION_VAR};
use terminal_host::screen::Screen;
use tokio::net::windows::named_pipe::NamedPipeClient;

const LIMIT: Duration = Duration::from_secs(15);
const WINDOW: Size = Size { cols: 100, rows: 30 };
const APP: Size = Size { cols: 60, rows: 20 };

struct Folder(PathBuf);

impl Folder {
    /// `app`: os comandos interceptados; `cli`: os de verdade; `projeto`: onde eles rodam.
    fn new(name: &str) -> Self {
        let base = std::env::temp_dir().join(format!("ccu-host-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        for dir in ["app", "cli", "projeto"] {
            std::fs::create_dir_all(base.join(dir)).unwrap();
        }
        let built = env!("CARGO_BIN_EXE_claude-codex-terminal");
        for file in [HOST_EXE, "claude.exe", "codex.exe"] {
            std::fs::copy(built, base.join("app").join(file)).unwrap();
        }
        let cmd = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join(r"System32\cmd.exe");
        std::fs::copy(cmd, base.join(r"cli\claude.exe")).unwrap();
        std::fs::write(base.join(r"cli\codex.cmd"), "@echo off\r\necho recebido [%1] [%2]\r\nset /p x=digite:\r\nexit /b 5\r\n").unwrap();
        Folder(base)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // o host pode levar um instante para sair
        for _ in 0..20 {
            if std::fs::remove_dir_all(&self.0).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// A janela do usuário: um terminal que responde às perguntas, como os de verdade.
struct Window {
    master: Option<Box<dyn MasterPty + Send>>,
    input: Arc<Mutex<Box<dyn Write + Send>>>,
    screen: Arc<Mutex<Screen>>,
    child: Box<dyn Child + Send + Sync>,
}

impl Window {
    fn open(folder: &Path, command: &str, args: &[&str], env: &[(&str, &str)]) -> Self {
        Self::open_in(folder, &folder.join("projeto"), command, args, env)
    }

    fn open_in(folder: &Path, dir: &Path, command: &str, args: &[&str], env: &[(&str, &str)]) -> Self {
        let size = PtySize { rows: WINDOW.rows, cols: WINDOW.cols, pixel_width: 0, pixel_height: 0 };
        let pair = native_pty_system().openpty(size).unwrap();
        let mut builder = CommandBuilder::new(folder.join("app").join(command));
        builder.args(args);
        builder.cwd(dir);
        builder.env_remove(SESSION_VAR);
        builder.env_remove(DIRECT_VAR);
        let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
        builder.env("PATH", std::env::join_paths([folder.join("app"), folder.join("cli"), system]).unwrap());
        env.iter().for_each(|(k, v)| builder.env(k, v));
        let child = pair.slave.spawn_command(builder).unwrap();
        let input = Arc::new(Mutex::new(pair.master.take_writer().unwrap()));
        let screen = Arc::new(Mutex::new(Screen::new(WINDOW)));
        let mut reader = pair.master.try_clone_reader().unwrap();
        let (seen, replies) = (screen.clone(), input.clone());
        std::thread::spawn(move || {
            let mut buffer = [0u8; 8192];
            while let Ok(n @ 1..) = reader.read(&mut buffer) {
                let reply = seen.lock().unwrap().feed(&buffer[..n]);
                let _ = replies.lock().unwrap().write_all(&reply);
            }
        });
        Window { master: Some(pair.master), input, screen, child }
    }

    fn type_text(&self, text: &str) {
        self.input.lock().unwrap().write_all(text.as_bytes()).unwrap();
    }

    fn text(&self) -> String {
        plain(&self.screen.lock().unwrap().snapshot())
    }

    fn wait_for(&self, text: &str) {
        until(&format!("{text:?} na janela"), || self.text().contains(text), || self.text());
    }

    /// Fecha a janela, como no X dela.
    fn close(&mut self) {
        self.master = None;
        until("fim do comando", || self.child.try_wait().unwrap().is_some(), String::new);
    }
}

fn until(what: &str, mut ready: impl FnMut() -> bool, context: impl Fn() -> String) {
    let start = Instant::now();
    while !ready() {
        assert!(start.elapsed() < LIMIT, "não aconteceu: {what}\n{}", context());
        std::thread::sleep(Duration::from_millis(30));
    }
}

/// O texto sem as sequências de terminal.
fn plain(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, chars.peek()) {
            ('\x1b', Some('[')) => {
                chars.next();
                while chars.next().is_some_and(|c| !('@'..='~').contains(&c)) {}
            }
            ('\x1b', Some(']')) => while chars.next().is_some_and(|c| c != '\x07' && c != '\\') {},
            ('\x1b', _) => {
                chars.next();
            }
            _ => out.push(c),
        }
    }
    out
}

fn host_pids() -> Vec<u32> {
    let prefix = pipe::name(0).trim_start_matches(r"\\.\pipe\").trim_end_matches('0').to_string();
    let pipes = std::fs::read_dir(r"\\.\pipe\").unwrap().filter_map(Result::ok);
    pipes.filter_map(|e| e.file_name().to_str()?.strip_prefix(&prefix)?.parse().ok()).collect()
}

async fn status(host: u32) -> Option<Status> {
    pipe::status(host, Duration::from_secs(2)).await.ok()
}

/// O host que atende a janela de `pid` (pode haver outros nesta máquina).
async fn host_of(pid: u32) -> u32 {
    for _ in 0..100 {
        for host in host_pids() {
            if status(host).await.is_some_and(|s| s.attached.iter().any(|a| a.viewer == Viewer::Window && a.pid == pid)) {
                return host;
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("nenhum host atende a janela {pid}");
}

async fn until_attached(host: u32, places: usize) {
    let waiting = async {
        while status(host).await.expect("o host continua").attached.len() != places {
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    };
    tokio::time::timeout(LIMIT, waiting).await.expect("número de lugares que mostram o terminal");
}

struct App {
    pipe: NamedPipeClient,
    seen: String,
}

impl App {
    async fn open(host: u32) -> Self {
        let mut pipe = pipe::connect(host, LIMIT).await.unwrap();
        send(&mut pipe, &Request::Hello { viewer: Viewer::App, size: APP }.encode()).await.unwrap();
        App { pipe, seen: String::new() }
    }

    async fn type_text(&mut self, text: &str) {
        send(&mut self.pipe, &Request::Input(text.into()).encode()).await.unwrap();
    }

    async fn until(&mut self, what: &str, done: impl Fn(&Event, &str) -> bool) -> Event {
        let search = async {
            loop {
                let event = Event::read(&mut self.pipe).await.unwrap();
                match &event {
                    Event::Output(bytes) => self.seen += &plain(bytes),
                    Event::Snapshot { bytes, .. } => self.seen = plain(bytes),
                    _ => {}
                }
                if done(&event, &self.seen) {
                    return event;
                }
            }
        };
        match tokio::time::timeout(LIMIT, search).await {
            Ok(event) => event,
            Err(_) => panic!("não aconteceu: {what}"),
        }
    }
}

/// Como administrador o comando não passa pelo app (ver `keeps_terminal`) e não há o que testar aqui. É
/// o caso do build no GitHub, onde `as_administrator_the_cli_opens_directly` confere essa regra.
fn as_administrator() -> bool {
    let elevated = terminal_host::console::is_elevated();
    if elevated {
        eprintln!("pulado: rodando como administrador, os comandos abrem direto");
    }
    elevated
}

fn run<T>(work: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(work)
}

#[test]
fn one_terminal_in_two_places() {
    if as_administrator() {
        return;
    }
    let folder = Folder::new("dois");
    let window = Window::open(&folder.0, "claude.exe", &["/Q"], &[]);
    window.wait_for("projeto>");
    window.type_text("echo da^-janela ação\r");
    window.wait_for("\r\nda-janela ação");

    run(async {
        let host = host_of(window.child.process_id().unwrap()).await;

        // o app entra com o que já estava na tela, no tamanho dele; a janela fica avisada
        let mut app = App::open(host).await;
        let shown = app.until("tela no app", |e, _| matches!(e, Event::Snapshot { .. })).await;
        assert!(matches!(shown, Event::Snapshot { size: APP, .. }));
        assert!(app.seen.contains("da-janela ação"), "{}", app.seen);
        window.wait_for("em uso no app");
        app.type_text("mode con & echo do^-app\r").await;
        app.until("resposta no app", |_, seen| seen.contains("\ndo-app")).await;
        assert!(app.seen.contains(&APP.cols.to_string()), "a CLI vê o tamanho do app: {}", app.seen);

        // uma tecla na janela traz tudo de volta para ela, sem ser digitada na CLI
        window.type_text("x");
        app.until("aviso no app", |e, _| *e == Event::Parked).await;
        window.wait_for("\r\ndo-app");
        assert!(!window.text().contains("em uso no app"));
        assert!(!window.text().contains(">x"), "a tecla de retomar não é da CLI");
        window.type_text("mode con\r");
        window.wait_for("100");

        // o app sai e a CLI continua; quando volta, recebe o histórico inteiro
        drop(app);
        until_attached(host, 1).await;
        let mut app = App::open(host).await;
        app.until("histórico inteiro", |e, _| matches!(e, Event::Snapshot { .. })).await;
        assert!(app.seen.contains("da-janela ação") && app.seen.contains("do-app"));
        app.type_text("exit 7\r").await;
        assert_eq!(app.until("fim", |e, _| matches!(e, Event::Exit { .. })).await, Event::Exit { code: 7 });
        until("fim do host", || !host_pids().contains(&host), String::new);
    });
}

/// O Codex é um `.cmd`: há um auxiliar entre o host e ele.
#[test]
fn a_script_command_ends_from_the_app_and_with_its_window() {
    if as_administrator() {
        return;
    }
    let folder = Folder::new("fim-script");
    for by_window in [false, true] {
        let mut window = Window::open(&folder.0, "codex.exe", &[], &[]);
        window.wait_for("digite:");
        run(async {
            let host = host_of(window.child.process_id().unwrap()).await;
            let mut app = App::open(host).await;
            app.until("tela no app", |_, seen| seen.contains("digite:")).await;
            if by_window {
                window.close();
            } else {
                pipe::end(host, LIMIT).await.unwrap();
            }
            app.until("fim no app", |e, _| matches!(e, Event::Exit { .. })).await;
            until("fim do host", || !host_pids().contains(&host), String::new);
        });
    }
}

#[test]
fn closing_the_window_ends_the_terminal_everywhere() {
    if as_administrator() {
        return;
    }
    let folder = Folder::new("fechar");
    let mut window = Window::open(&folder.0, "claude.exe", &["/Q"], &[]);
    window.wait_for("projeto>");
    run(async {
        let host = host_of(window.child.process_id().unwrap()).await;
        let mut app = App::open(host).await;
        app.until("tela no app", |e, _| matches!(e, Event::Snapshot { .. })).await;
        // mesmo com o terminal em uso no app
        window.close();
        app.until("fim no app", |e, _| matches!(e, Event::Exit { .. })).await;
        until("fim do host", || !host_pids().contains(&host), String::new);
    });
}

#[test]
fn closing_one_of_two_windows_keeps_the_terminal() {
    if as_administrator() {
        return;
    }
    let folder = Folder::new("duas");
    let mut first = Window::open(&folder.0, "claude.exe", &["/Q"], &[]);
    first.wait_for("projeto>");
    run(async {
        let host = host_of(first.child.process_id().unwrap()).await;
        let mut second = Window::open(&folder.0, HOST_EXE, &[ATTACH_FLAG, &host.to_string()], &[]);
        second.wait_for("projeto>");
        first.close();
        until_attached(host, 1).await;
        second.type_text("echo segu^nda\r");
        second.wait_for("\r\nsegunda");
        second.close();
        until("fim do host", || !host_pids().contains(&host), String::new);
    });
}

/// Um terminal trazido para o app nunca teve janela: sair dele não o encerra.
#[test]
fn a_terminal_without_a_window_survives_the_app() {
    let folder = Folder::new("sem-janela");
    let configure = |cmd: &mut std::process::Command| {
        cmd.current_dir(folder.0.join("projeto")).env_remove(SESSION_VAR);
    };
    let host = start_host(&folder.0.join("app"), &folder.0.join(r"cli\claude.exe"), &["/Q".into()], configure).unwrap().id();
    run(async {
        let mut app = App::open(host).await;
        app.until("tela no app", |_, seen| seen.contains("projeto>")).await;
        drop(app);
        until_attached(host, 0).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(status(host).await.is_some(), "continua aberto");
        pipe::end(host, LIMIT).await.unwrap();
        until("fim do host", || !host_pids().contains(&host), String::new);
    });
}

#[test]
fn a_script_command_gets_its_arguments_and_returns_its_code() {
    let folder = Folder::new("script");
    let mut window = Window::open(&folder.0, "codex.exe", &["um dois & três", "%PATH%"], &[]);
    window.wait_for("digite:");
    assert!(window.text().contains(r#"recebido ["um dois & três"] ["%PATH%"]"#), "{}", window.text());
    window.type_text("ok\r");
    let status = window.child.wait().unwrap();
    assert_eq!(status.exit_code(), 5);
}

#[test]
fn ending_from_the_app_closes_the_command_in_the_window() {
    if as_administrator() {
        return;
    }
    let folder = Folder::new("fim");
    let mut window = Window::open(&folder.0, "claude.exe", &["/Q"], &[]);
    window.wait_for("projeto>");
    run(async {
        let host = host_of(window.child.process_id().unwrap()).await;
        pipe::end(host, LIMIT).await.unwrap();
    });
    until("fim do comando", || window.child.try_wait().unwrap().is_some(), String::new);
}

#[test]
fn as_administrator_the_cli_opens_directly() {
    if !terminal_host::console::is_elevated() {
        return;
    }
    let folder = Folder::new("admin");
    let window = Window::open(&folder.0, "codex.exe", &["um"], &[]);
    window.wait_for("recebido [um]");
    let kept = run(async {
        for host in host_pids() {
            if status(host).await.is_some_and(|s| s.attached.iter().any(|a| Some(a.pid) == window.child.process_id())) {
                return true;
            }
        }
        false
    });
    assert!(!kept, "nenhum host atende esta janela");
}

#[test]
fn inside_another_terminal_or_on_request_the_cli_opens_directly() {
    let folder = Folder::new("direto");
    for (name, args) in [(SESSION_VAR, "/Q"), (DIRECT_VAR, "/Q")] {
        let mut window = Window::open(&folder.0, "claude.exe", &[args], &[(name, "1")]);
        window.wait_for("projeto>");
        window.type_text("exit 3\r");
        assert_eq!(window.child.wait().unwrap().exit_code(), 3);
    }
}

/// Com as CLIs instaladas: `CCU_LIVE=claude CCU_LIVE_DIR=<pasta> cargo test --test session live -- --ignored --nocapture`.
/// Mostra o que cada lugar vê; nada é enviado à IA.
#[test]
#[ignore = "abre a CLI de verdade"]
fn live() {
    let command = std::env::var("CCU_LIVE").unwrap();
    let folder = Folder::new("vivo");
    std::fs::remove_file(folder.0.join(r"cli\claude.exe")).unwrap();
    std::fs::remove_file(folder.0.join(r"cli\codex.cmd")).unwrap();
    if let Ok(dir) = std::env::var("CCU_LIVE_DIR") {
        std::env::set_current_dir(dir).unwrap();
    }
    let path = format!("{};{}", folder.0.join("app").display(), std::env::var("PATH").unwrap());
    let mut window = Window::open_in(&folder.0, &std::env::current_dir().unwrap(), &format!("{command}.exe"), &[], &[("PATH", &path)]);
    let wait = std::env::var("CCU_LIVE_WAIT").ok().and_then(|w| w.parse().ok()).unwrap_or(8);
    std::thread::sleep(Duration::from_secs(wait));
    // Esc: dispensa um aviso de atualização, se houver
    window.type_text("\x1b");
    std::thread::sleep(Duration::from_secs(4));
    println!("== janela ==\n{}", window.text());
    window.type_text("teste ação");
    std::thread::sleep(Duration::from_secs(1));
    println!("== digitado na janela ==\n{}", window.text());
    run(async {
        let host = host_of(window.child.process_id().unwrap()).await;
        let mut app = App::open(host).await;
        let mut screen = Screen::new(APP);
        let mut listen = async |app: &mut App, secs| {
            let _ = tokio::time::timeout(Duration::from_secs(secs), async {
                loop {
                    match Event::read(&mut app.pipe).await.unwrap() {
                        Event::Output(b) | Event::Snapshot { bytes: b, .. } => drop(screen.feed(&b)),
                        _ => {}
                    }
                    app.seen = plain(&screen.snapshot());
                }
            })
            .await;
        };
        listen(&mut app, 2).await;
        println!("== app ==\n{}", app.seen);
        app.type_text(" no app\x7f\x7f\x7f").await;
        listen(&mut app, 2).await;
        println!("== digitado no app ==\n{}", app.seen);
        pipe::end(host, LIMIT).await.unwrap();
    });
    until("fim do comando", || window.child.try_wait().unwrap().is_some(), String::new);
    println!("== janela no fim ==\n{}", window.text());
}
