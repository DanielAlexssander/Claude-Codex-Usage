//! Terminais abertos pelos comandos interceptados: o app conversa com o processo que os mantém (ver a
//! crate `terminal-host`) e mostra o terminal de verdade, com histórico, em vez de espelhar a tela.

// fora do Windows nenhum terminal é mantido por um host
#![cfg_attr(not(target_os = "windows"), allow(dead_code))]

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tauri::ipc::{Channel, InvokeResponseBody};
use terminal_host::protocol::{Request, Size, Status, Viewer};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

const CONNECT: Duration = Duration::from_secs(3);
/// A consulta corre a cada leitura da lista: um host que não responde não pode segurar as outras.
const STATUS: Duration = Duration::from_millis(400);
/// A CLI tem alguns segundos para se despedir antes de o Windows a encerrar.
const END: Duration = Duration::from_secs(8);

/// Até a janela do app dizer o tamanho dela.
const FIRST_SIZE: Size = Size { cols: 120, rows: 30 };

pub const LOST: &str = "Este terminal não está mais conectado.";

type Connections = Arc<Mutex<HashMap<u32, UnboundedSender<Request>>>>;

/// Conexões da janela dos terminais, gerenciadas pelo Tauri.
#[derive(Default)]
pub struct Hosted {
    connections: Connections,
    next: AtomicU32,
}

fn lock(connections: &Connections) -> MutexGuard<'_, HashMap<u32, UnboundedSender<Request>>> {
    connections.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Hosted {
    /// Passa a mostrar o terminal do host `host`; os eventos vão por `events`, no formato do
    /// protocolo. Devolve o número da conexão.
    /// A janela mostra um por vez: o anterior sai.
    pub async fn attach(&self, host: u32, size: Size, events: Channel<InvokeResponseBody>) -> Result<u32, String> {
        self.detach_all();
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (requests, queue) = unbounded_channel();
        connect(host, size, events, queue, (self.connections.clone(), id)).await.map_err(|e| {
            crate::diag_log(&format!("terminal {host}: {e}"));
            "Não foi possível abrir este terminal aqui.".to_string()
        })?;
        lock(&self.connections).insert(id, requests);
        Ok(id)
    }

    pub fn send(&self, id: u32, request: Request) -> Result<(), String> {
        lock(&self.connections).get(&id).and_then(|c| c.send(request).ok()).ok_or_else(|| LOST.into())
    }

    /// Deixa de mostrar: a CLI continua, e a janela original (se houver) volta a ser a que está em uso.
    pub fn detach(&self, id: u32) {
        lock(&self.connections).remove(&id);
    }

    pub fn detach_all(&self) {
        lock(&self.connections).clear();
    }
}

#[cfg(windows)]
async fn connect(
    host: u32,
    size: Size,
    events: Channel<InvokeResponseBody>,
    mut queue: UnboundedReceiver<Request>,
    (connections, id): (Connections, u32),
) -> std::io::Result<()> {
    use terminal_host::protocol::{send, Event};
    let client = terminal_host::pipe::connect(host, CONNECT).await?;
    let (mut reader, mut writer) = tokio::io::split(client);
    send(&mut writer, &Request::Hello { viewer: Viewer::App, size }.encode()).await?;
    let reading = tauri::async_runtime::spawn(async move {
        let mut finished = false;
        while let Ok(event) = Event::read(&mut reader).await {
            finished |= matches!(event, Event::Exit { .. });
            if events.send(InvokeResponseBody::Raw(event.encode())).is_err() {
                break;
            }
        }
        if !finished {
            // o host sumiu sem avisar: para quem vê, o terminal terminou
            let _ = events.send(InvokeResponseBody::Raw(Event::Exit { code: 1 }.encode()));
        }
        lock(&connections).remove(&id);
    });
    tauri::async_runtime::spawn(async move {
        while let Some(request) = queue.recv().await {
            if send(&mut writer, &request.encode()).await.is_err() {
                break;
            }
        }
        // o pipe só fecha quando as duas metades se vão
        reading.abort();
    });
    Ok(())
}

