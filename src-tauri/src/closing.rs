//! "Encerrar": termina a IA de um terminal e fecha também a janela em que ela rodava.
//!
//! A CLI roda dentro de um `cmd`, PowerShell ou bash, que continua aberto quando ela sai. Ele é fechado
//! como o usuário faria, digitando `exit`, e só se é um terminal interativo no mesmo console: um script
//! que chamou a CLI segue o seu caminho.

use crate::console_input::KeyInput;
use crate::sessions::{Terminals, GONE};
use crate::{diag_log, hosted};
use std::time::Duration;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

/// Quantas vezes o Ctrl+C é enviado: a primeira pode só interromper a tarefa ou limpar o texto
/// digitado, e a CLI pede outra para confirmar.
const ATTEMPTS: usize = 6;
pub const BETWEEN: Duration = Duration::from_millis(350);
/// Depois da última tentativa a CLI ainda pode estar gravando a conversa; o terminal também tem este
/// tempo para fechar.
const LAST_WAIT: Duration = Duration::from_secs(3);
/// Um Ctrl+C que chega depois de a CLI sair fica na linha do `cmd` e estraga o primeiro `exit`.
const EXIT_ATTEMPTS: usize = 2;
const STEP: Duration = Duration::from_millis(100);
/// Quantos processos subir a partir da CLI.
const MAX_ANCESTORS: usize = 8;

const STILL_OPEN: &str = "A IA não encerrou. Encerre-a na janela original.";
const WINDOW_LEFT: &str = "A IA foi encerrada, mas a janela do terminal não fechou. Feche-a no Windows.";

/// Um processo e a hora em que começou: o número sozinho pode ser reaproveitado.
type Process = (u32, u64);

/// O que há em volta da CLI no console dela.
#[derive(Debug, Default, PartialEq, Eq)]
struct Around {
    /// têm de terminar antes de se digitar `exit`: a própria CLI e quem a chamou por dentro
    inner: Vec<Process>,
    /// terminais interativos, de dentro para fora
    shells: Vec<Process>,
}

/// Bloqueia até a IA terminar e a janela dela fechar.
pub fn end(terminals: &Terminals, pid: u32) -> Result<(), String> {
    let session = terminals.session(pid)?;
    let mut system = System::new();
    let closed = match session.host {
        Some(host) => {
            let windows: Vec<Around> =
                hosted::window_viewers(host).into_iter().map(|viewer| around(terminals, &mut system, viewer)).collect();
            tauri::async_runtime::block_on(hosted::end(host))?;
            // todas, mesmo que uma falhe
            windows.iter().filter(|window| !leave(terminals, &mut system, window)).count() == 0
        }
        None => {
            let started = start_time(&mut system, pid).ok_or(GONE)?;
            let window = around(terminals, &mut system, pid);
            if !close_cli(terminals, &mut system, (pid, started)) {
                return Err(STILL_OPEN.into());
            }
            leave(terminals, &mut system, &window)
        }
    };
    if closed { Ok(()) } else { Err(WINDOW_LEFT.into()) }
}

/// Fecha os terminais que sobraram depois da CLI; `false` se algum continuou aberto.
fn leave(terminals: &Terminals, system: &mut System, window: &Around) -> bool {
    if window.shells.is_empty() {
        return true;
    }
    if !window.inner.iter().all(|&process| ended(system, process)) {
        diag_log("fechar a janela do terminal: quem chamou a CLI continua aberto");
        return false;
    }
    window.shells.iter().all(|&(pid, started)| {
        // o que o terminal ainda tem a escrever antes de aceitar um comando
        std::thread::sleep(BETWEEN);
        // já fechado: outro processo pode ter ficado com o número
        if start_time(system, pid) != Some(started) {
            return true;
        }
        (0..EXIT_ATTEMPTS).any(|_| {
            // a falha é esperada quando o console fecha antes da resposta: vale se o processo terminou
            if let Err(e) = terminals.leave_shell(pid) {
                diag_log(&format!("fechar a janela do terminal: {e}"));
            }
            ended(system, (pid, started))
        })
    })
}

