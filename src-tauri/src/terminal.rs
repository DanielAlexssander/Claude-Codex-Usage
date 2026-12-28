//! Abre a CLI (Claude Code ou Codex) num terminal novo, já dentro de uma pasta: a de um projeto
//! recente (aba "Projetos" do painel) ou a clicada no menu do botão direito do Windows.
//!
//! O front-end só manda o caminho; ele precisa ser um dos projetos da última leitura local e
//! uma pasta que ainda existe. No menu do botão direito, o destino é um nome de uma lista fixa.
//! O programa executado nunca vem de fora.

use crate::state::AppState;
use crate::{diag_log, focus, intercept, windows};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Manager};

/// CLIs que o app sabe abrir.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cli {
    Claude,
    Codex,
    CodexProfile(usize),
}

impl Cli {
    pub fn from_provider(provider: &str) -> Self {
        if provider == "codex" { Cli::Codex } else { Cli::Claude }
    }
    fn bin(self) -> &'static str {
        match self {
            Cli::Claude => "claude",
            Cli::Codex => "codex",
            Cli::CodexProfile(n) => ["codex1", "codex2", "codex3"][n - 1],
        }
    }
    fn label(self) -> &'static str {
        match self {
            Cli::Claude => "Claude Code",
            Cli::Codex => "Codex",
            Cli::CodexProfile(_) => self.bin(),
        }
    }
}

/// Como abrir o Claude Code (menu do botão direito na aba "Projetos").
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Normal,
    /// `claude --chrome`: liga a integração com o navegador
    Chrome,
    /// `CLAUDE_CODE_EXPERIMENTAL_CODE_MODE=1`: code mode experimental
    Code,
    /// `--chrome` e code mode juntos (só ao reabrir um terminal que estava assim)
    ChromeCode,
}

const CODE_MODE_ENV: (&str, &str) = ("CLAUDE_CODE_EXPERIMENTAL_CODE_MODE", "1");

/// Programas que o terminal chama pelo nome: as CLIs e o que elas usam para iniciar.
const SHADOW_NAMES: [&str; 7] = ["claude", "codex", "codex1", "codex2", "codex3", "node", "cmd"];
/// Extensões que o `cmd` executa sem serem escritas (o `PATHEXT` padrão do Windows).
const SHADOW_EXTENSIONS: [&str; 11] = ["com", "exe", "bat", "cmd", "vbs", "vbe", "js", "jse", "wsf", "wsh", "msc"];

impl Mode {
    pub fn from_flags(chrome: bool, code_mode: bool) -> Self {
        match (chrome, code_mode) {
            (false, false) => Mode::Normal,
            (true, false) => Mode::Chrome,
            (false, true) => Mode::Code,
            (true, true) => Mode::ChromeCode,
        }
    }
    /// Só aceita os nomes conhecidos; qualquer outro texto do front-end é recusado.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "normal" => Some(Mode::Normal),
            "chrome" => Some(Mode::Chrome),
            "code-mode" => Some(Mode::Code),
            _ => None,
        }
    }
    fn args(self) -> &'static [&'static str] {
        match self {
            Mode::Chrome | Mode::ChromeCode => &["--chrome"],
            Mode::Normal | Mode::Code => &[],
        }
    }
    fn env(self) -> Option<(&'static str, &'static str)> {
        match self {
            Mode::Code | Mode::ChromeCode => Some(CODE_MODE_ENV),
            Mode::Normal | Mode::Chrome => None,
        }
    }
    fn suffix(self) -> &'static str {
        match self {
            Mode::Normal => "",
            Mode::Chrome => " (Chrome)",
            Mode::Code => " (code mode)",
            Mode::ChromeCode => " (code mode + Chrome)",
        }
    }
}

/// Identificador de uma conversa (UUID). Só hexadecimal e hífens: vai para a linha do `cmd`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SessionId(String);

impl SessionId {
    pub fn parse(id: &str) -> Option<Self> {
        let valid = id.len() == 36
            && id.bytes().enumerate().all(|(i, b)| if matches!(i, 8 | 13 | 18 | 23) { b == b'-' } else { b.is_ascii_hexdigit() });
        valid.then(|| SessionId(id.to_string()))
    }
}

/// O que roda no terminal: a CLI, o modo escolhido e a conversa a continuar.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Launch {
    cli: Cli,
    mode: Mode,
    resume: Option<SessionId>,
}

