//! Aviso de versão nova e atualização do app a partir das releases do GitHub.
//!
//!  * consulta ao abrir e a cada 6 h (desligável); o painel, a janela Terminais e a bandeja avisam;
//!  * no Windows, baixa, confere, troca o `.exe` e reabre: pelo botão ou, se o usuário ligou
//!    "Atualizar sozinho", quando nenhuma janela do app está em uso;
//!  * no macOS só avisa e abre a página da versão.

mod handoff;
mod install;
mod release;

use crate::recovery::Recovery;
use crate::state::AppState;
use crate::{diag_log, monitor, recover_window, tray, windows, DEV_BUILD};
use release::{CheckError, Release};
use semver::Version;
use serde::Serialize;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_opener::OpenerExt;

const EVENT: &str = "update";
/// Deixa o início do computador (e a rede) assentar antes da primeira consulta.
const FIRST_CHECK: Duration = Duration::from_secs(20);
const CHECK_EVERY: Duration = Duration::from_secs(6 * 3600);
const CHECK_RETRY: Duration = Duration::from_secs(30 * 60);
/// De quanto em quanto tempo a atualização automática vê se já pode trocar.
const TICK: Duration = Duration::from_secs(60);
/// Quanto a troca espera o login ser renovado ou um "salvar e fechar" terminar.
const BUSY_WAIT_SECS: u32 = 90;
/// Chave em `AppState::notified`: a última versão que já teve notificação.
const NOTIFIED: &str = "update";

static UPDATED: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
struct Inner {
    found: Option<Release>,
    /// versão já baixada e testada, esperando a hora de trocar
    staged: Option<Version>,
    /// a tentativa automática desta versão falhou: só de novo na próxima consulta
    failed: Option<Version>,
    checking: bool,
    installing: bool,
    error: Option<String>,
    checked_at: Option<i64>,
    /// o que abrir quando o app terminar de sair
    relaunch: Option<PathBuf>,
}

/// O que a interface mostra.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UpdateView {
    /// versão nova; `None` = esta é a mais recente (ou ainda não se sabe, sem `checked_at`)
    version: Option<String>,
    can_install: bool,
    checking: bool,
    installing: bool,
    error: Option<String>,
    checked_at: Option<i64>,
}

#[derive(Default)]
pub struct Updates {
    inner: Mutex<Inner>,
    wake: tokio::sync::Notify,
}

/// O motivo da falha, para quem clicou em "Procurar agora".
fn explain(error: &CheckError) -> String {
    match error {
        CheckError::Network(_) => "Não foi possível consultar o GitHub. Confira a internet.".into(),
        CheckError::Limited { until } => {
            let when = until
                .and_then(|s| chrono::DateTime::from_timestamp(s, 0))
                // arredonda para cima: no minuto mostrado o limite já zerou
                .map(|t| (t + chrono::Duration::seconds(59)).with_timezone(&chrono::Local).format("às %H:%M").to_string())
                .unwrap_or_else(|| "daqui a uma hora".into());
            format!("O GitHub limitou as consultas da sua rede. Não é a sua internet: tente de novo {when}.")
        }
        CheckError::Answer(_) => "O GitHub não respondeu como esperado. Tente de novo mais tarde.".into(),
    }
}

/// Só no Windows, e nunca no executável de desenvolvimento.
fn can_install() -> bool {
    cfg!(windows) && !DEV_BUILD
}

impl Updates {
    fn view(&self) -> UpdateView {
        let inner = self.inner.lock().unwrap();
        UpdateView {
            version: inner.found.as_ref().map(|r| r.version.to_string()),
            can_install: can_install(),
            checking: inner.checking,
            installing: inner.installing,
            error: inner.error.clone(),
            checked_at: inner.checked_at,
        }
    }

    /// `false` se já há uma consulta ou instalação em andamento.
    fn begin_check(&self) -> bool {
        let mut inner = self.inner.lock().unwrap();
        if inner.checking || inner.installing {
            return false;
        }
        inner.checking = true;
        true
    }

    /// Guarda a resposta. Uma falha não apaga a versão já encontrada, e só aparece na tela se o
    /// usuário pediu a consulta. Devolve se há versão nova.
    fn finish_check(&self, result: Result<Release, CheckError>, current: &Version, asked: bool, now_ms: i64) -> bool {
        let mut inner = self.inner.lock().unwrap();
        inner.checking = false;
        match result {
            Ok(release) => {
                inner.error = None;
                inner.failed = None;
                inner.checked_at = Some(now_ms);
                inner.found = release.is_update_for(current).then_some(release);
            }
            Err(e) if asked => inner.error = Some(explain(&e)),
            Err(_) => {}
        }
        inner.found.is_some()
    }

