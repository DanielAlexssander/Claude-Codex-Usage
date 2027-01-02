//! Reabre os terminais de IA que estavam abertos quando o computador desligou (queda de luz).
//!
//! A cada minuto o app anota em `<app_config_dir>/terminais.json` quais sessões do Claude
//! e do Codex estão abertas: pasta, conversa, conta e modo. Quando ele inicia num logon diferente do
//! anotado, o que estava aberto se perdeu: pergunta se deve reabrir (se a opção estiver ligada) ou
//! só oferece um botão. Nada do que está na tela dos terminais é guardado. O que estava aberto também
//! vira um conjunto salvo, que não some ao reabrir (ver `saves` e `actions`).

mod actions;
mod codex;
mod reopen;
mod saves;
mod store;

use crate::sessions::{self, Provider, TerminalSession};
use crate::state::AppState;
use crate::terminal::{Cli, Mode, Reopen, SessionId};
use crate::{diag_log, focus, recover_window, DEV_BUILD};
pub use actions::{emit_saved, ReopenedSet, SaveResult, SavedSet};
use codex::{Conversation, Rollouts};
use reopen::Recent;
use saves::{Shelf, DEV_SAVES_FILE, SAVES_FILE};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;
use std::time::Duration;
use store::{Saved, Store};
use sysinfo::System;
use tauri::{AppHandle, Emitter, Manager};

const FILE: &str = "terminais.json";
/// De quanto em quanto tempo as sessões abertas são anotadas.
const INTERVAL: Duration = Duration::from_secs(60);
/// Espera a área de trabalho assentar depois do logon.
const STARTUP_DELAY: Duration = Duration::from_secs(8);
/// Entre um terminal e o próximo: abrir todos juntos trava a máquina recém-ligada.
const STAGGER: Duration = Duration::from_millis(900);
/// Evento com a lista de terminais perdidos.
const EVENT: &str = "lost-terminals";

pub struct Recovery {
    path: PathBuf,
    store: Mutex<Store>,
    /// o computador desligou com terminais abertos e ainda não se decidiu nada sobre eles
    interrupted: bool,
    /// algo está fechando ou abrindo terminais (ver `actions::Operation`)
    operating: AtomicBool,
    shelf: Shelf,
    /// o que estava aberto antes do reinício, à espera de virar um salvo (ver `keep_automatic`)
    restart: Mutex<Option<actions::Restart>>,
    /// `false` na versão de desenvolvimento: não mexe na lista do app de verdade, e os salvos dela ficam à parte
    persist: bool,
    /// se a conversa do Claude ainda tem registro; trocado só nos testes
    transcripts: fn(&Saved) -> bool,
    /// o que o app abriu há pouco (ver `reopen`)
    recent: Mutex<Recent>,
}

/// Um terminal perdido, para a interface.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LostTerminal {
    provider: Provider,
    account: Option<String>,
    project: String,
    cwd: String,
    title: Option<String>,
    last_activity: Option<i64>,
}

impl From<&Saved> for LostTerminal {
    fn from(saved: &Saved) -> Self {
        let name = Path::new(&saved.cwd).file_name().map(|n| n.to_string_lossy().into_owned());
        LostTerminal {
            provider: saved.provider,
            account: (saved.profile > 0).then(|| format!("codex{}", saved.profile)),
            project: name.unwrap_or_else(|| saved.cwd.clone()),
            cwd: saved.cwd.clone(),
            title: saved.title.clone(),
            last_activity: saved.last_activity,
        }
    }
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

impl Recovery {
    pub fn new(config_dir: &Path) -> Self {
        Self::load(config_dir, !DEV_BUILD)
    }

    fn load(config_dir: &Path, persist: bool) -> Self {
        let path = config_dir.join(FILE);
        let shelf = Shelf::open(config_dir.join(if persist { SAVES_FILE } else { DEV_SAVES_FILE }));
        let (loaded, logon) = (Store::load(&path), logon_id());
        let restart = Mutex::new(actions::Restart::of(&loaded, &logon, &path));
        let (store, interrupted) = loaded.resume_in(&logon);
        let (store, operating) = (Mutex::new(store), AtomicBool::new(false));
        let (transcripts, recent) = (has_transcript as fn(&Saved) -> bool, Mutex::default());
        Recovery { path, store, interrupted, operating, shelf, restart, persist, transcripts, recent }
    }

    fn save(&self, store: &Store) {
        if !self.persist {
            return;
        }
        if let Err(e) = store.save(&self.path) {
            diag_log(&format!("lista de terminais abertos: {e}"));
        }
    }

    pub fn lost(&self) -> Vec<LostTerminal> {
        self.store.lock().unwrap().waiting().map(LostTerminal::from).collect()
    }