/// Espera o processo terminar.
fn ended(system: &mut System, (pid, started): Process) -> bool {
    let steps = LAST_WAIT.as_millis() / STEP.as_millis();
    (0..steps).any(|_| {
        let gone = start_time(system, pid) != Some(started);
        if !gone {
            std::thread::sleep(STEP);
        }
        gone
    })
}

pub fn start_time(system: &mut System, pid: u32) -> Option<u64> {
    let pid = Pid::from_u32(pid);
    system.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), true, ProcessRefreshKind::nothing().without_tasks());
    system.process(pid).map(|p| p.start_time())
}

/// Encerra a CLI pelo teclado; `true` se o processo terminou. Ela nunca é morta à força.
pub fn close_cli(terminals: &Terminals, system: &mut System, (pid, started): Process) -> bool {
    for _ in 0..ATTEMPTS {
        if start_time(system, pid) != Some(started) {
            return true;
        }
        let ctrl_c = KeyInput::Press { key: "c".into(), ctrl: true, alt: false, shift: false };
        // a falha é esperada quando a CLI termina entre a consulta e o envio
        if let Err(e) = terminals.type_keys(pid, vec![ctrl_c]) {
            diag_log(&format!("encerrar a CLI {pid}: {e}"));
        }
        std::thread::sleep(BETWEEN);
    }
    ended(system, (pid, started))
}

fn around(terminals: &Terminals, system: &mut System, pid: u32) -> Around {
    let console = terminals.console_processes(pid);
    let details = ProcessRefreshKind::nothing().without_tasks().with_cmd(UpdateKind::Always);
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, details);
    let chain: Vec<(Process, bool)> = std::iter::successors(system.process(Pid::from_u32(pid)), |p| {
        // um processo mais novo que o filho só reaproveitou o número do pai
        system.process(p.parent()?).filter(|parent| parent.start_time() <= p.start_time())
    })
    .take(MAX_ANCESTORS)
    // o pai pode estar em outra janela (`start`, `Start-Process`): essa não é fechada
    .take_while(|p| p.pid().as_u32() == pid || console.contains(&p.pid().as_u32()))
    .map(|p| {
        let args: Vec<String> = p.cmd().iter().map(|a| a.to_string_lossy().into_owned()).collect();
        ((p.pid().as_u32(), p.start_time()), is_interactive_shell(&args))
    })
    .collect();
    split(&chain)
}

fn split(chain: &[(Process, bool)]) -> Around {
    let first = chain.iter().position(|(_, shell)| *shell).unwrap_or(chain.len());
    let (inner, rest) = chain.split_at(first);
    Around {
        inner: inner.iter().map(|(process, _)| *process).collect(),
        shells: rest.iter().take_while(|(_, shell)| *shell).map(|(process, _)| *process).collect(),
    }
}

/// Um terminal à espera de comandos, e não um que só roda um comando ou script e sai.
fn is_interactive_shell(args: &[String]) -> bool {
    let Some((program, args)) = args.split_first() else { return false };
    let program = program.to_lowercase();
    let name = program.rsplit(['\\', '/']).next().unwrap_or_default().trim_end_matches(".exe");
    let args: Vec<String> = args.iter().map(|a| a.to_lowercase()).collect();
    let any = |test: &dyn Fn(&str) -> bool| args.iter().any(|a| test(a));
    match name {
        "cmd" => !args.iter().find(|a| a.starts_with("/c") || a.starts_with("/k")).is_some_and(|a| a.starts_with("/c")),
        "powershell" | "pwsh" => {
            let runs = |a: &str| {
                let flag = ["-c", "-f", "-e"].iter().any(|f| a.starts_with(f)) && !a.starts_with("-ex");
                flag || a.ends_with(".ps1")
            };
            any(&|a| a.starts_with("-noe")) || !any(&runs)
        }
        "bash" => !any(&|a| a == "-c") && (any(&|a| a == "-i") || args.iter().all(|a| a.starts_with('-'))),
        _ => false,
    }
}

#[cfg(test)]
mod tests;
