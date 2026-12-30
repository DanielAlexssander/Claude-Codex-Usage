//! Descobre as sessões do Claude Code e do Codex abertas em terminais e junta com as telas lidas.

use crate::console::{ConsoleSnapshot, TerminalScreen};
use crate::console_input::{self, KeyInput};
use crate::credentials::claude_config_dirs;
use crate::hosted;
use crate::screen_reader::{self, HelperProcess, ScreenReader};
use crate::screen_rules::{
    claude_activity, claude_state, claude_status_state, claude_will_continue, codex_activity, codex_state, codex_title,
    shows_options,
};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;
use terminal_host::locate::opens_interface;
use terminal_host::protocol::{Status, Viewer, HOST_EXE, HOST_FLAG};
use sysinfo::{Pid, Process, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

mod background;
pub(crate) mod last_reads;
mod transcript;

/// Um Codex aberto há menos que isto pode estar só carregando os servidores MCP.
const CODEX_STARTUP_MS: i64 = 60_000;
/// Limite ao subir a árvore de processos (pid reaproveitado pode formar ciclo).
const MAX_ANCESTORS: usize = 32;
/// Folga entre o processo do Claude nascer e o arquivo de sessão registrar o início.
const START_TOLERANCE_MS: i64 = 5_000;
/// Subcomandos do Codex que não abrem a interface no terminal.
const CODEX_HEADLESS: &[&str] = &[
    "a", "app", "app-server", "apply", "cloud", "completion", "debug", "doctor", "e", "exec", "exec-server",
    "features", "help", "login", "logout", "mcp", "mcp-server", "p", "plugin", "proto", "remote-control",
    "responses-api-proxy", "review", "sandbox", "stdio-to-uds", "update",
];
/// Opções do Codex cujo valor vem no argumento seguinte (não é um subcomando).
const CODEX_VALUE_OPTIONS: &[&str] = &[
    "-a", "-C", "-c", "-i", "-m", "-p", "-s", "--add-dir", "--ask-for-approval", "--cd", "--config", "--disable",
    "--enable", "--image", "--local-provider", "--model", "--profile", "--remote", "--sandbox",
];

/// Processos do Claude que não são um terminal do usuário, além dos que `opens_interface` conhece.
const CLAUDE_INTERNAL: &[&str] = &["--ant-search-server", "--bg-pty-host", "daemon"];

/// Variável que liga o code mode do Claude Code.
const CODE_MODE_VAR: &str = "CLAUDE_CODE_EXPERIMENTAL_CODE_MODE";

pub const GONE: &str = "Esse terminal não está mais aberto.";
const NOT_TYPED: &str =
    "Este terminal não aceitou o que foi digitado. Se ele foi aberto como administrador, abra o app como administrador também.";

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Claude,
    Codex,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TerminalState {
    Working,
    Waiting,
    /// parado porque o uso da conta acabou
    Limited,
    Idle,
    Unknown,
}

/// Uma sessão no contrato com o front-end.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TerminalSession {
    pub pid: u32,
    pub provider: Provider,
    pub account: Option<String>,
    pub project: String,
    pub cwd: String,
    /// raiz do repositório que contém a pasta (ou a própria pasta): terminais com a mesma raiz são
    /// do mesmo projeto
    pub root: String,
    pub title: Option<String>,
    pub state: TerminalState,
    pub state_since: Option<i64>,
    /// quando a IA respondeu pela última vez (ver `transcript`); `None` enquanto ela trabalha e no Codex
    pub answered_at: Option<i64>,
    /// ms epoch de quando o uso da conta volta, se `Limited` e informado (só no Claude)
    pub resets_at: Option<i64>,
    /// `Limited`, mas o Claude vai continuar sozinho quando o uso voltar (o Codex não faz isso)
    pub continues: bool,
    pub started_at: Option<i64>,
    pub activity: Option<String>,
    pub screen: Option<TerminalScreen>,
    /// processo que mantém o terminal aberto por um comando interceptado (ver `hosted`): com ele o app
    /// mostra o terminal de verdade, e não um espelho
    pub host: Option<u32>,
    /// alguma janela do Windows mostra o terminal (os que têm `host` continuam sem ela)
    pub has_window: bool,
    /// Claude aberto que ainda não começou uma sessão: está carregando ou espera uma resposta antes disso
    /// (confiar na pasta, entrar na conta)
    #[serde(skip)]
    pub starting: bool,
    /// só para o app (ver `recovery`)
    #[serde(skip)]
    pub resume: Resume,
}