impl Launch {
    fn new(cli: Cli, mode: Mode) -> Self {
        Launch { cli, mode, resume: None }
    }
    /// programa + argumentos, ex.: ["claude", "--chrome"]
    fn argv(&self) -> Vec<&str> {
        let resume = self.resume.iter().flat_map(|SessionId(id)| {
            [if self.cli == Cli::Claude { "--resume" } else { "resume" }, id.as_str()]
        });
        std::iter::once(self.cli.bin()).chain(resume).chain(self.mode.args().iter().copied()).collect()
    }
    /// o que sugerir para o usuário digitar quando o terminal não abre
    fn manual_line(&self) -> String {
        match self.mode.env() {
            Some((k, v)) if cfg!(windows) => format!("set {k}={v}&& {}", self.argv().join(" ")),
            _ => self.shell_line(),
        }
    }
    /// linha para um shell POSIX, com a variável de ambiente na frente quando houver
    fn shell_line(&self) -> String {
        let env = self.mode.env().map(|(k, v)| format!("{k}={v} ")).unwrap_or_default();
        format!("{env}{}", self.argv().join(" "))
    }
}

/// Valida o caminho e o modo recebidos do painel e abre a CLI do provedor ativo nessa pasta.
pub fn open_project(app: &AppHandle, path: &str, mode: &str, profile: usize) -> Result<(), String> {
    let Some(mode) = Mode::parse(mode) else {
        return Err(format!("Modo de abertura desconhecido: {mode}"));
    };
    let st = app.state::<AppState>();
    let cli = Cli::from_provider(&st.settings.lock().unwrap().provider);
    if cli == Cli::Codex && mode != Mode::Normal {
        return Err("As opções com Chrome e code mode são só do Claude Code.".into());
    }
    let cli = match (cli, profile) {
        (cli, 0) => cli,
        (Cli::Codex, 1..=3) => Cli::CodexProfile(profile),
        _ => return Err("Perfil do Codex inválido.".into()),
    };
    let launch = Launch::new(cli, mode);
    let name = {
        let snap = st.snapshot.lock().unwrap();
        let src = match cli {
            Cli::Claude => Some(&*snap),
            Cli::Codex => snap.codex.as_deref(),
            Cli::CodexProfile(n) => snap.codex.as_ref().and_then(|s| s.codex_profiles.get(n - 1)),
        };
        src.and_then(|s| s.local.as_ref())
            .and_then(|l| l.projects.iter().find(|p| p.path.as_deref() == Some(path)))
            .map(|p| p.name.clone())
    };
    let Some(name) = name else {
        return Err("Esse projeto não está mais na lista de projetos recentes.".into());
    };
    let dir = Path::new(path);
    if !dir.is_dir() {
        return Err(format!("A pasta do projeto não existe mais: {path}"));
    }
    focus::stay_on_monitor(app, || run_in_terminal(dir, &launch, &name), |r| usize::from(r.is_ok()))?;
    // aberto o terminal, o painel sai da frente, a não ser que esteja fixado
    if !st.pinned.load(Ordering::Relaxed) {
        windows::hide_panel(app);
    }
    Ok(())
}

/// Um terminal a reabrir: pasta, CLI, modo e conversa.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Reopen {
    pub dir: PathBuf,
    pub launch: Launch,
}

impl Reopen {
    pub fn new(cli: Cli, mode: Mode, dir: &Path, session: Option<SessionId>) -> Self {
        Reopen { dir: dir.to_path_buf(), launch: Launch { cli, mode, resume: session } }
    }
}

/// Reabre um terminal que estava aberto antes de o computador desligar, na mesma pasta e conversa.
pub fn reopen(Reopen { dir, launch }: &Reopen) -> Result<(), String> {
    check_dir(dir)?;
    run_in_terminal(dir, launch, &folder_name(dir))
}

/// Abre a CLI num terminal sem janela, mantido por um host que espera alguém para mostrá-lo. Devolve
/// o processo do host.
#[cfg(windows)]
pub fn open_hosted(Reopen { dir, launch }: &Reopen) -> Result<u32, String> {
    use terminal_host::{launch::start_host, locate::real_program, protocol::SESSION_VAR};
    let (own, path) = intercept::host_exe()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
        .zip(intercept::path_for_terminals())
        .ok_or("Os comandos claude e codex do app não estão instalados.")?;
    let bin = launch.cli.bin();
    let program = real_program(bin, &path, &own).ok_or_else(|| format!("O comando {bin} não foi encontrado."))?;
    let args: Vec<std::ffi::OsString> = launch.argv().into_iter().skip(1).map(Into::into).collect();
    let configure = |cmd: &mut std::process::Command| {
        cmd.current_dir(dir).env("PATH", &path).env_remove(SESSION_VAR);
        cmd.envs(launch.mode.env());
    };
    start_host(&own, &program, &args, configure).map(|child| child.id()).map_err(|e| {
        diag_log(&format!("falha ao abrir o terminal no app em {}: {e}", dir.display()));
        format!("Não foi possível abrir o terminal no app: {e}. Abra um terminal na pasta e rode `{}`.", launch.manual_line())
    })
}

