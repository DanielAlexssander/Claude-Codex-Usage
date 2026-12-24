//! Mensagens entre o processo que mantém o terminal e quem o mostra: `[tipo u8][tamanho u32 LE][dados]`.

use serde::{Deserialize, Serialize};
use std::io;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Nome do executável do host (é por ele que o app reconhece os terminais).
pub const HOST_EXE: &str = "claude-codex-terminal.exe";
/// Presente no ambiente de tudo que roda dentro de um terminal mantido pelo host.
pub const SESSION_VAR: &str = "CLAUDE_CODEX_USAGE_TERMINAL";
/// Com qualquer valor, os comandos interceptados abrem a CLI direto.
pub const DIRECT_VAR: &str = "CLAUDE_CODEX_USAGE_DIRECT";
/// Opção do host seguida do programa a manter e dos argumentos dele.
pub const HOST_FLAG: &str = "--host";
/// Opção do host que mostra um terminal já aberto na janela atual.
pub const ATTACH_FLAG: &str = "--attach";

/// Maior mensagem aceita: um retrato do terminal com todo o histórico fica bem abaixo disso.
const MAX_LEN: usize = 64 * 1024 * 1024;
const HEADER: usize = 5;

/// Linhas e colunas de um terminal.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
}

impl Size {
    /// O pseudoterminal não aceita zero nem valores acima de `i16`.
    pub fn sane(self) -> Self {
        Size { cols: self.cols.clamp(2, 1000), rows: self.rows.clamp(1, 1000) }
    }
}

/// Quem está mostrando o terminal.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Viewer {
    /// a janela de um terminal do Windows
    Window,
    /// a janela do app
    App,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Attached {
    pub viewer: Viewer,
    pub pid: u32,
}

/// O que o app consulta sobre um terminal.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub size: Size,
    pub attached: Vec<Attached>,
}

/// De quem mostra para o host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// primeira mensagem de quem vai mostrar o terminal: passa a ser o lugar em uso
    Hello { viewer: Viewer, size: Size },
    Input(Vec<u8>),
    Resize(Size),
    /// volta a ser o lugar em uso
    Activate(Size),
    /// só pergunta quem está mostrando o terminal; não precisa de `Hello`
    Status,
    /// encerra a CLI, como fechar a janela dela
    End,
}

/// Do host para quem mostra.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Output(Vec<u8>),
    /// a tela inteira com o histórico, para desenhar do zero neste tamanho
    Snapshot { size: Size, bytes: Vec<u8> },
    /// o terminal está em uso em outro lugar: nada mais chega até um `Activate`
    Parked,
    Exit { code: i32 },
    Status(Status),
}

fn invalid(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

fn size_bytes(size: Size) -> [u8; 4] {
    let ([a, b], [c, d]) = (size.cols.to_le_bytes(), size.rows.to_le_bytes());
    [a, b, c, d]
}

fn size_from(data: &[u8]) -> io::Result<Size> {
    let bytes: [u8; 4] = data.try_into().map_err(|_| invalid("tamanho"))?;
    let [a, b, c, d] = bytes;
    Ok(Size { cols: u16::from_le_bytes([a, b]), rows: u16::from_le_bytes([c, d]) }.sane())
}

fn frame(kind: u8, parts: &[&[u8]]) -> Vec<u8> {
    let len: usize = parts.iter().map(|p| p.len()).sum();
    let mut out = Vec::with_capacity(HEADER + len);
    out.push(kind);
    out.extend_from_slice(&(len as u32).to_le_bytes());
    parts.iter().for_each(|p| out.extend_from_slice(p));
    out
}

impl Request {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Request::Hello { viewer, size } => frame(1, &[&[(*viewer == Viewer::App) as u8], &size_bytes(*size)]),
            Request::Input(data) => frame(2, &[data]),
            Request::Resize(size) => frame(3, &[&size_bytes(*size)]),
            Request::Activate(size) => frame(4, &[&size_bytes(*size)]),
            Request::Status => frame(5, &[]),
            Request::End => frame(6, &[]),
        }
    }

    fn decode(kind: u8, data: Vec<u8>) -> io::Result<Self> {
        Ok(match kind {
            1 => {
                let (&viewer, size) = data.split_first().ok_or_else(|| invalid("apresentação vazia"))?;
                Request::Hello { viewer: if viewer == 1 { Viewer::App } else { Viewer::Window }, size: size_from(size)? }
            }
            2 => Request::Input(data),
            3 => Request::Resize(size_from(&data)?),
            4 => Request::Activate(size_from(&data)?),
            5 => Request::Status,
            6 => Request::End,
            _ => return Err(invalid("pedido desconhecido")),
        })
    }

    pub async fn read(from: &mut (impl AsyncRead + Unpin)) -> io::Result<Self> {
        let (kind, data) = read_frame(from).await?;
        Self::decode(kind, data)
    }
}