/// O que é preciso para reabrir a sessão num terminal novo.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Resume {
    /// conversa do Claude, ou a que o Codex recebeu em `resume <id>`
    pub session_id: Option<String>,
    pub chrome: bool,
    pub code_mode: bool,
    pub codex_home: Option<PathBuf>,
    /// ms epoch
    pub last_activity: Option<i64>,
    /// id anterior da conversa, quando ela passou para segundo plano e continuou com outro
    pub replaces: Option<String>,
}

/// O que interessa de um processo do sistema.
#[derive(Clone, Debug, Default)]
struct ProcInfo {
    parent: Option<u32>,
    /// nome do executável, em minúsculas
    name: String,
    /// argumentos sem o programa (este e os três seguintes, só nos processos do Claude, do Codex e dos hosts)
    args: Vec<String>,
    cwd: Option<PathBuf>,
    codex_home: Option<PathBuf>,
    code_mode: bool,
    /// é um comando interceptado, e não a CLI
    intercepted: bool,
    /// foi criado suspenso e abandonado: não é um terminal
    never_ran: bool,
    /// segundos desde 1970
    started_secs: u64,
}

/// Se os argumentos abrem a interface do Codex no terminal (e não um subcomando sem tela).
fn is_codex_tui(args: &[String]) -> bool {
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        if CODEX_VALUE_OPTIONS.contains(&arg.as_str()) {
            rest.next();
        } else if !arg.starts_with('-') {
            // o primeiro argumento solto é o subcomando ou o pedido inicial
            return !CODEX_HEADLESS.contains(&arg.as_str());
        }
    }
    true
}

fn is_codex_name(name: &str) -> bool {
    matches!(name, "codex" | "codex.exe")
}

fn is_claude_name(name: &str) -> bool {
    matches!(name, "claude" | "claude.exe")
}

fn is_listed_codex(proc: &ProcInfo) -> bool {
    is_codex_name(&proc.name) && !proc.intercepted && !proc.never_ran && is_codex_tui(&proc.args)
}

/// Um Claude num terminal; os processos auxiliares dele são filhos do próprio Claude.
fn is_claude_tui(proc: &ProcInfo, parent: Option<&ProcInfo>) -> bool {
    let args: Vec<OsString> = proc.args.iter().map(OsString::from).collect();
    is_claude_name(&proc.name)
        && !proc.intercepted
        && !proc.never_ran
        && opens_interface("claude", &args)
        && !proc.args.iter().any(|a| CLAUDE_INTERNAL.contains(&a.as_str()))
        && !parent.is_some_and(|p| is_claude_name(&p.name) && !p.intercepted)
}

/// Conta do Codex: nome da pasta de `CODEX_HOME`, sem o ponto.
fn codex_account(codex_home: Option<&Path>) -> String {
    codex_home
        .and_then(Path::file_name)
        .map(|n| n.to_string_lossy().trim_start_matches('.').to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "codex".into())
}

/// `~/.claude/sessions/<pid>.json` (só os campos usados).
#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ClaudeFile {
    pid: u32,
    cwd: String,
    started_at: Option<i64>,
    kind: Option<String>,
    entrypoint: Option<String>,
    name: Option<String>,
    status: Option<String>,
    status_updated_at: Option<i64>,
    session_id: Option<String>,
    updated_at: Option<i64>,
    /// na sessão em segundo plano: a identificação dela
    job_id: Option<String>,
    /// no terminal: a sessão em segundo plano que ele passou a mostrar
    parked_job_id: Option<String>,
    /// preenchido pelo app (ver `background::with_parked`)
    #[serde(skip)]
    replaces: Option<String>,
}

impl ClaudeFile {
    /// Sessão aberta num terminal (e não de SDK, IDE ou segundo plano).
    fn is_interactive(&self) -> bool {
        self.kind.as_deref().is_none_or(|k| k == "interactive") && self.entrypoint.as_deref().is_none_or(|e| e == "cli")
    }
}

/// Pasta ausente é normal; arquivo ilegível ou pela metade fica de fora desta leitura.
fn read_claude_files(session_dirs: &[PathBuf]) -> Vec<ClaudeFile> {
    session_dirs
        .iter()
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|x| x == "json"))
        .filter_map(|path| std::fs::read(path).ok())
        .filter_map(|bytes| serde_json::from_slice::<ClaudeFile>(&bytes).ok())
        .collect()
}

