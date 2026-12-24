//! O pipe de cada terminal: só o próprio usuário, na própria máquina, consegue abri-lo.

use crate::protocol::{send, Event, Request, Status};
use std::io;
use std::os::windows::io::AsRawHandle;
use std::time::Duration;
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient};
use tokio::time::{sleep, timeout};
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY};
use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;

const RETRY: Duration = Duration::from_millis(15);

/// Nome do pipe do host `pid`.
pub fn name(pid: u32) -> String {
    format!(r"\\.\pipe\claude-codex-usage-terminal-{pid}")
}

/// Conecta ao host `pid`, esperando até `limit` por ele (que pode estar começando).
pub async fn connect(pid: u32, limit: Duration) -> io::Result<NamedPipeClient> {
    let attempt = async {
        loop {
            match ClientOptions::new().open(name(pid)) {
                Ok(client) => return checked(client, pid),
                Err(e) if [ERROR_PIPE_BUSY, ERROR_FILE_NOT_FOUND].iter().any(|c| e.raw_os_error() == Some(*c as i32)) => {
                    sleep(RETRY).await;
                }
                Err(e) => return Err(e),
            }
        }
    };
    timeout(limit, attempt).await.map_err(|_| io::Error::from(io::ErrorKind::TimedOut))?
}

/// O nome do pipe não prova nada: quem atende tem de ser o processo esperado.
fn checked(client: NamedPipeClient, pid: u32) -> io::Result<NamedPipeClient> {
    let mut server = 0;
    // SAFETY: o pipe está aberto e o destino é uma variável local
    let ok = unsafe { GetNamedPipeServerProcessId(client.as_raw_handle(), &mut server) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    if server != pid {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "outro processo atende este terminal"));
    }
    Ok(client)
}

/// Quem está mostrando o terminal do host `pid`.
pub async fn status(pid: u32, limit: Duration) -> io::Result<Status> {
    let ask = async {
        let mut client = connect(pid, limit).await?;
        send(&mut client, &Request::Status.encode()).await?;
        match Event::read(&mut client).await? {
            Event::Status(status) => Ok(status),
            _ => Err(io::Error::from(io::ErrorKind::InvalidData)),
        }
    };
    timeout(limit, ask).await.map_err(|_| io::Error::from(io::ErrorKind::TimedOut))?
}

/// Encerra a CLI do host `pid`.
pub async fn end(pid: u32, limit: Duration) -> io::Result<()> {
    let ask = async {
        let mut client = connect(pid, limit).await?;
        send(&mut client, &Request::End.encode()).await?;
        // o host fecha o pipe quando a CLI termina
        while Event::read(&mut client).await.is_ok() {}
        Ok(())
    };
    timeout(limit, ask).await.map_err(|_| io::Error::from(io::ErrorKind::TimedOut))?
}