    /// Anota as sessões abertas; `true` se a lista de perdidos mudou.
    fn observe(&self, open: Vec<Saved>) -> bool {
        let mut store = self.store.lock().unwrap();
        let next = store.observe(open, now_ms());
        if next == *store {
            return false;
        }
        let lost_changed = next.waiting().ne(store.waiting());
        // só a hora da última atividade mudou: não vale uma gravação a cada volta
        if next.differs_from(&store) {
            self.save(&next);
        }
        *store = next;
        lost_changed
    }

    /// Esquece os terminais perdidos.
    pub fn discard(&self) {
        let mut store = self.store.lock().unwrap();
        *store = store.without_lost();
        self.save(&store);
    }

    /// O app está saindo a pedido do usuário: o que for anotado até aqui só é oferecido depois.
    pub fn mark_clean_exit(&self) {
        let mut store = self.store.lock().unwrap();
        *store = Store { clean_exit: true, ..store.clone() };
        self.save(&store);
    }
}

#[derive(Serialize, Default, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Reopened {
    opened: usize,
    failures: Vec<String>,
}

fn launch(saved: &Saved) -> Reopen {
    let cli = match (saved.provider, saved.profile) {
        (Provider::Claude, _) => Cli::Claude,
        (Provider::Codex, n @ 1..=3) => Cli::CodexProfile(n),
        (Provider::Codex, _) => Cli::Codex,
    };
    let session = saved.session.as_deref().and_then(SessionId::parse);
    // sessão em que nada foi pedido não tem conversa para continuar: `--resume` falharia
    let session = session.filter(|_| saved.provider == Provider::Codex || has_transcript(saved));
    Reopen::new(cli, Mode::from_flags(saved.chrome, saved.code_mode), Path::new(&saved.cwd), session)
}

/// Como abrir de novo a conversa de uma sessão que está aberta agora.
pub fn launch_of(session: TerminalSession) -> Result<Reopen, String> {
    let saved = saved_sessions(vec![session], &mut Rollouts::default()).pop();
    let saved = saved.ok_or("O app não sabe abrir essa conta do Codex.")?;
    // sem saber qual é a conversa, encerrar a CLI a deixaria para trás
    if saved.session.is_none() && saved.provider == Provider::Codex {
        return Err("Não foi possível identificar a conversa deste terminal. Se ela ainda está vazia, feche-o e abra de novo.".into());
    }
    Ok(launch(&saved))
}

/// Se a conversa do Claude tem registro. Sem conseguir procurar, não se afirma que ela sumiu.
fn has_transcript(saved: &Saved) -> bool {
    transcript_in(&crate::credentials::claude_config_dirs(), saved).unwrap_or_else(|e| {
        diag_log(&format!("registros do Claude: {e}"));
        true
    })
}

/// Procura `<config>/projects/<pasta>/<conversa>.jsonl`.
fn transcript_in(config_dirs: &[PathBuf], saved: &Saved) -> std::io::Result<bool> {
    let Some(id) = &saved.session else { return Ok(false) };
    let file = format!("{id}.jsonl");
    let mut failure = None;
    for dir in config_dirs {
        match in_projects(&dir.join("projects"), &file) {
            Ok(true) => return Ok(true),
            Ok(false) => {}
            Err(e) => failure = Some(e),
        }
    }
    failure.map_or(Ok(false), Err)
}

