//! O processo em segundo plano: roda a CLI num pseudoterminal e a mostra a quem se conectar. Fechar a
//! última janela do Windows encerra a CLI; sair do app, não. Só um lugar por vez está em uso (é o tamanho dele que vale); os outros
//! ficam avisados e voltam quando o usuário digita neles.

use crate::filter::Filter;
use crate::pipe;
use crate::protocol::{send, Attached, Event, Request, Size, Status, Viewer, SESSION_VAR};
use crate::screen::Screen;
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use std::ffi::{c_void, OsString};
use std::io::{self, Read, Write};
use std::os::windows::io::AsRawHandle;
use std::path::PathBuf;
use std::sync::{mpsc as blocking, Arc};
use std::time::Duration;
use tokio::io::{split, AsyncWriteExt, ReadHalf};
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use tokio::sync::mpsc;
use tokio::time::{interval, sleep, timeout, Instant};
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows_sys::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows_sys::Win32::System::Pipes::GetNamedPipeClientProcessId;

/// Quanto o host espera pela primeira janela antes de desistir (sem ter aberto a CLI).
const FIRST_VIEWER: Duration = Duration::from_secs(10);
/// Depois que a CLI sai, a saída ainda pode estar a caminho.
const DRAIN_QUIET: Duration = Duration::from_millis(60);
const DRAIN_LIMIT: Duration = Duration::from_millis(1000);
/// Tempo para quem mostra receber o fim antes de o processo sair.
const FAREWELL: Duration = Duration::from_millis(500);
/// Mensagens à espera de cada lugar. Quem não acompanha perde o que passou e recebe a tela inteira.
const QUEUE: usize = 256;
const RECHECK: Duration = Duration::from_millis(100);
const READ_BUFFER: usize = 32 * 1024;
/// Só o dono do objeto (o próprio usuário) e o sistema; `P` ignora o que seria herdado.
const PIPE_ACCESS: &str = "D:P(A;;GA;;;OW)(A;;GA;;;SY)";

type ClientId = u64;

/// O que rodar: programa, argumentos e pasta.
pub struct Program {
    pub exe: PathBuf,
    pub args: Vec<OsString>,
    pub dir: PathBuf,
}

enum Message {
    Connected { id: ClientId, pid: u32, frames: mpsc::Sender<Arc<Vec<u8>>> },
    Request(ClientId, Request),
    Gone(ClientId),
    Output(Vec<u8>),
    Exited(i32),
}

struct Client {
    id: ClientId,
    pid: u32,
    frames: mpsc::Sender<Arc<Vec<u8>>>,
    /// preenchido pelo `Hello`; quem só consulta não tem
    viewer: Option<(Viewer, Size)>,
    /// perdeu mensagens ou entrou com a CLI na tela alternativa: precisa da tela inteira
    stale: bool,
    alternate: bool,
}

struct Pty {
    master: Box<dyn MasterPty + Send>,
    input: blocking::Sender<Vec<u8>>,
}

struct Session {
    pty: Option<Pty>,
    screen: Screen,
    filter: Filter,
    clients: Vec<Client>,
    active: Option<ClientId>,
}

/// Roda o host até a CLI terminar.
pub fn run(program: Program) -> io::Result<()> {
    // a pasta do projeto não fica presa a este processo nem entra na busca de DLLs
    if let Some(dir) = std::env::current_exe()?.parent() {
        std::env::set_current_dir(dir)?;
    }
    tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(serve(program))
}

async fn serve(program: Program) -> io::Result<()> {
    let (messages, mut inbox) = mpsc::channel(64);
    let first = listen(true)?;
    tokio::spawn(accept(first, messages.clone()));

    let Ok(Some((client, size))) = timeout(FIRST_VIEWER, first_viewer(&mut inbox)).await else {
        return Err(io::ErrorKind::TimedOut.into());
    };
    let mut session = Session {
        pty: Some(open(&program, size, messages)?),
        screen: Screen::new(size),
        filter: Filter::default(),
        active: Some(client.id),
        clients: vec![client],
    };
    session.run(&mut inbox).await;
    Ok(())
}