    fn begin_install(&self) -> Result<Release, String> {
        let mut inner = self.inner.lock().unwrap();
        if inner.installing {
            return Err("A atualização já está em andamento.".into());
        }
        let release = inner.found.clone().ok_or("Não há versão nova para instalar.")?;
        inner.installing = true;
        inner.error = None;
        Ok(release)
    }

    fn fail_install(&self, version: &Version) {
        let mut inner = self.inner.lock().unwrap();
        inner.installing = false;
        inner.staged = None;
        inner.failed = Some(version.clone());
        inner.error = Some(format!("Não foi possível instalar a v{version}. Você continua na versão atual."));
    }

    /// Versão que a atualização automática ainda pode instalar, e se ela já está baixada.
    fn automatic(&self) -> Option<bool> {
        let inner = self.inner.lock().unwrap();
        let version = &inner.found.as_ref()?.version;
        let blocked = inner.installing || inner.failed.as_ref() == Some(version);
        (!blocked).then(|| inner.staged.as_ref() == Some(version))
    }

    fn is_staged(&self, version: &Version) -> bool {
        self.inner.lock().unwrap().staged.as_ref() == Some(version)
    }

    /// As configurações mudaram: decide de novo já.
    pub fn wake(&self) {
        self.wake.notify_one();
    }

    /// Versão nova, para a dica da bandeja.
    pub fn version(&self) -> Option<String> {
        self.view().version
    }

    /// Chamado quando o app terminou de sair: abre a versão nova, se foi uma atualização.
    pub fn relaunch_if_updated(&self) {
        if let Some(exe) = self.inner.lock().unwrap().relaunch.take() {
            handoff::relaunch(&exe);
        }
    }
}

/// Primeira coisa ao abrir: se este processo é a versão nova, espera a antiga sair.
pub fn wait_for_previous(args: &[OsString]) {
    if let Some(pid) = handoff::previous(args) {
        handoff::wait_for(pid);
        UPDATED.store(true, Ordering::Relaxed);
    }
}

pub fn start(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        welcome(&app).await;
        tokio::time::sleep(FIRST_CHECK).await;
        let updates = app.state::<Updates>();
        let mut next = Instant::now();
        loop {
            let (enabled, automatic) = {
                let settings = app.state::<AppState>().settings.lock().unwrap().clone();
                (settings.update_check, settings.auto_update)
            };
            if enabled && Instant::now() >= next {
                let ok = check(&app, false).await;
                next = Instant::now() + if ok { CHECK_EVERY } else { CHECK_RETRY };
            }
            if automatic && can_install() {
                install_when_idle(&app).await;
            }
            tokio::select! {
                _ = tokio::time::sleep(TICK) => {},
                _ = updates.wake.notified() => {},
            }
        }
    });
}

/// Limpa os arquivos da atualização anterior e, se ela acabou de acontecer, conta ao usuário.
async fn welcome(app: &AppHandle) {
    if !can_install() {
        return;
    }
    let cleaned = crate::blocking(|| std::env::current_exe().map(|exe| install::clean(&exe))).await;
    if let Ok(Err(e)) = cleaned {
        diag_log(&format!("atualização: {e}"));
    }
    if UPDATED.load(Ordering::Relaxed) {
        install::refresh_icons();
        diag_log(&format!("atualizado para a v{}", release::current()));
        notify(app, "Claude + Codex Usage atualizado", &format!("Agora você está na versão {}.", release::current()));
    }
}

fn notify(app: &AppHandle, title: &str, body: &str) {
    if let Err(e) = app.notification().builder().title(title).body(body).show() {
        diag_log(&format!("atualização: notificação: {e}"));
    }
}

fn emit(app: &AppHandle) {
    let _ = app.emit(EVENT, app.state::<Updates>().view());
    tray::update(app);
}

/// Consulta o GitHub; `false` se não deu para saber.
async fn check(app: &AppHandle, asked: bool) -> bool {
    let updates = app.state::<Updates>();
    if !updates.begin_check() {
        return true;
    }
    emit(app);
    let result = match release::client() {
        Ok(client) => release::latest(&client).await,
        Err(e) => Err(CheckError::Answer(e)),
    };
    let ok = result.as_ref().inspect_err(|e| diag_log(&format!("versão nova: consulta falhou: {e}"))).is_ok();
    let found = updates.finish_check(result, &release::current(), asked, chrono::Utc::now().timestamp_millis());
    emit(app);
    if ok && found && !asked {
        announce(app);
    }
    ok
}