fn project_name(cwd: &str) -> String {
    Path::new(cwd).file_name().map_or_else(|| cwd.to_string(), |n| n.to_string_lossy().into_owned())
}

/// Pasta mais próxima, de `cwd` para cima, que tem um `.git`. Sem repositório vale a própria `cwd`.
fn project_root(cwd: &str) -> String {
    // um servidor que não responde seguraria a leitura inteira
    if cwd.starts_with(r"\\") {
        return cwd.to_string();
    }
    let root = Path::new(cwd).ancestors().find(|dir| dir.join(".git").exists());
    root.map_or_else(|| cwd.to_string(), |dir| dir.to_string_lossy().into_owned())
}

/// Conversa pedida em `claude --resume <id>`.
fn claude_resumed_id(args: &[String]) -> Option<String> {
    let pair = args.windows(2).find(|pair| matches!(pair[0].as_str(), "--resume" | "-r"))?;
    crate::terminal::SessionId::parse(&pair[1]).map(|_| pair[1].clone())
}

/// Conversa pedida em `codex resume <id>`.
fn codex_resumed_id(args: &[String]) -> Option<String> {
    let at = args.iter().position(|a| a == "resume")?;
    args[at + 1..].iter().find(|a| crate::terminal::SessionId::parse(a).is_some()).cloned()
}

/// O processo da sessão; `None` se ele não existe mais (ou o pid já é de outro processo).
fn process_of<'a>(file: &ClaudeFile, procs: &'a HashMap<u32, ProcInfo>) -> Option<&'a ProcInfo> {
    let proc = procs.get(&file.pid)?;
    if !(proc.name.starts_with("claude") || proc.name.starts_with("node")) {
        return None;
    }
    // processo nascido depois da sessão: o arquivo sobrou de outro e o pid foi reaproveitado
    let born = i64::try_from(proc.started_secs).unwrap_or(i64::MAX).saturating_mul(1000);
    let reused = file.started_at.is_some_and(|started| born > started.saturating_add(START_TOLERANCE_MS));
    (!reused).then_some(proc)
}

fn claude_session(file: ClaudeFile, proc: &ProcInfo) -> TerminalSession {
    let resume = Resume {
        session_id: file.session_id,
        chrome: proc.args.iter().any(|a| a == "--chrome"),
        code_mode: proc.code_mode,
        codex_home: None,
        last_activity: file.updated_at.max(file.status_updated_at).or(file.started_at),
        replaces: file.replaces,
    };
    TerminalSession {
        pid: file.pid,
        provider: Provider::Claude,
        account: None,
        project: project_name(&file.cwd),
        root: project_root(&file.cwd),
        resume,
        title: file.name.filter(|n| !n.trim().is_empty()),
        cwd: file.cwd,
        state: claude_status_state(file.status.as_deref()),
        state_since: file.status_updated_at,
        answered_at: None,
        resets_at: None,
        continues: false,
        started_at: file.started_at,
        activity: None,
        screen: None,
        has_window: true,
        host: None,
        starting: false,
    }
}

/// O Claude só grava o arquivo de sessão depois das perguntas iniciais: até lá, vale o processo.
fn starting_claude(pid: u32, proc: &ProcInfo) -> TerminalSession {
    let resume = Resume {
        // reaberto e ainda perguntando algo: já se sabe qual é a conversa, para não abri-la em dobro
        session_id: claude_resumed_id(&proc.args),
        code_mode: proc.code_mode,
        chrome: proc.args.iter().any(|a| a == "--chrome"),
        ..Resume::default()
    };
    TerminalSession { provider: Provider::Claude, account: None, starting: true, resume, ..codex_session(pid, proc) }
}

fn codex_session(pid: u32, proc: &ProcInfo) -> TerminalSession {
    let cwd = proc.cwd.as_deref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    TerminalSession {
        pid,
        provider: Provider::Codex,
        account: Some(codex_account(proc.codex_home.as_deref())),
        project: project_name(&cwd),
        root: project_root(&cwd),
        resume: Resume {
            session_id: codex_resumed_id(&proc.args),
            codex_home: proc.codex_home.clone(),
            ..Resume::default()
        },
        cwd,
        title: None,
        state: TerminalState::Unknown,
        state_since: None,
        answered_at: None,
        resets_at: None,
        continues: false,
        started_at: i64::try_from(proc.started_secs).ok().map(|s| s * 1000),
        activity: None,
        screen: None,
        has_window: true,
        host: None,
        starting: false,
    }
}