#[cfg(not(windows))]
pub fn open_hosted(_reopen: &Reopen) -> Result<u32, String> {
    Err("Só funciona no Windows.".into())
}

/// Janela para um terminal que só existe no app. Fechá-la encerra a CLI.
#[cfg(windows)]
pub fn show_hosted(host: u32, name: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let exe = intercept::host_exe().ok_or("Os comandos claude e codex do app não estão instalados.")?;
    std::process::Command::new(crate::system_dir::cmd_path())
        .args(["/C", "start"])
        .raw_arg(format!("\"{}\"", safe_title(name)))
        .arg(exe)
        .args([terminal_host::protocol::ATTACH_FLAG, &host.to_string()])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
        .map_err(|e| {
            diag_log(&format!("janela do terminal {host}: {e}"));
            "Não foi possível abrir a janela deste terminal.".into()
        })
}

#[cfg(not(windows))]
pub fn show_hosted(_host: u32, _name: &str) -> Result<(), String> {
    Err("Só funciona no Windows.".into())
}

/// Abre, na pasta clicada, o destino escolhido no menu do botão direito.
pub fn open_dir(target: &str, dir: &Path) -> Result<(), String> {
    let Some(launch) = dir_launch(target) else {
        return Err(format!("Destino desconhecido: {target}"));
    };
    check_dir(dir)?;
    run_in_terminal(dir, &launch, &folder_name(dir))
}

fn check_dir(dir: &Path) -> Result<(), String> {
    // o `cmd` não entra em caminho de rede: abriria a CLI calado em C:\Windows. Antes de olhar a
    // pasta, para não esperar um servidor que não responde
    if cfg!(windows) && is_network_path(dir) {
        return Err(format!(
            "Não é possível abrir o terminal num caminho de rede: {}. Mapeie a pasta como unidade (ex.: Z:) e tente de novo.",
            dir.display()
        ));
    }
    if !dir.is_dir() {
        return Err(format!("A pasta não existe: {}", dir.display()));
    }
    Ok(())
}

/// Se `target` é um destino aceito pelo menu do botão direito.
pub fn is_target(target: &str) -> bool {
    dir_launch(target).is_some()
}

fn dir_launch(target: &str) -> Option<Launch> {
    let (cli, mode) = match target {
        "claude" => (Cli::Claude, Mode::Normal),
        "claude-code" => (Cli::Claude, Mode::Code),
        "claude-chrome" => (Cli::Claude, Mode::Chrome),
        "codex" => (Cli::Codex, Mode::Normal),
        "codex1" => (Cli::CodexProfile(1), Mode::Normal),
        "codex2" => (Cli::CodexProfile(2), Mode::Normal),
        "codex3" => (Cli::CodexProfile(3), Mode::Normal),
        _ => return None,
    };
    Some(Launch::new(cli, mode))
}

/// Se a pasta tem um arquivo que o `cmd` executaria no lugar da CLI (ou do `node`/`cmd` que ela usa).
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
fn shadows_cli(dir: &Path) -> bool {
    SHADOW_NAMES
        .iter()
        .any(|name| SHADOW_EXTENSIONS.iter().any(|ext| dir.join(format!("{name}.{ext}")).is_file()))
}

fn is_network_path(dir: &Path) -> bool {
    dir.to_string_lossy().starts_with(r"\\")
}

/// Último segmento da pasta; na raiz de uma unidade não há segmento e vai o próprio caminho.
fn folder_name(dir: &Path) -> String {
    dir.file_name()
        .map_or_else(|| dir.display().to_string(), |n| n.to_string_lossy().into_owned())
}

fn run_in_terminal(dir: &Path, launch: &Launch, name: &str) -> Result<(), String> {
    let path = dir.display();
    diag_log(&format!("abrindo `{}` no terminal em {path}", launch.shell_line()));
    spawn(dir, launch, &window_title(launch, name)).map_err(|e| {
        diag_log(&format!("falha ao abrir o terminal em {path}: {e}"));
        format!("Não foi possível abrir o terminal: {e}. Abra um terminal na pasta e rode `{}`.", launch.manual_line())
    })
}