/// Notificação do sistema, uma vez por versão.
fn announce(app: &AppHandle) {
    let Some(version) = app.state::<Updates>().version() else { return };
    let st = app.state::<AppState>();
    let entry = (1, version.clone());
    if st.notified.lock().unwrap().insert(NOTIFIED.into(), entry.clone()) == Some(entry) {
        return;
    }
    st.save_cache();
    diag_log(&format!("versão nova: v{version}"));
    let automatic = can_install() && st.settings.lock().unwrap().auto_update;
    let body = if !automatic {
        "Abra o painel para atualizar."
    } else if idle(app) {
        return; // vai ser instalada agora: o aviso é o de "atualizado"
    } else {
        "Ela será instalada quando você fechar o painel e a janela Terminais."
    };
    notify(app, &format!("Claude + Codex Usage: versão {version} disponível"), body);
}

/// Nenhuma janela em uso e nada pela metade: dá para fechar e abrir sem o usuário perder nada.
fn idle(app: &AppHandle) -> bool {
    let panel_open = app.get_webview_window(windows::PANEL).is_some_and(|w| w.is_visible().unwrap_or(true));
    let open = |label| app.get_webview_window(label).is_some();
    !panel_open && !open(monitor::MONITOR) && !open(recover_window::RECOVER) && !busy(app)
}

/// Sair agora cortaria a renovação do login ou um "salvar e fechar" no meio.
fn busy(app: &AppHandle) -> bool {
    app.state::<AppState>().snapshot.lock().unwrap().renewing || app.state::<Recovery>().is_operating()
}

/// Atualização automática: baixa assim que aparece e troca quando ninguém está usando o app.
async fn install_when_idle(app: &AppHandle) {
    let updates = app.state::<Updates>();
    let Some(staged) = updates.automatic() else { return };
    if staged && !idle(app) {
        return;
    }
    if let Err(e) = install(app, true).await {
        diag_log(&format!("atualização automática: {e}"));
    }
}

/// Baixa (se ainda não baixou), troca o executável e manda o app sair; a versão nova abre no fim.
/// `wait_idle`: se houver janela em uso, para depois de baixar.
async fn install(app: &AppHandle, wait_idle: bool) -> Result<(), String> {
    let updates = app.state::<Updates>();
    let release = updates.begin_install()?;
    emit(app);
    let result = install_steps(app, &release, wait_idle).await;
    match &result {
        Ok(true) => app.exit(0),
        Ok(false) => {
            updates.inner.lock().unwrap().installing = false;
            emit(app);
        }
        Err(e) => {
            diag_log(&format!("atualização para a v{}: {e}", release.version));
            updates.fail_install(&release.version);
            emit(app);
        }
    }
    result.map(|_| ())
}