/// Pai do processo, se ainda for o mesmo: um "pai" que nasceu depois do filho reaproveitou o pid.
fn real_parent(pid: u32, procs: &HashMap<u32, ProcInfo>) -> Option<u32> {
    let child = procs.get(&pid)?;
    let parent = child.parent?;
    procs.get(&parent).filter(|p| p.started_secs <= child.started_secs).map(|_| parent)
}

fn descends_from(pid: u32, ancestor: u32, procs: &HashMap<u32, ProcInfo>) -> bool {
    std::iter::successors(Some(pid), |&p| real_parent(p, procs)).take(MAX_ANCESTORS).any(|p| p == ancestor)
}

/// O mesmo executável também abre os `.cmd` dentro do terminal (`--exec`) e mostra um terminal numa
/// janela (`--attach`): só o host atende conexões.
fn is_host(proc: &ProcInfo) -> bool {
    proc.name == HOST_EXE && proc.args.first().is_some_and(|flag| flag == HOST_FLAG)
}

/// O host mais próximo acima do processo e a distância até ele.
fn host_above(pid: u32, procs: &HashMap<u32, ProcInfo>) -> Option<(u32, usize)> {
    std::iter::successors(Some(pid), |&p| real_parent(p, procs))
        .take(MAX_ANCESTORS)
        .enumerate()
        .find(|(_, p)| procs.get(p).is_some_and(is_host))
        .map(|(distance, host)| (host, distance))
}

/// Liga cada sessão ao host dela. Uma CLI aberta em outra janela por algo que roda dentro do terminal
/// também descende do host, mas não aparece nele: vale a mais próxima.
fn with_hosts(found: Vec<TerminalSession>, procs: &HashMap<u32, ProcInfo>) -> Vec<TerminalSession> {
    let hosts: HashMap<u32, (u32, usize)> = found.iter().filter_map(|s| Some((s.pid, host_above(s.pid, procs)?))).collect();
    let nearest = |host: u32| hosts.iter().filter(|(_, h)| h.0 == host).min_by_key(|(&pid, h)| (h.1, pid)).map(|(&pid, _)| pid);
    let assigned: HashMap<u32, u32> =
        hosts.iter().filter(|(&pid, h)| nearest(h.0) == Some(pid)).map(|(&pid, h)| (pid, h.0)).collect();
    found
        .into_iter()
        .map(|s| TerminalSession { host: assigned.get(&s.pid).copied(), ..s })
        .collect()
}

/// Sessões abertas (ainda sem tela), em ordem estável.
fn discover(session_dirs: &[PathBuf], procs: &HashMap<u32, ProcInfo>, own_pid: u32) -> Vec<TerminalSession> {
    let parent_of = |pid: u32| real_parent(pid, procs).and_then(|id| procs.get(&id));
    let files: Vec<(ClaudeFile, &ProcInfo)> =
        read_claude_files(session_dirs).into_iter().filter_map(|f| process_of(&f, procs).map(|p| (f, p))).collect();
    let jobs: HashMap<String, ClaudeFile> =
        files.iter().filter_map(|(file, _)| Some((file.job_id.clone()?, file.clone()))).collect();
    let started: HashSet<u32> = files.iter().map(|(file, _)| file.pid).collect();
    let starting = procs
        .iter()
        .filter(|(pid, proc)| !started.contains(pid) && is_claude_tui(proc, parent_of(**pid)))
        .map(|(&pid, proc)| match background::shown_by(pid, procs, &jobs) {
            Some(job) => background::attached_session(pid, proc, job),
            None => starting_claude(pid, proc),
        });
    let claude = files
        .into_iter()
        .filter(|(file, _)| file.is_interactive())
        .map(|(file, proc)| claude_session(background::with_parked(file, &jobs), proc));
    let codex = procs
        .iter()
        .filter(|(&pid, proc)| is_listed_codex(proc) && !parent_of(pid).is_some_and(is_listed_codex))
        .map(|(&pid, proc)| codex_session(pid, proc));
    let mut found: Vec<TerminalSession> = claude
        .chain(starting)
        .chain(codex)
        // o que o próprio app abre em segundo plano (renovação do login) não é terminal do usuário
        // (os terminais que ele abre dentro de um host são)
        .filter(|s| host_above(s.pid, procs).is_some() || !descends_from(s.pid, own_pid, procs))
        .collect();
    // dois arquivos com o mesmo pid: vale o mais novo
    found.sort_by_key(|s| Reverse(s.started_at));
    let mut seen = HashSet::new();
    found.retain(|s| seen.insert(s.pid));
    found.sort_by_key(|s| (s.started_at, s.pid));
    with_hosts(found, procs)
}