impl Event {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Event::Output(data) => frame(1, &[data]),
            Event::Snapshot { size, bytes } => frame(2, &[&size_bytes(*size), bytes]),
            Event::Parked => frame(3, &[]),
            Event::Exit { code } => frame(4, &[&code.to_le_bytes()]),
            // a estrutura só tem números e enums: não há como a conversão falhar
            Event::Status(status) => frame(5, &[&serde_json::to_vec(status).unwrap_or_default()]),
        }
    }

    fn decode(kind: u8, mut data: Vec<u8>) -> io::Result<Self> {
        Ok(match kind {
            1 => Event::Output(data),
            2 if data.len() >= 4 => {
                let bytes = data.split_off(4);
                Event::Snapshot { size: size_from(&data)?, bytes }
            }
            3 => Event::Parked,
            4 => Event::Exit { code: i32::from_le_bytes(data.as_slice().try_into().map_err(|_| invalid("código"))?) },
            5 => Event::Status(serde_json::from_slice(&data).map_err(|_| invalid("situação"))?),
            _ => return Err(invalid("evento desconhecido")),
        })
    }

    pub async fn read(from: &mut (impl AsyncRead + Unpin)) -> io::Result<Self> {
        let (kind, data) = read_frame(from).await?;
        Self::decode(kind, data)
    }
}

async fn read_frame(from: &mut (impl AsyncRead + Unpin)) -> io::Result<(u8, Vec<u8>)> {
    let mut header = [0u8; HEADER];
    from.read_exact(&mut header).await?;
    let [kind, a, b, c, d] = header;
    let len = u32::from_le_bytes([a, b, c, d]) as usize;
    if len > MAX_LEN {
        return Err(invalid("mensagem grande demais"));
    }
    let mut data = vec![0u8; len];
    from.read_exact(&mut data).await?;
    Ok((kind, data))
}

pub async fn send(to: &mut (impl AsyncWrite + Unpin), frame: &[u8]) -> io::Result<()> {
    to.write_all(frame).await?;
    to.flush().await
}

#[cfg(all(test, feature = "host"))]
mod tests {
    use super::*;

    const SIZE: Size = Size { cols: 120, rows: 30 };

    fn run<T>(work: impl std::future::Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(work)
    }

    #[test]
    fn requests_survive_the_round_trip() {
        for request in [
            Request::Hello { viewer: Viewer::App, size: SIZE },
            Request::Hello { viewer: Viewer::Window, size: SIZE },
            Request::Input("ação\r".into()),
            Request::Resize(SIZE),
            Request::Activate(SIZE),
            Request::Status,
            Request::End,
        ] {
            assert_eq!(run(Request::read(&mut request.encode().as_slice())).unwrap(), request);
        }
    }

    #[test]
    fn events_survive_the_round_trip() {
        let status = Status { size: SIZE, attached: vec![Attached { viewer: Viewer::Window, pid: 7 }] };
        for event in [
            Event::Output(b"\x1b[1mx".to_vec()),
            Event::Snapshot { size: SIZE, bytes: b"tela".to_vec() },
            Event::Parked,
            Event::Exit { code: -1 },
            Event::Status(status),
        ] {
            assert_eq!(run(Event::read(&mut event.encode().as_slice())).unwrap(), event);
        }
    }

    #[test]
    fn damaged_messages_are_refused() {
        let huge = [2u8, 0xff, 0xff, 0xff, 0xff];
        assert_eq!(run(Request::read(&mut huge.as_slice())).unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert!(run(Request::read(&mut [9u8, 0, 0, 0, 0].as_slice())).is_err());
        assert!(run(Request::read(&mut [3u8, 1, 0, 0, 0, 1].as_slice())).is_err(), "tamanho pela metade");
        assert!(run(Event::read(&mut [2u8, 1, 0, 0, 0, 1].as_slice())).is_err());
    }

    #[test]
    fn size_never_reaches_the_terminal_as_zero() {
        let request = Request::Resize(Size { cols: 0, rows: 0 }).encode();
        assert_eq!(run(Request::read(&mut request.as_slice())).unwrap(), Request::Resize(Size { cols: 2, rows: 1 }));
    }
}