/// Espera a janela que abriu o host dizer o tamanho dela. Consultas até lá ficam sem resposta.
async fn first_viewer(inbox: &mut mpsc::Receiver<Message>) -> Option<(Client, Size)> {
    let mut waiting: Vec<Client> = Vec::new();
    loop {
        match inbox.recv().await? {
            Message::Connected { id, pid, frames } => waiting.push(Client::new(id, pid, frames)),
            Message::Request(id, Request::Hello { viewer, size }) => {
                let at = waiting.iter().position(|c| c.id == id)?;
                let client = waiting.swap_remove(at);
                return Some((Client { viewer: Some((viewer, size)), ..client }, size));
            }
            Message::Gone(id) => waiting.retain(|c| c.id != id),
            _ => {}
        }
    }
}

// ---------------- pseudoterminal ----------------

fn pty_size(size: Size) -> PtySize {
    PtySize { rows: size.rows, cols: size.cols, pixel_width: 0, pixel_height: 0 }
}

fn open(program: &Program, size: Size, messages: mpsc::Sender<Message>) -> io::Result<Pty> {
    let pair = native_pty_system().openpty(pty_size(size)).map_err(io::Error::other)?;
    let mut command = CommandBuilder::new(&program.exe);
    command.args(&program.args);
    command.cwd(&program.dir);
    // só o ambiente da janela que abriu: a biblioteca misturaria o do registro
    command.env_clear();
    std::env::vars_os().for_each(|(name, value)| command.env(name, value));
    command.env(SESSION_VAR, std::process::id().to_string());
    let child = pair.slave.spawn_command(command).map_err(io::Error::other)?;
    drop(pair.slave);

    let reader = pair.master.try_clone_reader().map_err(io::Error::other)?;
    let writer = pair.master.take_writer().map_err(io::Error::other)?;
    let (input, typed) = blocking::channel();
    std::thread::spawn(move || write_input(writer, typed));
    let output = messages.clone();
    std::thread::spawn(move || read_output(reader, output));
    std::thread::spawn(move || wait_exit(child, messages));
    Ok(Pty { master: pair.master, input })
}

fn write_input(mut writer: Box<dyn Write + Send>, typed: blocking::Receiver<Vec<u8>>) {
    for bytes in typed {
        if writer.write_all(&bytes).and_then(|()| writer.flush()).is_err() {
            return;
        }
    }
}

fn read_output(mut reader: Box<dyn Read + Send>, messages: mpsc::Sender<Message>) {
    let mut buffer = vec![0u8; READ_BUFFER];
    while let Ok(n @ 1..) = reader.read(&mut buffer) {
        if messages.blocking_send(Message::Output(buffer[..n].to_vec())).is_err() {
            return;
        }
    }
}

fn wait_exit(mut child: Box<dyn Child + Send + Sync>, messages: mpsc::Sender<Message>) {
    let code = child.wait().map_or(1, |status| status.exit_code() as i32);
    // o receptor só some quando o processo já está saindo
    let _ = messages.blocking_send(Message::Exited(code));
}

// ---------------- conexões ----------------

fn listen(first: bool) -> io::Result<NamedPipeServer> {
    let sddl: Vec<u16> = PIPE_ACCESS.encode_utf16().chain(std::iter::once(0)).collect();
    let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    // SAFETY: texto terminado em zero; o descritor alocado aqui é liberado logo depois de criar o pipe,
    // que guarda uma cópia
    unsafe {
        let ok = ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            std::ptr::null_mut(),
        );
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        let server = ServerOptions::new()
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .create_with_security_attributes_raw(pipe::name(std::process::id()), (&raw mut attributes).cast::<c_void>());
        LocalFree(descriptor);
        server
    }
}

async fn accept(first: NamedPipeServer, messages: mpsc::Sender<Message>) {
    let mut waiting = first;
    for id in 0.. {
        if waiting.connect().await.is_err() {
            // quem conectou já desistiu: a instância não serve mais
            match listen(false) {
                Ok(next) => waiting = next,
                Err(_) => sleep(RECHECK).await,
            }
            continue;
        }
        let next = loop {
            match listen(false) {
                Ok(next) => break next,
                Err(_) => sleep(RECHECK).await,
            }
        };
        let connected = std::mem::replace(&mut waiting, next);
        if serve_client(id, connected, &messages).await.is_err() {
            return;
        }
    }
}