/// "Claude Code (Chrome) - meu-projeto", só com caracteres que o `cmd` não interpreta (%, ^, &, …).
fn window_title(launch: &Launch, name: &str) -> String {
    let label = format!("{}{}", launch.cli.label(), launch.mode.suffix());
    let safe = safe_title(name);
    if safe.is_empty() { label } else { format!("{label} - {safe}") }
}

fn safe_title(name: &str) -> String {
    let safe: String = name.chars().filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.')).collect();
    safe.trim().to_string()
}

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(target_os = "windows")]
fn spawn(dir: &Path, launch: &Launch, title: &str) -> std::io::Result<()> {
    console_command(dir, launch, title).spawn().map(|_| ())
}

#[cfg(target_os = "windows")]
fn console_command(dir: &Path, launch: &Launch, title: &str) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    // mesmo caminho do "renovar login": `start` abre um console novo; `cmd /K` o mantém aberto
    // quando a CLI termina. A pasta vai por current_dir e a variável de ambiente por env (o
    // console novo herda as duas), sem passar por nenhuma linha de comando.
    // o `cmd` de fora e o de dentro vão pelo caminho completo do sistema
    let cmd_exe = crate::system_dir::cmd_path();
    let mut cmd = std::process::Command::new(&cmd_exe);
    cmd.current_dir(dir)
        .args(["/C", "start"])
        // aspas sempre: sem elas o `start` toma um título de uma palavra ("Codex") como o
        // programa. window_title não deixa passar aspas nem metacaracteres
        .raw_arg(format!("\"{title}\""))
        .arg(&cmd_exe)
        .arg("/K")
        .args(launch.argv())
        .creation_flags(CREATE_NO_WINDOW);
    // o `cmd` procura `cmd`/`claude`/`codex` primeiro na pasta aberta, que pode não ser confiável
    // (um `claude.bat` baixado junto seria executado). Só quando há esse risco: a variável passa
    // para a sessão inteira
    if shadows_cli(dir) {
        cmd.env("NoDefaultCurrentDirectoryInExePath", "1");
    }
    if let Some((k, v)) = launch.mode.env() {
        cmd.env(k, v);
    }
    // os comandos interceptados: o PATH do app pode ser de antes da instalação deles
    if let Some(path) = intercept::path_for_terminals() {
        cmd.env("PATH", path);
    }
    cmd.env_remove(terminal_host::protocol::SESSION_VAR);
    cmd
}

/// Console novo com o Claude Code, para ele renovar o login salvo.
#[cfg(target_os = "windows")]
pub fn renew_login_command() -> std::process::Command {
    use std::os::windows::process::CommandExt;
    let cmd_exe = crate::system_dir::cmd_path();
    let mut cmd = std::process::Command::new(&cmd_exe);
    // na pasta do usuário (e não na pasta de onde o app foi iniciado, ex.: System32 no autostart)
    if let Some(home) = dirs::home_dir() {
        cmd.current_dir(home);
    }
    cmd.args(["/C", "start", "Claude Code - renovar login"])
        .arg(&cmd_exe)
        .args(["/K", "claude"])
        .creation_flags(CREATE_NO_WINDOW);
    cmd
}