fn in_projects(projects: &Path, file: &str) -> std::io::Result<bool> {
    let entries = match std::fs::read_dir(projects) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        entries => entries?,
    };
    for project in entries {
        let project = project?.path();
        if !project.is_file() && project.join(file).try_exists()? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// O que se guarda de um terminal quando o usuário manda salvar.
#[derive(Debug)]
enum Noted {
    /// se sabe qual é a conversa: pode ser fechado
    Sure(Saved),
    /// entra no salvo, mas não é fechado, e por quê: a conversa dele pode ser outra, ou nem existir
    Doubtful(Saved, String),
    /// o app não saberia abri-lo de novo, e por quê
    Refused(String),
}

/// A sessão no formato guardado, ou o motivo de não dar para guardar.
fn note(session: &TerminalSession, conversation: Option<&Conversation>) -> Result<Saved, String> {
    let profile = match session.account.as_deref() {
        None | Some("codex") => Some(0),
        Some(account) => account.strip_prefix("codex").and_then(|n| n.parse().ok()).filter(|n| (1..=3).contains(n)),
    };
    let resume = &session.resume;
    Ok(Saved {
        provider: session.provider,
        profile: profile.ok_or("conta do Codex que o app não abre")?,
        session: conversation.map(|c| c.id.clone()).or_else(|| resume.session_id.clone()),
        chrome: resume.chrome,
        code_mode: resume.code_mode,
        title: session.title.clone(),
        last_activity: conversation.map(|c| c.modified).or(resume.last_activity).or(session.started_at),
        cwd: session.cwd.clone(),
        reopened_at: None,
    })
}

/// As sessões abertas no formato guardado, para anotar de minuto em minuto.
fn saved_sessions(sessions: Vec<TerminalSession>, rollouts: &mut Rollouts) -> Vec<Saved> {
    let codex = rollouts.conversations(&sessions);
    // o que ainda não começou não tem conversa para retomar
    sessions.iter().filter(|s| !s.starting).filter_map(|s| note(s, codex.get(&s.pid)).ok()).collect()
}

/// Para salvar a pedido do usuário: cada sessão com o que se guarda dela. Todas as que o app sabe abrir
/// entram, com a conversa mais provável. Sem saber ao certo qual é, o terminal não é fechado: ela se perderia.
fn describe(sessions: Vec<TerminalSession>, rollouts: &mut Rollouts) -> Vec<(TerminalSession, Noted)> {
    let (certain, likely) = (rollouts.certain_conversations(&sessions), rollouts.conversations(&sessions));
    let noted = |s: &TerminalSession| match note(s, certain.get(&s.pid).or_else(|| likely.get(&s.pid))) {
        Err(reason) => Noted::Refused(reason),
        Ok(saved) if s.starting => Noted::Doubtful(saved, "ainda não começou".into()),
        // no Codex, o `resume <id>` sozinho não basta: outra conversa pode ter começado no mesmo terminal
        Ok(saved) if saved.session.is_none() || (s.provider == Provider::Codex && !certain.contains_key(&s.pid)) => {
            Noted::Doubtful(saved, "a conversa ainda não foi identificada".into())
        }
        Ok(saved) => Noted::Sure(saved),
    };
    sessions.into_iter().map(|s| (noted(&s), s)).map(|(noted, s)| (s, noted)).collect()
}

/// O que já está aberto, para não abrir em dobro: conta também quem ainda pergunta algo antes de começar.
fn open_now(sessions: Vec<TerminalSession>, rollouts: &mut Rollouts) -> Vec<Saved> {
    let started = |s: TerminalSession| TerminalSession { starting: false, ..s };
    saved_sessions(sessions.into_iter().map(started).collect(), rollouts)
}

pub fn emit(app: &AppHandle) {
    let _ = app.emit(EVENT, app.state::<Recovery>().lost());
}

/// Anota as sessões enquanto o app vive e, logo no início, pergunta sobre o que a queda de luz fechou.
pub fn start(app: AppHandle) {
    // só aqui o app começou de fato; antes da primeira anotação e de a interface pedir a lista
    if app.state::<Recovery>().keep_automatic() {
        emit_saved(&app);
    }
    std::thread::spawn(move || {
        let recovery = app.state::<Recovery>();
        let (mut system, mut rollouts) = (System::new(), Rollouts::default());
        let mut tick = || {
            let sessions = sessions::open_sessions(&mut system);
            // de novo, se a gravação do salvo automático tiver falhado
            let kept = recovery.keep_automatic();
            if recovery.follow(&sessions) || kept {
                emit_saved(&app);
            }
            if recovery.observe(saved_sessions(sessions, &mut rollouts)) {
                emit(&app);
            }
        };
        // o que já está aberto (o app só foi reiniciado) sai da lista antes de reabrir
        tick();
        if recovery.interrupted && !DEV_BUILD && app.state::<AppState>().settings.lock().unwrap().restore_terminals {
            std::thread::sleep(STARTUP_DELAY);
            tick();
            if !recovery.lost().is_empty() {
                recover_window::open(&app);
            }
        }
        loop {
            std::thread::sleep(INTERVAL);
            tick();
        }
    });
}

/// Reabre os perdidos, minimizados, e avisa a interface. `in_monitor`: o pedido veio da janela "Agentes",
/// que continua na frente.
pub fn reopen_and_report(app: &AppHandle, in_monitor: bool) -> Reopened {
    let reopen = || app.state::<Recovery>().reopen_all();
    let opened = |result: &Reopened| result.opened;
    let result =
        if in_monitor { focus::stay_on_monitor(app, reopen, opened) } else { focus::keep_minimized(reopen, opened) };
    if result.opened > 0 || !result.failures.is_empty() {
        diag_log(&format!("terminais reabertos: {} ({} falharam)", result.opened, result.failures.len()));
    }
    emit(app);
    result
}

/// Identifica o logon atual: muda ao ligar o computador e ao entrar de novo na conta, os dois casos
/// em que os terminais se perdem. Hibernar e suspender mantêm o mesmo.
#[cfg(target_os = "windows")]
fn logon_id() -> String {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{GetTokenInformation, TokenStatistics, TOKEN_QUERY, TOKEN_STATISTICS};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: estrutura só de números; zero é um valor válido
    let mut stats: TOKEN_STATISTICS = unsafe { std::mem::zeroed() };
    let mut size = std::mem::size_of::<TOKEN_STATISTICS>() as u32;
    // SAFETY: destinos válidos, com o tamanho informado; o handle é fechado uma vez
    let ok = unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return boot_id();
        }
        let ok = GetTokenInformation(token, TokenStatistics, (&raw mut stats).cast(), size, &mut size);
        CloseHandle(token);
        ok
    };
    if ok == 0 {
        return boot_id();
    }
    // o identificador do logon recomeça a cada boot e poderia se repetir: o contador de boots desfaz o empate
    let boot = boot_count().unwrap_or(0);
    format!("logon-{boot}-{:x}-{:x}", stats.AuthenticationId.HighPart, stats.AuthenticationId.LowPart)
}