fn line_texts(screen: &TerminalScreen) -> Vec<String> {
    screen.lines.iter().map(|runs| runs.iter().map(|(text, _, _)| text.as_str()).collect()).collect()
}

/// Se cada Codex estava no meio de uma tarefa na última leitura.
type BusyCodex = HashMap<u32, bool>;

fn was_busy(session: &TerminalSession, known: &BusyCodex, now: i64) -> bool {
    // visto pela primeira vez: só um recém-aberto pode estar com o girador sem ter uma tarefa
    let old = || session.started_at.is_some_and(|at| now - at > CODEX_STARTUP_MS);
    known.get(&session.pid).copied().unwrap_or_else(old)
}

fn busy_codex(sessions: &[TerminalSession], known: &BusyCodex) -> BusyCodex {
    let busy = |s: &TerminalSession| match s.state {
        TerminalState::Unknown => known.get(&s.pid).copied(),
        state => Some(matches!(state, TerminalState::Working | TerminalState::Waiting)),
    };
    sessions.iter().filter(|s| s.provider == Provider::Codex).filter_map(|s| Some((s.pid, busy(s)?))).collect()
}

/// Sessão completada com o que foi lido do terminal dela.
fn apply_screen(session: TerminalSession, snapshot: Option<ConsoleSnapshot>, was_busy: bool) -> TerminalSession {
    let (console_title, screen) = snapshot.map_or((None, None), |s| (s.title, s.screen));
    let lines = screen.as_ref().map(line_texts);
    let provider = session.provider;
    let state = match provider {
        Provider::Claude if session.starting && lines.as_deref().is_some_and(shows_options) => TerminalState::Waiting,
        Provider::Claude => lines.as_deref().map_or(session.state, |l| claude_state(session.state, l)),
        Provider::Codex => codex_state(console_title.as_deref(), lines.as_deref(), was_busy),
    };
    let activity = lines.as_deref().filter(|_| state == TerminalState::Working).and_then(|l| match provider {
        Provider::Claude => claude_activity(l),
        Provider::Codex => codex_activity(l),
    });
    let title = match provider {
        Provider::Claude => session.title,
        Provider::Codex => codex_title(console_title.as_deref()),
    };
    // o horário do arquivo é o do status que a tela acabou de contradizer
    let overridden = provider == Provider::Claude && state != session.state;
    let state_since = session.state_since.filter(|_| !overridden);
    TerminalSession { title, state, state_since, activity, screen, ..session }
}

// ---------------- processos do sistema ----------------

fn process_name(proc: &Process) -> String {
    proc.name().to_string_lossy().to_lowercase()
}

/// Do ambiente do processo só saem as variáveis pedidas aqui; o resto é descartado.
fn variable(environ: &[OsString], name: &str) -> Option<String> {
    environ.iter().find_map(|var| {
        let var = var.to_string_lossy();
        let (key, value) = var.split_once('=')?;
        key.eq_ignore_ascii_case(name).then(|| value.to_string())
    })
}

fn proc_info(proc: &Process) -> ProcInfo {
    ProcInfo {
        parent: proc.parent().map(Pid::as_u32),
        name: process_name(proc),
        args: proc.cmd().iter().skip(1).map(|a| a.to_string_lossy().into_owned()).collect(),
        cwd: proc.cwd().map(Path::to_path_buf),
        codex_home: variable(proc.environ(), "CODEX_HOME").map(PathBuf::from),
        code_mode: variable(proc.environ(), CODE_MODE_VAR).is_some_and(|v| v == "1"),
        intercepted: proc.exe().and_then(Path::parent).is_some_and(|dir| crate::intercept::dir().is_some_and(|own| dir == own)),
        // sem acesso ao processo (de administrador) a pasta também não é lida: aí não se conclui nada
        never_ran: proc.cwd().is_some() && proc.accumulated_cpu_time() == 0,
        started_secs: proc.start_time(),
    }
}