#[cfg(target_os = "macos")]
fn spawn(dir: &Path, launch: &Launch, _title: &str) -> std::io::Result<()> {
    // o shell do Terminal não herda o ambiente do app: a variável vai na própria linha
    let script = format!(
        "tell application \"Terminal\" to do script \"{}\"",
        applescript_escape(&format!("cd {} && {}", shell_quote(&dir.to_string_lossy()), launch.shell_line()))
    );
    std::process::Command::new("osascript")
        .args(["-e", &script, "-e", "tell application \"Terminal\" to activate"])
        .spawn()
        .map(|_| ())
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn spawn(dir: &Path, launch: &Launch, _title: &str) -> std::io::Result<()> {
    let mut cmd = std::process::Command::new("x-terminal-emulator");
    cmd.current_dir(dir).arg("-e").args(launch.argv());
    if let Some((k, v)) = launch.mode.env() {
        cmd.env(k, v);
    }
    cmd.spawn().map(|_| ())
}

/// Aspas simples de shell POSIX: `it's` → `'it'\''s'`.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Escapa um texto para dentro de uma string AppleScript entre aspas duplas.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn applescript_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_from_provider() {
        assert_eq!(Cli::from_provider("codex"), Cli::Codex);
        assert_eq!(Cli::from_provider("claude"), Cli::Claude);
        assert_eq!(Cli::from_provider("qualquer"), Cli::Claude);
    }

    fn claude(mode: Mode) -> Launch {
        Launch::new(Cli::Claude, mode)
    }
    fn codex() -> Launch {
        Launch::new(Cli::Codex, Mode::Normal)
    }

    #[test]
    fn mode_accepts_only_known_names() {
        assert_eq!(Mode::parse("normal"), Some(Mode::Normal));
        assert_eq!(Mode::parse("chrome"), Some(Mode::Chrome));
        assert_eq!(Mode::parse("code-mode"), Some(Mode::Code));
        assert_eq!(Mode::parse("--dangerously-skip-permissions"), None);
        assert_eq!(Mode::parse(""), None);
    }

    #[test]
    fn launch_builds_command_for_each_mode() {
        assert_eq!(claude(Mode::Normal).argv(), ["claude"]);
        assert_eq!(claude(Mode::Chrome).argv(), ["claude", "--chrome"]);
        assert_eq!(claude(Mode::Code).argv(), ["claude"]);
        assert_eq!(claude(Mode::Code).shell_line(), "CLAUDE_CODE_EXPERIMENTAL_CODE_MODE=1 claude");
        assert_eq!(claude(Mode::Chrome).shell_line(), "claude --chrome");
        assert_eq!(codex().shell_line(), "codex");
    }

    #[test]
    fn title_drops_cmd_metacharacters() {
        assert_eq!(window_title(&claude(Mode::Normal), "meu-projeto"), "Claude Code - meu-projeto");
        assert_eq!(window_title(&claude(Mode::Chrome), "app"), "Claude Code (Chrome) - app");
        assert_eq!(window_title(&codex(), "a&b %PATH% ^x"), "Codex - ab PATH x");
        assert_eq!(window_title(&claude(Mode::Normal), "&%"), "Claude Code");
    }

    #[test]
    fn chrome_code_mode_joins_flag_and_variable() {
        let launch = claude(Mode::ChromeCode);
        assert_eq!(launch.argv(), ["claude", "--chrome"]);
        assert_eq!(launch.shell_line(), "CLAUDE_CODE_EXPERIMENTAL_CODE_MODE=1 claude --chrome");
        assert_eq!(window_title(&launch, "app"), "Claude Code (code mode + Chrome) - app");
        assert_eq!(Mode::parse("chrome-code"), None);
    }

    #[test]
    fn resumes_the_same_conversation_in_each_cli() {
        const ID: &str = "0a1b2c3d-a980-49fc-8641-444455556667";
        let resume = SessionId::parse(ID);
        let launch = Launch { resume: resume.clone(), ..claude(Mode::from_flags(true, true)) };
        assert_eq!(launch.shell_line(), format!("CLAUDE_CODE_EXPERIMENTAL_CODE_MODE=1 claude --resume {ID} --chrome"));
        let launch = Launch { cli: Cli::CodexProfile(2), resume, ..codex() };
        assert_eq!(launch.argv(), ["codex2", "resume", ID]);
    }

    #[test]
    fn session_id_accepts_only_a_uuid() {
        for bad in ["", "0a1b2c3d", "0a1b2c3d-a980-49fc-8641-44445555666&", "0a1b2c3daa980a49fca8641a444455556667", "--dangerously-skip-permissions-aaaaaa"] {
            assert_eq!(SessionId::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn only_files_that_shadow_the_clis_count() {
        let dir = std::env::temp_dir().join(format!("ccu-sombra-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("cmd.exe")).unwrap();
        for harmless in ["claude.md", "codex.toml", "node.json", "meu-claude.exe"] {
            std::fs::write(dir.join(harmless), "").unwrap();
        }
        assert!(!shadows_cli(&dir), "pasta chamada cmd.exe e nomes parecidos não contam");
        for name in ["claude.bat", "codex.cmd", "codex1.exe", "codex2.com", "codex3.BAT", "node.exe", "claude.vbs", "node.js"] {
            std::fs::write(dir.join(name), "").unwrap();
            assert!(shadows_cli(&dir), "{name}");
            std::fs::remove_file(dir.join(name)).unwrap();
        }
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(!shadows_cli(&dir));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn network_folder_is_refused_before_looking_for_it() {
        let error = open_dir("claude", Path::new(r"\\servidor\pasta")).unwrap_err();
        assert!(error.contains("caminho de rede"), "{error}");
    }

    #[test]
    fn manual_instruction_uses_the_shell_of_the_system() {
        let line = claude(Mode::ChromeCode).manual_line();
        if cfg!(windows) {
            assert_eq!(line, "set CLAUDE_CODE_EXPERIMENTAL_CODE_MODE=1&& claude --chrome");
        } else {
            assert_eq!(line, "CLAUDE_CODE_EXPERIMENTAL_CODE_MODE=1 claude --chrome");
        }
        assert_eq!(claude(Mode::Normal).manual_line(), "claude");
    }

    #[test]
    fn context_menu_targets() {
        assert_eq!(dir_launch("claude"), Some(claude(Mode::Normal)));
        assert_eq!(dir_launch("claude-code"), Some(claude(Mode::Code)));
        assert_eq!(dir_launch("claude-chrome"), Some(claude(Mode::Chrome)));
        assert_eq!(dir_launch("codex"), Some(codex()));
        assert_eq!(dir_launch("codex2"), Some(Launch::new(Cli::CodexProfile(2), Mode::Normal)));
        assert_eq!(dir_launch("codex4"), None);
        assert_eq!(dir_launch("cmd"), None);
    }

    #[test]
    fn folder_name_falls_back_to_the_path_at_a_root() {
        let dir = Path::new("base").join("meu projeto");
        assert_eq!(folder_name(&dir), "meu projeto");
        assert_eq!(folder_name(Path::new("/")), "/");
    }

    #[test]
    fn open_dir_refuses_missing_folder_and_network_path() {
        let missing = std::env::temp_dir().join("ccu-pasta-que-nao-existe");
        assert!(open_dir("claude", &missing).unwrap_err().contains("não existe"));
        assert!(open_dir("bash", &std::env::temp_dir()).unwrap_err().contains("bash"));
        assert!(is_network_path(Path::new(r"\\servidor\pasta")));
        assert!(!is_network_path(Path::new(r"C:\dev\app")));
    }

    /// O título vai sempre entre aspas (senão o `start` toma "Codex" como o programa); o `cmd` só
    /// deixa de procurar na pasta aberta quando há nela algo que tomaria o lugar da CLI.
    #[cfg(target_os = "windows")]
    #[test]
    fn windows_command_quotes_the_title_and_guards_against_shadowing() {
        const GUARD: &str = "NoDefaultCurrentDirectoryInExePath";
        let launch = codex();
        let dir = std::env::temp_dir().join(format!("ccu-cmd-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cmd = console_command(&dir, &launch, "Codex");
        let args: Vec<_> = cmd.get_args().collect();
        let system_cmd = crate::system_dir::cmd_path();
        assert!(system_cmd.is_absolute() && system_cmd.is_file(), "{system_cmd:?}");
        assert_eq!(cmd.get_program(), system_cmd.as_os_str());
        // o `cmd` de dentro também vai pelo caminho completo: o `start` o procuraria na pasta aberta
        assert_eq!(args[..3], ["/C", "start", "\"Codex\""]);
        assert_eq!(args[3], system_cmd.as_os_str());
        assert_eq!(args[4..], ["/K", "codex"]);
        assert_eq!(cmd.get_current_dir(), Some(dir.as_path()));
        assert!(!cmd.get_envs().any(|(k, _)| k == GUARD), "sem sombra, a sessão fica como está");
        std::fs::write(dir.join("claude.bat"), "").unwrap();
        let guarded = console_command(&dir, &launch, "Codex");
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(guarded.get_envs().any(|(k, v)| k == GUARD && v.is_some()));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn renew_login_uses_the_system_cmd_on_both_levels() {
        let system_cmd = crate::system_dir::cmd_path();
        let cmd = renew_login_command();
        let args: Vec<_> = cmd.get_args().collect();
        assert!(system_cmd.is_absolute());
        assert_eq!(cmd.get_program(), system_cmd.as_os_str());
        assert_eq!(args[..3], ["/C", "start", "Claude Code - renovar login"]);
        assert_eq!(args[3], system_cmd.as_os_str());
        assert_eq!(args[4..], ["/K", "claude"]);
    }

    #[test]
    fn quoting_for_macos_terminal() {
        assert_eq!(shell_quote("/Users/ana/it's"), r"'/Users/ana/it'\''s'");
        assert_eq!(applescript_escape(r#"cd 'a"b\c'"#), r#"cd 'a\"b\\c'"#);
    }
}