async fn serve_client(
    id: ClientId,
    connected: NamedPipeServer,
    messages: &mpsc::Sender<Message>,
) -> Result<(), mpsc::error::SendError<Message>> {
    let mut pid = 0;
    // SAFETY: o pipe está conectado e o destino é uma variável local
    unsafe { GetNamedPipeClientProcessId(connected.as_raw_handle(), &mut pid) };
    let (reader, mut writer) = split(connected);
    let (frames, mut queue) = mpsc::channel::<Arc<Vec<u8>>>(QUEUE);
    messages.send(Message::Connected { id, pid, frames }).await?;
    tokio::spawn(read_requests(id, reader, messages.clone()));
    tokio::spawn(async move {
        while let Some(frame) = queue.recv().await {
            if send(&mut writer, &frame).await.is_err() {
                return;
            }
        }
        // o fim é entregue por inteiro antes de o pipe fechar
        let _ = writer.shutdown().await;
    });
    Ok(())
}

async fn read_requests(id: ClientId, mut reader: ReadHalf<NamedPipeServer>, messages: mpsc::Sender<Message>) {
    while let Ok(request) = Request::read(&mut reader).await {
        if messages.send(Message::Request(id, request)).await.is_err() {
            return;
        }
    }
    let _ = messages.send(Message::Gone(id)).await;
}

// ---------------- a sessão ----------------

impl Client {
    fn new(id: ClientId, pid: u32, frames: mpsc::Sender<Arc<Vec<u8>>>) -> Self {
        Client { id, pid, frames, viewer: None, stale: false, alternate: false }
    }

    fn is_window(&self) -> bool {
        matches!(self.viewer, Some((Viewer::Window, _)))
    }

    /// Fila cheia: marca para receber a tela inteira quando voltar a acompanhar.
    fn push(&mut self, frame: &Arc<Vec<u8>>) {
        if self.frames.try_send(frame.clone()).is_err() {
            self.stale = true;
        }
    }
}

impl Session {
    async fn run(&mut self, inbox: &mut mpsc::Receiver<Message>) {
        let mut recheck = interval(RECHECK);
        loop {
            tokio::select! {
                message = inbox.recv() => match message {
                    Some(Message::Exited(code)) => return self.finish(code, inbox).await,
                    Some(message) => self.handle(message),
                    None => return,
                },
                _ = recheck.tick() => self.refresh_stale(),
            }
        }
    }

    fn handle(&mut self, message: Message) {
        match message {
            Message::Output(bytes) => self.output(&bytes),
            Message::Connected { id, pid, frames } => self.clients.push(Client::new(id, pid, frames)),
            Message::Request(id, request) => self.request(id, request),
            Message::Gone(id) => self.gone(id),
            Message::Exited(_) => {}
        }
    }

    fn output(&mut self, bytes: &[u8]) {
        let was_alternate = self.screen.in_alternate();
        let replies = self.screen.feed(bytes);
        if !replies.is_empty() {
            self.type_in(replies);
        }
        let shown = self.filter.pass(bytes);
        let left_alternate = was_alternate && !self.screen.in_alternate();
        if shown.is_empty() {
            return;
        }
        let frame = Arc::new(Event::Output(shown).encode());
        let Some(client) = self.active_client() else { return };
        if client.stale {
            return;
        }
        client.push(&frame);
        // quem chegou com a tela alternativa aberta nunca viu o que havia atrás dela
        if left_alternate && std::mem::take(&mut client.alternate) {
            client.stale = true;
            self.refresh_stale();
        }
    }

    fn type_in(&self, bytes: Vec<u8>) {
        if let Some(pty) = &self.pty {
            // só falha com a CLI já encerrada
            let _ = pty.input.send(bytes);
        }
    }

    fn active_client(&mut self) -> Option<&mut Client> {
        let active = self.active?;
        self.clients.iter_mut().find(|c| c.id == active)
    }

    fn request(&mut self, id: ClientId, request: Request) {
        match request {
            Request::Hello { viewer, size } => {
                if let Some(client) = self.clients.iter_mut().find(|c| c.id == id) {
                    client.viewer = Some((viewer, size));
                }
                self.activate(id, size);
            }
            // o que sobrou na fila de quem acabou de sair de uso não é do terminal
            Request::Input(bytes) if self.active == Some(id) => self.type_in(bytes),
            Request::Input(_) => {}
            Request::Resize(size) => {
                self.remember_size(id, size);
                if self.active == Some(id) {
                    self.resize(size);
                }
            }
            Request::Activate(size) => {
                self.remember_size(id, size);
                self.activate(id, size);
            }
            Request::Status => self.answer_status(id),
            Request::End => self.close_pty(),
        }
    }