async fn install_steps(app: &AppHandle, release: &Release, wait_idle: bool) -> Result<bool, String> {
    let updates = app.state::<Updates>();
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    if !updates.is_staged(&release.version) {
        let asset = release.asset.as_ref().ok_or("a versão ainda não tem o arquivo")?;
        let bytes = install::download(&release::client()?, asset).await?;
        let (target, version) = (exe.clone(), release.version.clone());
        crate::blocking(move || install::stage(&target, &bytes, |new| install::probe(new, &version))).await??;
        updates.inner.lock().unwrap().staged = Some(release.version.clone());
        diag_log(&format!("atualização: v{} baixada e conferida", release.version));
    }
    if wait_idle && !idle(app) {
        return Ok(false);
    }
    for _ in 0..BUSY_WAIT_SECS {
        if !busy(app) {
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    let target = exe.clone();
    crate::blocking(move || install::swap(&target)).await??;
    updates.inner.lock().unwrap().relaunch = Some(exe);
    Ok(true)
}

// ---------------- comandos chamados pelo front-end ----------------

#[tauri::command]
pub fn get_update(updates: tauri::State<'_, Updates>) -> UpdateView {
    updates.view()
}

#[tauri::command]
pub async fn check_update(app: AppHandle) -> UpdateView {
    check(&app, true).await;
    app.state::<Updates>().view()
}

/// Em caso de falha o motivo vai no estado (`error`), que as janelas já mostram.
#[tauri::command]
pub async fn install_update(app: AppHandle) -> Result<(), String> {
    if !can_install() {
        return Err("Neste sistema a atualização é feita pela página da versão.".into());
    }
    install(&app, false).await
}

#[tauri::command]
pub fn open_update_page(app: AppHandle) -> Result<(), String> {
    let updates = app.state::<Updates>();
    let version = updates.inner.lock().unwrap().found.as_ref().map_or_else(release::current, |r| r.version.clone());
    app.opener().open_url(release::page_url(&version), None::<&str>).map_err(|e| {
        diag_log(&format!("página da versão: {e}"));
        "Não foi possível abrir o navegador.".into()
    })
}

#[cfg(test)]
mod tests {
    use super::release::Asset;
    use super::*;

    fn release(version: &str) -> Release {
        let asset = Asset { url: "https://example.com/x.exe".into(), size: 1, sha256: None };
        Release { version: Version::parse(version).unwrap(), asset: Some(asset) }
    }
    const CURRENT: Version = Version::new(1, 8, 0);

    fn found(version: &str) -> Updates {
        let updates = Updates::default();
        assert!(updates.begin_check());
        assert!(updates.finish_check(Ok(release(version)), &CURRENT, false, 7));
        updates
    }

    #[test]
    fn shows_only_a_newer_version() {
        let view = found("1.9.0").view();
        assert_eq!((view.version.as_deref(), view.checked_at, view.checking), (Some("1.9.0"), Some(7), false));

        let same = Updates::default();
        assert!(!same.finish_check(Ok(release("1.8.0")), &CURRENT, false, 7));
        assert_eq!((same.view().version, same.view().checked_at), (None, Some(7)));
    }

    #[test]
    fn a_failed_check_keeps_what_was_found_and_only_complains_when_asked() {
        let updates = found("1.9.0");
        assert!(updates.finish_check(Err(CheckError::Network("sem rede".into())), &CURRENT, false, 9));
        assert_eq!((updates.view().error, updates.view().checked_at), (None, Some(7)));
        assert!(updates.finish_check(Err(CheckError::Network("sem rede".into())), &CURRENT, true, 9));
        assert!(updates.view().error.unwrap().contains("Confira a internet"));
        updates.finish_check(Ok(release("1.9.0")), &CURRENT, false, 10);
        assert_eq!(updates.view().error, None);
    }

    #[test]
    fn the_request_limit_is_not_blamed_on_the_internet() {
        let at = chrono::DateTime::from_timestamp(1_798_666_169, 0).unwrap();
        let minute = |t: chrono::DateTime<chrono::Utc>| t.with_timezone(&chrono::Local).format("às %H:%M").to_string();
        let text = explain(&CheckError::Limited { until: Some(at.timestamp()) });
        assert!(text.ends_with(&format!("tente de novo {}.", minute(at + chrono::Duration::seconds(59)))), "{text}");
        assert!(!text.contains("Confira a internet"));
        assert!(explain(&CheckError::Limited { until: None }).contains("daqui a uma hora"));
        assert!(!explain(&CheckError::Answer("HTTP 500".into())).contains("internet"));
    }

    #[test]
    fn a_withdrawn_version_stops_being_offered() {
        let updates = found("1.9.0");
        assert!(!updates.finish_check(Ok(release("1.8.0")), &CURRENT, false, 9));
        assert_eq!(updates.version(), None);
        assert!(updates.begin_install().is_err());
    }

    #[test]
    fn one_thing_at_a_time() {
        let updates = found("1.9.0");
        assert!(updates.begin_check());
        assert!(!updates.begin_check());
        updates.finish_check(Ok(release("1.9.0")), &CURRENT, false, 8);
        assert!(updates.begin_install().is_ok());
        assert!(updates.begin_install().is_err());
        assert!(!updates.begin_check(), "a consulta não mexe numa instalação em andamento");
        assert_eq!(updates.automatic(), None);
    }

    #[test]
    fn the_automatic_update_does_not_insist_after_a_failure() {
        let updates = found("1.9.0");
        assert_eq!(updates.automatic(), Some(false));
        updates.inner.lock().unwrap().staged = Some(Version::new(1, 9, 0));
        assert_eq!(updates.automatic(), Some(true));

        updates.begin_install().unwrap();
        updates.fail_install(&Version::new(1, 9, 0));
        assert_eq!(updates.automatic(), None);
        assert!(updates.view().error.unwrap().contains("1.9.0"));
        assert!(updates.begin_install().is_ok(), "pelo botão dá para tentar de novo");
        updates.fail_install(&Version::new(1, 9, 0));

        // a próxima consulta libera outra tentativa, e uma versão mais nova é baixada de novo
        updates.finish_check(Ok(release("1.9.1")), &CURRENT, false, 9);
        assert_eq!(updates.automatic(), Some(false));
    }

    #[test]
    fn nothing_found_nothing_to_install() {
        assert_eq!(Updates::default().automatic(), None);
        assert!(!can_install(), "o build de testes nunca se atualiza");
    }
}