/// Todos os processos com o básico; linha de comando, pasta e ambiente só
/// dos `claude` e `codex` e dos hosts.
/// O `System` é reaproveitado entre as leituras; os processos que morreram saem dele.
fn system_processes(system: &mut System) -> HashMap<u32, ProcInfo> {
    let basics = ProcessRefreshKind::nothing().without_tasks();
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, basics);
    let detailed: Vec<Pid> = system
        .processes()
        .iter()
        .filter(|(_, p)| {
            let name = process_name(p);
            is_codex_name(&name) || is_claude_name(&name) || name == HOST_EXE
        })
        .map(|(&pid, _)| pid)
        .collect();
    if !detailed.is_empty() {
        let details = basics
            .with_cpu()
            .with_cmd(UpdateKind::Always)
            .with_cwd(UpdateKind::Always)
            .with_exe(UpdateKind::OnlyIfNotSet)
            .with_environ(UpdateKind::Always);
        system.refresh_processes_specifics(ProcessesToUpdate::Some(&detailed), false, details);
    }
    system.processes().iter().map(|(pid, p)| (pid.as_u32(), proc_info(p))).collect()
}

// ---------------- leitura completa ----------------

/// Sessões abertas agora, sem ler nenhuma tela (para a recuperação, que não depende da janela).
pub fn open_sessions(system: &mut System) -> Vec<TerminalSession> {
    discover(&session_dirs(), &system_processes(system), std::process::id())
}

fn session_dirs() -> Vec<PathBuf> {
    claude_config_dirs().iter().map(|d| d.join("sessions")).collect()
}

/// Janela de cada terminal listado (`None`: sem janela visível).
pub type TerminalWindows = HashMap<u32, Option<isize>>;

/// Junta sessões e telas. Terminal que não foi lido nesta rodada mantém a janela já conhecida.
fn join(
    found: Vec<TerminalSession>,
    snapshots: Vec<ConsoleSnapshot>,
    previous: &TerminalWindows,
    was_busy: impl Fn(&TerminalSession) -> bool,
) -> (Vec<TerminalSession>, TerminalWindows) {
    let mut by_pid: HashMap<u32, ConsoleSnapshot> = snapshots.into_iter().map(|s| (s.pid, s)).collect();
    // sem arquivo de sessão, só a tela confirma que o processo é um terminal
    let has_screen = |pid: u32| by_pid.get(&pid).is_some_and(|r| r.screen.is_some()) || previous.contains_key(&pid);
    let found: Vec<TerminalSession> = found.into_iter().filter(|s| !s.starting || has_screen(s.pid)).collect();
    let windows = found
        .iter()
        .map(|s| {
            let read = by_pid.get(&s.pid).filter(|r| r.hwnd.is_some() || r.screen.is_some());
            let window = read.map_or_else(|| previous.get(&s.pid).copied().flatten(), |r| r.hwnd);
            (s.pid, window)
        })
        .collect();
    let sessions = found.into_iter().map(|s| {
        let read = by_pid.remove(&s.pid);
        let was_busy = was_busy(&s);
        apply_screen(s, read, was_busy)
    });
    (sessions.collect(), windows)
}

/// Se há uma janela para os terminais mantidos por um host. Sem resposta, supõe-se que sim.
fn with_windows(sessions: Vec<TerminalSession>, statuses: &HashMap<u32, Status>) -> Vec<TerminalSession> {
    let has_window = |host: u32| {
        statuses.get(&host).is_none_or(|status| status.attached.iter().any(|a| a.viewer == Viewer::Window))
    };
    sessions.into_iter().map(|s| TerminalSession { has_window: s.host.is_none_or(has_window), ..s }).collect()
}

/// O que se reaproveita de uma leitura para a outra.
#[derive(Default)]
struct Reading {
    system: System,
    screens: ScreenReader<HelperProcess>,
    last_reads: last_reads::LastReads,
    transcripts: transcript::Transcripts,
    busy_codex: BusyCodex,
    /// a última rodada teve problema (para registrar só quando começa)
    failing: bool,
}

impl Reading {
    fn read(&mut self, previous: &TerminalWindows) -> (Vec<TerminalSession>, TerminalWindows) {
        let found = open_sessions(&mut self.system);
        // fora do Windows não há leitura de tela
        let pids: Vec<u32> = found.iter().filter(|_| cfg!(windows)).map(|s| s.pid).collect();
        let round = self.screens.read(&pids, Instant::now(), screen_reader::start_helper);
        if let Some(problem) = round.problem.as_deref().filter(|_| !self.failing) {
            crate::diag_log(&format!("leitura dos terminais: {problem}"));
        }
        self.failing = round.problem.is_some();
        let snapshots = self.last_reads.fill(&pids, round.snapshots, Instant::now());
        let hosts: Vec<u32> = found.iter().filter_map(|s| s.host).collect();
        let statuses = hosted::statuses(&hosts);
        let now = chrono::Utc::now().timestamp_millis();
        let (sessions, windows) = join(found, snapshots, previous, |s| was_busy(s, &self.busy_codex, now));
        self.busy_codex = busy_codex(&sessions, &self.busy_codex);
        (self.with_answers(with_windows(sessions, &statuses)), windows)
    }

