//! O que roda na janela em que o usuário digitou `claude` ou `codex`: abre o host e vira a tela dele.
//! Se algo der errado antes de a CLI começar, ela é aberta direto, como se nada existisse no caminho.

use crate::console::{self, RawConsole, Reader, Writer};
use crate::protocol::{send, Event, Request, Size, Viewer, DIRECT_VAR, SESSION_VAR};
use crate::launch::start_host;
use crate::{locate, pipe};
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use tokio::io::split;
use tokio::net::windows::named_pipe::NamedPipeClient;
use tokio::sync::mpsc;

/// Roda um programa dentro do pseudoterminal: os `.cmd` do npm não podem ser abertos direto nele.
pub const EXEC_FLAG: &str = "--exec";

const HOST_START: Duration = Duration::from_secs(8);
const ATTACH: Duration = Duration::from_secs(3);
const SIZE_CHECK: Duration = Duration::from_millis(150);
/// Código que o `cmd` devolve quando não acha o programa.
const NOT_FOUND: i32 = 9009;

/// Desliga o que a CLI pode ter ligado na janela.
const RESET_MODES: &str = "\x1b[?9001l\x1b[?1004l\x1b[?2004l\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1005l\x1b[?1006l\x1b[?1l\x1b>\x1b[0 q\x1b[r\x1b[0m\x1b[?25h";
const NOTICE: [&str; 2] = [
    "Este terminal está em uso no app Claude + Codex Usage.",
    "Pressione qualquer tecla aqui para continuar nesta janela.",
];

/// Uma cópia deste programa com o nome `name` foi chamada com `args`.
pub fn run(name: &str, args: Vec<OsString>) -> i32 {
    let own = own_dir();
    let path = std::env::var_os("PATH").unwrap_or_default();
    let Some(program) = own.as_deref().and_then(|own| locate::real_program(name, &path, own)) else {
        eprintln!("'{name}' não foi encontrado no PATH (procurado pelo Claude + Codex Usage).");
        return NOT_FOUND;
    };
    if !keeps_terminal(name, &args) {
        return direct(&program, &args);
    }
    match own.as_deref().ok_or(io::ErrorKind::NotFound.into()).and_then(|own| start_host(own, &program, &args, |_| {})) {
        Ok(mut host) => match show(host.id(), HOST_START) {
            Ok(code) => code,
            Err(_) => {
                // o host só abre a CLI depois de falar com esta janela: encerrá-lo não perde nada
                let _ = host.kill();
                direct(&program, &args)
            }
        },
        Err(_) => direct(&program, &args),
    }
}

fn own_dir() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(Path::to_path_buf)
}

/// Só a interface aberta por uma pessoa num console comum. Dentro de um terminal já mantido, como
/// administrador (o app não conseguiria falar com ele) ou a pedido, a CLI abre direto.
fn keeps_terminal(name: &str, args: &[OsString]) -> bool {
    let bypassed = [SESSION_VAR, DIRECT_VAR].iter().any(|v| std::env::var_os(v).is_some());
    !bypassed && locate::opens_interface(name, args) && console::is_interactive() && !console::is_elevated()
}

/// Abre o programa nesta mesma janela e espera por ele.
pub fn direct(program: &Path, args: &[OsString]) -> i32 {
    console::leave_interrupts_to_the_child();
    match Command::new(program).args(args).status() {
        Ok(status) => status.code().unwrap_or(1),
        Err(e) => {
            eprintln!("Não foi possível abrir {}: {e}", program.display());
            1
        }
    }
}

/// Mostra nesta janela um terminal que já existe.
pub fn attach(host: u32) -> i32 {
    if !console::is_interactive() {
        eprintln!("Este comando precisa de um terminal.");
        return 1;
    }
    show(host, ATTACH).unwrap_or_else(|e| {
        eprintln!("Este terminal não está mais aberto ({e}).");
        1
    })
}

/// `Err` só se a conexão não chegou a acontecer.
fn show(host: u32, limit: Duration) -> io::Result<i32> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let code = runtime.block_on(async {
        let client = pipe::connect(host, limit).await?;
        let console = RawConsole::enter()?;
        mirror(client, &console).await
    });
    // a leitura do teclado fica bloqueada numa thread: não dá para esperar por ela
    runtime.shutdown_background();
    code
}