    fn remember_size(&mut self, id: ClientId, size: Size) {
        if let Some((_, known)) = self.clients.iter_mut().find(|c| c.id == id).and_then(|c| c.viewer.as_mut()) {
            *known = size;
        }
    }

    fn activate(&mut self, id: ClientId, size: Size) {
        if !self.clients.iter().any(|c| c.id == id && c.viewer.is_some()) {
            return;
        }
        if let Some(previous) = self.active_client().filter(|c| c.id != id) {
            previous.push(&Arc::new(Event::Parked.encode()));
        }
        self.active = Some(id);
        self.resize(size);
        if let Some(client) = self.active_client() {
            client.stale = true;
        }
        self.refresh_stale();
    }

    fn resize(&mut self, size: Size) {
        if self.screen.size() == size {
            return;
        }
        self.screen.resize(size);
        if let Some(pty) = &self.pty {
            // se falhar, a CLI continua no tamanho anterior
            let _ = pty.master.resize(pty_size(size));
        }
    }

    /// Manda a tela inteira a quem está em uso e ficou para trás, assim que a fila dele esvazia.
    fn refresh_stale(&mut self) {
        let Some(client) = self.active_client().filter(|c| c.stale) else { return };
        // a fila pode ter um aviso ou restos de antes; só não pode estar cheia
        if client.frames.capacity() < QUEUE / 2 {
            return;
        }
        let alternate = self.screen.in_alternate();
        let mut bytes = self.screen.snapshot();
        if self.filter.win32_input {
            bytes.extend_from_slice(b"\x1b[?9001h");
        }
        let frame = Arc::new(Event::Snapshot { size: self.screen.size(), bytes }.encode());
        if let Some(client) = self.active_client() {
            (client.stale, client.alternate) = (false, alternate);
            client.push(&frame);
        }
    }

    fn answer_status(&mut self, id: ClientId) {
        let attached = self
            .clients
            .iter()
            .filter_map(|c| c.viewer.map(|(viewer, _)| Attached { viewer, pid: c.pid }))
            .collect();
        let frame = Arc::new(Event::Status(Status { size: self.screen.size(), attached }).encode());
        if let Some(client) = self.clients.iter_mut().find(|c| c.id == id) {
            client.push(&frame);
        }
    }

    /// Quem saiu devolve o uso ao último lugar que ainda mostra o terminal. A última janela do Windows
    /// a fechar leva a CLI junto, mesmo com o terminal em uso no app.
    fn gone(&mut self, id: ClientId) {
        let closed_window = self.clients.iter().any(|c| c.id == id && c.is_window());
        self.clients.retain(|c| c.id != id);
        if closed_window && !self.clients.iter().any(Client::is_window) {
            self.close_pty();
        }
        if self.active != Some(id) {
            return;
        }
        self.active = None;
        if let Some((next, size)) = self.clients.iter().rev().find_map(|c| c.viewer.map(|(_, size)| (c.id, size))) {
            self.activate(next, size);
        }
    }

    async fn finish(&mut self, code: i32, inbox: &mut mpsc::Receiver<Message>) {
        let deadline = Instant::now() + DRAIN_LIMIT;
        while let Ok(Some(message)) = timeout(DRAIN_QUIET, inbox.recv()).await {
            self.handle(message);
            if Instant::now() > deadline {
                break;
            }
        }
        let frame = Arc::new(Event::Exit { code }.encode());
        self.clients.iter_mut().for_each(|c| c.push(&frame));
        self.clients.clear();
        self.close_pty();
        sleep(FAREWELL).await;
    }

    /// Como fechar a janela da CLI: o Windows a avisa e a encerra. Numa thread porque fechar o
    /// pseudoterminal pode esperar a leitura dele, que depende desta tarefa.
    fn close_pty(&mut self) {
        if let Some(pty) = self.pty.take() {
            std::thread::spawn(move || drop(pty));
        }
    }
}