/// Quantas vezes o Windows já foi iniciado neste computador.
#[cfg(target_os = "windows")]
fn boot_count() -> Option<u32> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD};
    const KEY: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management\PrefetchParameters";
    let wide = |text: &str| text.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (key, name) = (wide(KEY), wide("BootId"));
    let (mut value, mut size) = (0u32, 4u32);
    // SAFETY: textos terminados em zero e destino de 4 bytes, com o tamanho informado.
    let code = unsafe {
        let data = (&raw mut value).cast();
        RegGetValueW(HKEY_LOCAL_MACHINE, key.as_ptr(), name.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), data, &mut size)
    };
    (code == 0).then_some(value)
}

#[cfg(not(target_os = "windows"))]
fn logon_id() -> String {
    boot_id()
}

fn boot_id() -> String {
    format!("boot-{}", System::boot_time())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logon_is_stable_within_the_session() {
        assert_eq!(logon_id(), logon_id());
        #[cfg(windows)]
        assert!(boot_count().is_some_and(|n| n > 0));
        assert!(cfg!(not(windows)) || logon_id().starts_with("logon-"), "{}", logon_id());
    }

    fn session(provider: Provider, account: Option<&str>) -> TerminalSession {
        TerminalSession {
            pid: 1,
            provider,
            account: account.map(Into::into),
            project: "app".into(),
            cwd: "/dev/app".into(),
            root: "/dev/app".into(),
            title: Some("assunto".into()),
            state: sessions::TerminalState::Idle,
            state_since: None,
            answered_at: None,
            resets_at: None,
            continues: false,
            starting: false,
            started_at: Some(5),
            activity: None,
            screen: None,
            host: None,
            has_window: true,
            resume: sessions::Resume { session_id: Some("id".into()), chrome: true, ..Default::default() },
        }
    }

    #[test]
    fn saves_what_is_needed_to_open_it_again() {
        let saved = |s| saved_sessions(vec![s], &mut Rollouts::default());
        let claude = &saved(session(Provider::Claude, None))[0];
        assert_eq!((claude.cwd.as_str(), claude.session.as_deref(), claude.chrome), ("/dev/app", Some("id"), true));
        assert_eq!(claude.last_activity, Some(5));
        assert_eq!(saved(session(Provider::Codex, Some("codex2")))[0].profile, 2);
        assert!(saved(session(Provider::Codex, Some("conta-extra"))).is_empty(), "o app não sabe abrir essa conta");
    }

    #[test]
    fn a_codex_whose_conversation_is_unknown_is_not_closed() {
        let unknown = TerminalSession { resume: Default::default(), ..session(Provider::Codex, None) };
        assert!(launch_of(unknown).is_err());
        assert!(launch_of(session(Provider::Codex, Some("codex1"))).is_ok());
    }

    #[test]
    fn power_loss_and_return_offer_the_same_terminals() {
        let dir = std::env::temp_dir().join(format!("ccu-recuperar-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let open = saved_sessions(vec![session(Provider::Claude, None)], &mut Rollouts::default());
        Store { logon: "outro logon".into(), open, ..Store::default() }.save(&dir.join(FILE)).unwrap();

        let recovery = Recovery::new(&dir);
        std::fs::remove_dir_all(&dir).unwrap();

        assert!(recovery.interrupted);
        let lost = recovery.lost();
        assert_eq!((lost.len(), lost[0].project.as_str(), lost[0].title.as_deref()), (1, "app", Some("assunto")));
        recovery.discard();
        assert!(recovery.lost().is_empty());
    }
}