#[cfg(not(windows))]
async fn connect(
    _host: u32,
    _size: Size,
    _events: Channel<InvokeResponseBody>,
    _queue: UnboundedReceiver<Request>,
    _entry: (Connections, u32),
) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

/// Quem mostra cada terminal (bloqueia). Os hosts são consultados juntos; o que não responde fica de fora.
#[cfg(windows)]
pub fn statuses(hosts: &[u32]) -> HashMap<u32, Status> {
    if hosts.is_empty() {
        return HashMap::new();
    }
    tauri::async_runtime::block_on(async {
        let asked: Vec<_> = hosts
            .iter()
            .map(|&host| (host, tauri::async_runtime::spawn(terminal_host::pipe::status(host, STATUS))))
            .collect();
        let mut found = HashMap::new();
        for (host, answer) in asked {
            if let Ok(Ok(status)) = answer.await {
                found.insert(host, status);
            }
        }
        found
    })
}

#[cfg(not(windows))]
pub fn statuses(_hosts: &[u32]) -> HashMap<u32, Status> {
    HashMap::new()
}

/// Processos das janelas do Windows que mostram o terminal, da mais antiga à mais recente (bloqueia).
pub fn window_viewers(host: u32) -> Vec<u32> {
    let status = statuses(&[host]).remove(&host);
    status.iter().flat_map(|s| &s.attached).filter(|a| a.viewer == Viewer::Window).map(|a| a.pid).collect()
}

/// A mais recente dessas janelas (bloqueia).
pub fn window_viewer(host: u32) -> Option<u32> {
    window_viewers(host).pop()
}

/// Começa a CLI de um host recém-aberto, que espera alguém para mostrá-la, e a deixa rodando (bloqueia).
#[cfg(windows)]
pub fn begin(host: u32) -> Result<(), String> {
    use terminal_host::protocol::{send, Event};
    let start = async {
        let mut client = terminal_host::pipe::connect(host, CONNECT).await?;
        send(&mut client, &Request::Hello { viewer: Viewer::App, size: FIRST_SIZE }.encode()).await?;
        // a primeira resposta só vem depois de a CLI abrir
        match tokio::time::timeout(CONNECT, Event::read(&mut client)).await? {
            Ok(Event::Exit { .. }) => Err(std::io::ErrorKind::BrokenPipe.into()),
            other => other.map(|_| ()),
        }
    };
    tauri::async_runtime::block_on(start).map_err(|e: std::io::Error| {
        crate::diag_log(&format!("começar o terminal {host}: {e}"));
        "A IA não abriu no app. A conversa está salva: abra-a de novo num terminal.".into()
    })
}

#[cfg(not(windows))]
pub fn begin(_host: u32) -> Result<(), String> {
    Err(LOST.into())
}

/// Encerra a CLI de um terminal, como fechar a janela dela.
#[cfg(windows)]
pub async fn end(host: u32) -> Result<(), String> {
    terminal_host::pipe::end(host, END).await.map_err(|e| {
        crate::diag_log(&format!("encerrar o terminal {host}: {e}"));
        "Não foi possível encerrar este terminal.".into()
    })
}

#[cfg(not(windows))]
pub async fn end(_host: u32) -> Result<(), String> {
    Err(LOST.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_closed_connection_refuses_what_is_typed() {
        let hosted = Hosted::default();
        let (requests, mut queue) = unbounded_channel();
        lock(&hosted.connections).insert(3, requests);
        assert!(hosted.send(3, Request::Input(b"a".to_vec())).is_ok());
        assert_eq!(queue.try_recv().unwrap(), Request::Input(b"a".to_vec()));
        hosted.detach(3);
        assert_eq!(hosted.send(3, Request::Status).unwrap_err(), LOST);
        assert!(queue.try_recv().is_err(), "a fila fecha e a conexão termina");
    }

    #[test]
    fn a_missing_host_is_left_out() {
        assert!(statuses(&[]).is_empty());
        assert!(statuses(&[u32::MAX - 1]).is_empty());
    }
}