fn read_keys(mut reader: Reader, keys: mpsc::UnboundedSender<Vec<u8>>) {
    while let Some(bytes) = reader.read() {
        if keys.send(bytes).is_err() {
            return;
        }
    }
}

/// Leva o que está na tela para o histórico: a CLI começa a desenhar do alto da janela.
fn clear_viewport(console: &RawConsole, size: Size, out: &mut Writer) -> io::Result<()> {
    let used = console::cursor_row(&console.output()?) as usize;
    out.write(format!("\x1b[{};1H{}\x1b[H", size.rows, "\n".repeat(used + 1)).as_bytes())
}

fn notice(size: Size) -> String {
    let top = (size.rows / 2).max(1);
    let lines = NOTICE.iter().enumerate().map(|(i, text)| {
        let left = (size.cols as usize).saturating_sub(text.chars().count()) / 2 + 1;
        let style = if i == 0 { "\x1b[1m" } else { "\x1b[2m" };
        format!("\x1b[{};{left}H{style}{text}\x1b[0m", top as usize + i)
    });
    format!("{RESET_MODES}\x1b[?1049h\x1b[2J{}\x1b[?25l", lines.collect::<String>())
}

/// Repassa a tela e as teclas até a CLI terminar.
async fn mirror(client: NamedPipeClient, console: &RawConsole) -> io::Result<i32> {
    let (mut events, mut requests) = split(client);
    let mut out = console.writer()?;
    let mut size = console.size().unwrap_or(Size { cols: 120, rows: 30 });
    clear_viewport(console, size, &mut out)?;
    send(&mut requests, &Request::Hello { viewer: Viewer::Window, size }.encode()).await?;

    let (keys, mut typed) = mpsc::unbounded_channel();
    let reader = console.reader()?;
    std::thread::spawn(move || read_keys(reader, keys));
    // a leitura de um evento não pode ser cancelada no meio: roda numa tarefa própria
    let (arrived, mut inbox) = mpsc::channel(64);
    tokio::spawn(async move {
        while let Ok(event) = Event::read(&mut events).await {
            if arrived.send(event).await.is_err() {
                return;
            }
        }
    });

    let mut parked = false;
    let mut check = tokio::time::interval(SIZE_CHECK);
    let code = loop {
        tokio::select! {
            event = inbox.recv() => match event {
                Some(Event::Output(bytes)) if !parked => out.write(&bytes)?,
                Some(Event::Snapshot { bytes, .. }) => {
                    parked = false;
                    // 2J leva a tela atual ao histórico em alguns terminais: 3J vem depois
                    out.write(format!("\x1b[?1049l{RESET_MODES}\x1b[2J\x1b[3J\x1b[H").as_bytes())?;
                    out.write(&bytes)?;
                }
                Some(Event::Parked) => {
                    parked = true;
                    out.write(notice(size).as_bytes())?;
                }
                Some(Event::Exit { code }) => break code,
                Some(_) => {}
                // o host caiu: a CLI foi junto
                None => break 1,
            },
            Some(bytes) = typed.recv() => {
                let request = if parked { Request::Activate(size) } else { Request::Input(bytes) };
                if send(&mut requests, &request.encode()).await.is_err() {
                    break 1;
                }
            }
            _ = check.tick() => {
                let Some(now) = console.size().filter(|now| *now != size) else { continue };
                size = now;
                if parked {
                    out.write(notice(size).as_bytes())?;
                }
                if send(&mut requests, &Request::Resize(size).encode()).await.is_err() {
                    break 1;
                }
            }
        }
    };
    if parked {
        out.write(b"\x1b[?1049l")?;
    }
    out.write(format!("{RESET_MODES}\r\n").as_bytes())?;
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notice_is_centered_and_fits_small_windows() {
        let text = notice(Size { cols: 100, rows: 30 });
        assert!(text.contains(&format!("\x1b[15;{}H", (100 - NOTICE[0].chars().count()) / 2 + 1)));
        assert!(notice(Size { cols: 10, rows: 1 }).contains("\x1b[1;1H"));
    }
}