    /// O que o registro de cada conversa do Claude diz. Trabalhando também: sem uso e com ajudantes em
    /// segundo plano, ele continua "ocupado" até o uso voltar.
    fn with_answers(&mut self, sessions: Vec<TerminalSession>) -> Vec<TerminalSession> {
        let ids: Vec<&str> = sessions.iter().filter_map(|s| s.resume.session_id.as_deref()).collect();
        self.transcripts.keep_only(&ids);
        let projects: Vec<PathBuf> = claude_config_dirs().iter().map(|d| d.join("projects")).collect();
        let mut last = |s: &TerminalSession| {
            let id = s.resume.session_id.as_deref()?;
            (s.provider == Provider::Claude).then(|| self.transcripts.last(&projects, id)).flatten()
        };
        let now = chrono::Utc::now().timestamp_millis();
        sessions
            .into_iter()
            .map(|s| match last(&s) {
                Some(last) => with_last(s, last, now),
                None => s,
            })
            .collect()
    }
}

/// O Claude leva até um minuto e meio para continuar depois que o uso volta.
const RESUMES_WITHIN_MS: i64 = 3 * 60 * 1000;

/// A sessão com o que o registro diz dela. O uso que já voltou não prende mais o terminal.
fn with_last(session: TerminalSession, last: transcript::Last, now: i64) -> TerminalSession {
    // quem agendou foi o processo: numa conversa retomada em outro, o aviso antigo não vale
    let noted = |l: &transcript::Limit| l.scheduled_at.is_some_and(|at| session.started_at.is_none_or(|start| at >= start));
    // com ajudantes em segundo plano o Claude não grava o aviso: só o rodapé diz que vai continuar
    let shown = session.screen.as_ref().map(line_texts).is_some_and(|l| claude_will_continue(&l));
    let scheduled = |l: &transcript::Limit| shown || noted(l);
    let grace = |l: &transcript::Limit| if scheduled(l) { RESUMES_WITHIN_MS } else { 0 };
    let working = session.state == TerminalState::Working;
    let limit = last.limit.filter(|l| l.resets_at.is_none_or(|at| at + grace(l) > now) && !(working && last.asked_again));
    if working && limit.is_none() {
        return session;
    }
    TerminalSession {
        continues: limit.as_ref().is_some_and(scheduled),
        activity: session.activity.filter(|_| limit.is_none()),
        answered_at: last.answered,
        state: if limit.is_some() { TerminalState::Limited } else { session.state },
        resets_at: limit.and_then(|l| l.resets_at),
        ..session
    }
}

/// Estado da leitura dos terminais, gerenciado pelo Tauri.
#[derive(Default)]
pub struct Terminals {
    reading: Mutex<Reading>,
    windows: Mutex<TerminalWindows>,
    /// última lista lida (com as telas), só em memória e só enquanto a janela existe
    last: Mutex<Vec<TerminalSession>>,
    /// auxiliar do terminal ampliado: digitar não espera a leitura de todos os outros
    control: Mutex<ScreenReader<HelperProcess>>,
}

impl Terminals {
    /// Lê as sessões abertas (bloqueia). Nunca há duas leituras ao mesmo tempo. Com `paused`
    /// (janela minimizada), devolve a última lista sem se acoplar a nenhum console.
    pub fn read(&self, paused: bool) -> Vec<TerminalSession> {
        self.read_with(paused, Reading::read)
    }

    fn read_with(
        &self,
        paused: bool,
        read: impl FnOnce(&mut Reading, &TerminalWindows) -> (Vec<TerminalSession>, TerminalWindows),
    ) -> Vec<TerminalSession> {
        if paused {
            return self.last.lock().unwrap().clone();
        }
        let mut reading = self.reading.lock().unwrap();
        let (sessions, windows) = read(&mut reading, &self.windows());
        *self.windows.lock().unwrap() = windows;
        *self.last.lock().unwrap() = sessions.clone();
        sessions
    }

    /// Só os terminais da última leitura podem ser lidos ou controlados.
    fn check_listed(&self, pid: u32) -> Result<(), String> {
        if self.windows.lock().unwrap().contains_key(&pid) { Ok(()) } else { Err(GONE.into()) }
    }

    /// A tela de um terminal, para acompanhar o que se digita nele. `None`: não deu para ler agora.
    pub fn screen(&self, pid: u32) -> Result<Option<TerminalScreen>, String> {
        self.check_listed(pid)?;
        let round = self.control.lock().unwrap().read(&[pid], Instant::now(), screen_reader::start_helper);
        Ok(round.snapshots.into_iter().find_map(|s| s.screen))
    }

    /// Digita no terminal o que o usuário digitou na janela.
    pub fn type_keys(&self, pid: u32, keys: Vec<KeyInput>) -> Result<(), String> {
        self.check_listed(pid)?;
        console_input::check(&keys)?;
        match self.control.lock().unwrap().type_keys(pid, keys, screen_reader::start_helper) {
            Ok(true) => Ok(()),
            Ok(false) => Err(NOT_TYPED.into()),
            Err(e) => {
                crate::diag_log(&format!("controle do terminal: {e}"));
                Err("Não foi possível falar com esse terminal agora.".into())
            }
        }
    }

    /// O terminal `pid` como na última leitura.
    pub fn session(&self, pid: u32) -> Result<TerminalSession, String> {
        self.last.lock().unwrap().iter().find(|s| s.pid == pid).cloned().ok_or_else(|| GONE.into())
    }

    /// Host do terminal `pid`; erro se ele é só espelhado.
    pub fn host_of(&self, pid: u32) -> Result<u32, String> {
        self.session(pid)?.host.ok_or_else(|| "Este terminal só pode ser espelhado.".into())
    }

    /// Processos que dividem o console com `pid`; vazio se não deu para ler.
    pub fn console_processes(&self, pid: u32) -> Vec<u32> {
        let round = self.control.lock().unwrap().read(&[pid], Instant::now(), screen_reader::start_helper);
        round.snapshots.into_iter().next().map(|s| s.processes).unwrap_or_default()
    }

    /// Fecha o terminal (`cmd`, PowerShell ou bash) que sobrou na janela de uma CLI encerrada.
    pub fn leave_shell(&self, pid: u32) -> Result<(), String> {
        let enter = KeyInput::Press { key: "Enter".into(), ctrl: false, alt: false, shift: false };
        let keys = vec![KeyInput::Text { text: "exit 0".into() }, enter];
        self.control.lock().unwrap().type_keys(pid, keys, screen_reader::start_helper).map(|_| ())
    }

    /// Janela do Windows em que o processo `pid` escreve.
    pub fn window_of_process(&self, pid: u32) -> Option<isize> {
        let round = self.control.lock().unwrap().read(&[pid], Instant::now(), screen_reader::start_helper);
        round.snapshots.into_iter().find_map(|s| s.hwnd)
    }

    /// Janelas da última leitura.
    pub fn windows(&self) -> TerminalWindows {
        self.windows.lock().unwrap().clone()
    }

    /// Encerra o auxiliar, solta a lista de processos e as telas guardadas (espera a leitura em
    /// andamento).
    pub fn stop(&self) {
        let mut reading = self.reading.lock().unwrap();
        *reading = Reading::default();
        self.last.lock().unwrap().clear();
        *self.control.lock().unwrap() = ScreenReader::default();
    }

    /// Depois de uma leitura que ficou na fila: se a janela já foi fechada, não sobra auxiliar.
    pub fn stop_if_closed(&self, window_open: bool) {
        if !window_open {
            self.stop();
        }
    }

    /// Como `stop`, mas sem esperar: na saída do app, um auxiliar ocupado sai sozinho quando o
    /// stdin dele fecha.
    pub fn try_stop(&self) {
        if let Ok(mut reading) = self.reading.try_lock() {
            *reading = Reading::default();
        }
        if let Ok(mut control) = self.control.try_lock() {
            *control = ScreenReader::default();
        }
    }
}

/// Uma sessão qualquer para os testes dos outros módulos.
#[cfg(test)]
pub fn sample_session() -> TerminalSession {
    TerminalSession { state: TerminalState::Idle, ..codex_session(1, &ProcInfo::default()) }
}

#[cfg(test)]
mod tests;
