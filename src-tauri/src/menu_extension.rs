//! Extensão do Explorer do Windows 11 (primeiro nível do botão direito): instala e remove o pacote
//! "sparse", a DLL do menu e o certificado que assina o pacote. A extensão é a crate
//! `shell-ext`; o `build.rs` embute os arquivos gerados pelo `build-extensao.ps1`.
//!
//! Só roda quando o usuário liga a chave "Abrir com IA". O certificado vai só para "Pessoas
//! Confiáveis" (nunca para as raízes confiáveis), sem modo de desenvolvedor e sem pacote sem
//! assinatura. Os caminhos vão para o PowerShell por variável de ambiente.

// fora do Windows só as funções vazias são usadas
#![cfg_attr(not(target_os = "windows"), allow(dead_code))]

use crate::{binaries, packed};
use base64::Engine;
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, ExitStatus, Stdio};
use std::sync::Mutex;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[cfg_attr(not(target_os = "windows"), path = "menu_extension/system_other.rs")]
mod system;

const PACKAGE_NAME: &str = "ClaudeCodexUsage.Menu";
/// Igual ao `Publisher` do manifesto e ao assunto do certificado.
const PUBLISHER: &str = "CN=Claude Codex Usage";
/// Primeira versão do Windows 11: o primeiro nível do menu só existe a partir dela.
const MIN_BUILD: u32 = 22_000;

const APP_ID: &str = "com.claudeusage.widget";
const MSIX_FILE: &str = "menu.msix";
const DLL_FILE: &str = "claude_codex_menu.dll";
const HOST_FILE: &str = "menu-host.exe";
const CER_FILE: &str = "menu.cer";
const APP_FILE: &str = "app.txt";
/// Marca uma pasta que não pôde ser apagada (DLL em uso) para sair no próximo início.
const PENDING_FILE: &str = "remover.pendente";
/// Ícones que o manifesto cita; no pacote "sparse" também podem ser lidos da pasta externa.
const ASSETS: [(&str, &[u8]); 3] = [
    ("StoreLogo.png", include_bytes!("../shell-ext/assets/StoreLogo.png")),
    ("Square150x150Logo.png", include_bytes!("../shell-ext/assets/Square150x150Logo.png")),
    ("Square44x44Logo.png", include_bytes!("../shell-ext/assets/Square44x44Logo.png")),
];

const TIMEOUT: Duration = Duration::from_secs(60);
/// O passo que mostra o pedido de autorização do Windows espera o usuário.
const ELEVATED_TIMEOUT: Duration = Duration::from_secs(180);
/// "O certificado não é confiável" na implantação do pacote.
const TRUST_ERROR: &str = "0X800B0109";
const UAC_DECLINED: &str = "UAC_RECUSADO";
const TIMED_OUT: &str = "PowerShell: tempo esgotado";

/// "Pessoas Confiáveis", do usuário e do computador.
const TRUST_STORE: &str = "TrustedPeople";

const TRUST_STEP: &str = "Não foi possível confiar no certificado da extensão";
const ADD_STEP: &str = "Não foi possível instalar a extensão do menu";
const REMOVE_STEP: &str = "Não foi possível remover a extensão do menu";
const PENDING_REMOVAL_HINT: &str = "A remoção não terminou: tente de novo (Concluir remoção, ou desligando a chave).";
const MACHINE_CERT_STEP: &str = "O certificado da extensão continua em Pessoas Confiáveis do computador";

// scripts sem aspas duplas; o que varia chega por variável de ambiente
const TRUST_USER: &str = r"
$c = New-Object System.Security.Cryptography.X509Certificates.X509Certificate2 -ArgumentList $env:CCU_CER
$s = New-Object System.Security.Cryptography.X509Certificates.X509Store -ArgumentList 'TrustedPeople', 'CurrentUser'
$s.Open('ReadWrite'); $s.Add($c); $s.Close()";
const ADD_PACKAGE: &str = "Add-AppxPackage -Path $env:CCU_MSIX -ExternalLocation $env:CCU_DIR";
const REMOVE_PACKAGE: &str = "Get-AppxPackage -Name $env:CCU_PACKAGE | Remove-AppxPackage";
/// Tira o certificado do usuário e devolve a impressão digital se ele também está no do computador.
const REMOVE_USER_CERT: &str = r"
$t = (New-Object System.Security.Cryptography.X509Certificates.X509Certificate2 -ArgumentList $env:CCU_CER).Thumbprint
$s = New-Object System.Security.Cryptography.X509Certificates.X509Store -ArgumentList 'TrustedPeople', 'CurrentUser'
$s.Open('ReadWrite')
@($s.Certificates | Where-Object { $_.Thumbprint -eq $t }) | ForEach-Object { $s.Remove($_) }
$s.Close()
$m = New-Object System.Security.Cryptography.X509Certificates.X509Store -ArgumentList 'TrustedPeople', 'LocalMachine'
$m.Open('ReadOnly')
if (@($m.Certificates | Where-Object { $_.Thumbprint -eq $t }).Count) { $t }
$m.Close()";
/// Roda `CCU_ELEVATED` num PowerShell elevado: o Windows mostra o UAC.
const ELEVATE: &str = r"
try {
  $p = Start-Process -FilePath $env:CCU_POWERSHELL -Verb RunAs -WindowStyle Hidden -PassThru -Wait -ArgumentList '-NoProfile', '-NonInteractive', '-EncodedCommand', $env:CCU_ELEVATED
} catch {
  [Console]::Error.WriteLine('UAC_RECUSADO ' + $_.Exception.Message)
  exit 1223
}
exit $p.ExitCode";

/// Os arquivos gerados pelo `build-extensao.ps1`.
#[derive(Clone, Copy)]
#[cfg_attr(not(menu_extension_embedded), allow(dead_code))]
struct Payload<'a> {
    msix: &'a [u8],
    dll: &'a [u8],
    host: &'a [u8],
    cer: &'a [u8],
}

impl<'a> Payload<'a> {
    fn files(&self) -> [(&'static str, &'a [u8]); 4] {
        [(MSIX_FILE, self.msix), (DLL_FILE, self.dll), (HOST_FILE, self.host), (CER_FILE, self.cer)]
    }
}

#[cfg(menu_extension_embedded)]
const PAYLOAD: Option<Payload<'static>> = Some(Payload {
    msix: include_bytes!("../shell-ext/dist/menu.msix"),
    dll: include_bytes!(concat!(env!("OUT_DIR"), "/claude_codex_menu.dll.br")),
    host: include_bytes!(concat!(env!("OUT_DIR"), "/menu-host.exe.br")),
    cer: include_bytes!("../shell-ext/dist/menu.cer"),
});
#[cfg(not(menu_extension_embedded))]
const PAYLOAD: Option<Payload<'static>> = None;

/// Os arquivos com a DLL e o executável, que vão comprimidos no app, abertos em `store`.
fn unpack<'a>(files: Payload<'a>, store: &'a mut [Vec<u8>; 2]) -> std::io::Result<Payload<'a>> {
    *store = [packed::unpack(files.dll)?, packed::unpack(files.host)?];
    Ok(Payload { dll: &store[0], host: &store[1], ..files })
}

/// O que a instalação usa da máquina: o PowerShell e o estado real. Os testes usam uma de mentira.
trait Host {
    fn run(&self, script: &str, env: &[(&str, OsString)], limit: Duration) -> Result<String, String>;
    fn package_installed(&self) -> bool;
    fn certificate_trusted(&self, cer: &[u8]) -> bool;
}

/// Mensagem para o usuário e o detalhe que vai para o `erro.log`.
#[derive(Debug)]
struct Failure {
    message: String,
    detail: String,
    /// o PowerShell passou do tempo: o que ele pediu ainda pode terminar sozinho
    timed_out: bool,
}

/// Ao usuário vão o passo e o código do Windows; o texto completo (com caminhos) fica no log.
fn failure(step: &str, detail: impl std::fmt::Display) -> Failure {
    let detail = detail.to_string();
    let timed_out = detail.contains(TIMED_OUT);
    let reason = if detail.contains(UAC_DECLINED) {
        ": a autorização do Windows foi negada ou não pôde ser pedida".to_string()
    } else if timed_out {
        ": o Windows demorou demais para responder".to_string()
    } else {
        hresult(&detail).map(|code| format!(" (erro {code} do Windows)")).unwrap_or_default()
    };
    Failure { message: format!("{step}{reason}."), detail: format!("{step}: {detail}"), timed_out }
}

/// Primeiro código `0x` de oito dígitos no texto do PowerShell.
fn hresult(text: &str) -> Option<&str> {
    text.match_indices("0x")
        .filter_map(|(at, _)| text.get(at..at + 10))
        .find(|code| code[2..].bytes().all(|b| b.is_ascii_hexdigit()))
}

fn run(host: &impl Host, script: &str, env: &[(&str, OsString)], step: &str) -> Result<String, Failure> {
    host.run(script, env, TIMEOUT).map_err(|detail| failure(step, detail))
}

/// O comando vai codificado: o processo elevado não herda as variáveis de ambiente.
fn elevate(host: &impl Host, script: &str, step: &str) -> Result<(), Failure> {
    let utf16: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let env = [
        ("CCU_POWERSHELL", powershell_path().into_os_string()),
        ("CCU_ELEVATED", base64::engine::general_purpose::STANDARD.encode(utf16).into()),
    ];
    host.run(ELEVATE, &env, ELEVATED_TIMEOUT).map(drop).map_err(|detail| failure(step, detail))
}

/// O processo elevado não tem a saída capturada: o erro volta como código de saída (o HRESULT).
fn elevated_script(body: &str) -> String {
    format!(
        "$ErrorActionPreference = 'Stop'
try {{
{body}
}} catch {{ exit $_.Exception.GetBaseException().HResult }}"
    )
}

/// Script elevado que confia no certificado embutido. Vai o conteúdo (base64), não um caminho:
/// o arquivo não pode ser trocado entre a autorização e a importação.
fn trust_machine_script(cer: &[u8]) -> String {
    let cer = base64::engine::general_purpose::STANDARD.encode(cer);
    elevated_script(&format!(
        "  $c = [System.Security.Cryptography.X509Certificates.X509Certificate2]::new([Convert]::FromBase64String('{cer}'))
  $s = New-Object System.Security.Cryptography.X509Certificates.X509Store -ArgumentList 'TrustedPeople', 'LocalMachine'
  $s.Open('ReadWrite'); $s.Add($c); $s.Close()"
    ))
}

/// `None` se o texto não é uma impressão digital (40 dígitos hexadecimais).
fn untrust_machine_script(thumbprint: &str) -> Option<String> {
    let valid = thumbprint.len() == 40 && thumbprint.bytes().all(|b| b.is_ascii_hexdigit());
    valid.then(|| {
        elevated_script(&format!(
            "  $s = New-Object System.Security.Cryptography.X509Certificates.X509Store -ArgumentList 'TrustedPeople', 'LocalMachine'
  $s.Open('ReadWrite')
  @($s.Certificates | Where-Object {{ $_.Thumbprint -eq '{thumbprint}' }}) | ForEach-Object {{ $s.Remove($_) }}
  $s.Close()"
        ))
    })
}

// ---------------- PowerShell do Windows ----------------

/// Sempre o do sistema: pelo nome, um `powershell.exe` ao lado do app seria executado antes.
fn powershell_path() -> PathBuf {
    crate::system_dir::directory().join(r"WindowsPowerShell\v1.0\powershell.exe")
}

/// Erros viram uma linha no stderr (em UTF-8), com o HRESULT.
fn wrap(script: &str) -> String {
    format!(
        "$ErrorActionPreference = 'Stop'; $ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
try {{
{script}
}} catch {{
  [Console]::Error.WriteLine($_.Exception.Message + ' 0x{{0:X8}}' -f $_.Exception.GetBaseException().HResult)
  exit 1
}}"
    )
}

fn powershell_command(script: &str, env: &[(&str, OsString)]) -> std::process::Command {
    let mut command = std::process::Command::new(powershell_path());
    command
        .args(["-NoProfile", "-NonInteractive", "-Command", &wrap(script)])
        // herdado de um PowerShell 7, quebraria os módulos do Windows PowerShell
        .env_remove("PSModulePath")
        .envs(env.iter().map(|(name, value)| (*name, value)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Lê a saída enquanto o processo roda, para ele não travar com o buffer cheio.
fn read_in_background(pipe: Option<impl Read + Send + 'static>) -> JoinHandle<String> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            // saída pela metade ainda serve: quem decide é o código de saída
            let _ = pipe.read_to_end(&mut bytes);
        }
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

fn wait(child: &mut Child, limit: Duration) -> Result<ExitStatus, String> {
    let deadline = Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
            other => {
                let cause = other.err().map_or_else(|| TIMED_OUT.to_string(), |e| format!("PowerShell: {e}"));
                if let Err(e) = child.kill().and_then(|()| child.wait().map(drop)) {
                    return Err(format!("{cause}; não foi possível encerrar: {e}"));
                }
                return Err(cause);
            }
        }
    }
}

struct Machine;

impl Host for Machine {
    fn package_installed(&self) -> bool {
        is_installed()
    }

    fn certificate_trusted(&self, cer: &[u8]) -> bool {
        system::certificate_in_store(cer, TRUST_STORE)
    }

    fn run(&self, script: &str, env: &[(&str, OsString)], limit: Duration) -> Result<String, String> {
        let mut child = powershell_command(script, env)
            .spawn()
            .map_err(|e| format!("não foi possível iniciar o PowerShell: {e}"))?;
        let stdout = read_in_background(child.stdout.take());
        let stderr = read_in_background(child.stderr.take());
        // no tempo esgotado as leituras ficam para trás: um neto pode segurar o pipe
        let status = wait(&mut child, limit)?;
        let (out, err) = (stdout.join().unwrap_or_default(), stderr.join().unwrap_or_default());
        if status.success() {
            return Ok(out);
        }
        let code = status.code().unwrap_or(-1);
        // código negativo é o HRESULT devolvido por um passo elevado
        let hresult = if code < -1 { format!(" 0x{:08X}", code as u32) } else { String::new() };
        Err(format!("{}{hresult} (código de saída {code})", err.trim()))
    }
}

// ---------------- instalação e remoção numa pasta (a real ou a de teste) ----------------

fn environment(dir: &Path) -> [(&'static str, OsString); 4] {
    [
        ("CCU_DIR", dir.as_os_str().to_os_string()),
        ("CCU_MSIX", dir.join(MSIX_FILE).into_os_string()),
        ("CCU_CER", dir.join(CER_FILE).into_os_string()),
        ("CCU_PACKAGE", PACKAGE_NAME.into()),
    ]
}

fn write_files(dir: &Path, exe: &str, files: Payload) -> std::io::Result<()> {
    let assets = dir.join("assets");
    std::fs::create_dir_all(&assets)?;
    match std::fs::remove_file(dir.join(PENDING_FILE)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    for (name, bytes) in files.files() {
        std::fs::write(dir.join(name), bytes)?;
    }
    for (name, bytes) in ASSETS {
        std::fs::write(assets.join(name), bytes)?;
    }
    std::fs::write(dir.join(APP_FILE), exe)
}

fn deploy(dir: &Path, exe: &str, files: Payload, host: &impl Host) -> Result<(), Failure> {
    write_files(dir, exe, files).map_err(|e| failure("Não foi possível gravar os arquivos da extensão", e))?;
    let env = environment(dir);
    run(host, TRUST_USER, &env, TRUST_STEP)?;
    let Err(detail) = host.run(ADD_PACKAGE, &env, TIMEOUT) else { return Ok(()) };
    if !detail.to_ascii_uppercase().contains(TRUST_ERROR) {
        return Err(failure(ADD_STEP, detail));
    }
    // o Windows só aceita o certificado confiado no computador: pede o UAC e tenta mais uma vez
    elevate(host, &trust_machine_script(files.cer), TRUST_STEP)?;
    run(host, ADD_PACKAGE, &env, ADD_STEP).map(drop)
}

/// O que há de uma instalação anterior sai antes. Com o mesmo certificado, só o pacote precisa
/// sair; o certificado continua confiável e não se pede autorização de novo.
fn remove_previous(dir: &Path, files: Payload, installed: bool, host: &impl Host) -> Result<(), Failure> {
    match std::fs::read(dir.join(CER_FILE)) {
        Ok(old) if old == files.cer => {
            // sem o app.txt o menu antigo some, mesmo que o pacote não saia
            hide_menu(dir);
            run(host, REMOVE_PACKAGE, &environment(dir), REMOVE_STEP).map(drop)
        }
        Ok(_) => uninstall_at(dir, Some(files.cer), host, false),
        Err(_) if installed => uninstall_at(dir, Some(files.cer), host, false),
        Err(_) => Ok(()),
    }
}

/// Desfaz uma instalação que falhou.
fn undo(dir: &Path, cer: &[u8], host: &impl Host, cause: Failure) -> Failure {
    match uninstall_at(dir, Some(cer), host, cause.timed_out) {
        Ok(()) => cause,
        Err(rest) => Failure {
            message: format!("{} {}", cause.message, rest.message),
            detail: format!("{}; ao desfazer: {}", cause.detail, rest.detail),
            timed_out: cause.timed_out || rest.timed_out,
        },
    }
}

fn install_at(dir: &Path, exe: &str, files: Payload, installed: bool, host: &impl Host) -> Result<(), Failure> {
    remove_previous(dir, files, installed, host)?;
    deploy(dir, exe, files, host).map_err(|cause| undo(dir, files.cer, host, cause))
}

/// Remove o certificado pela impressão digital; `embedded` vale se o `menu.cer` sumiu do disco.
fn remove_certificate(dir: &Path, embedded: Option<&[u8]>, host: &impl Host) -> Result<(), Failure> {
    let cer = dir.join(CER_FILE);
    if !cer.is_file() {
        let Some(bytes) = embedded else { return Ok(()) };
        std::fs::create_dir_all(dir)
            .and_then(|()| std::fs::write(&cer, bytes))
            .map_err(|e| failure(REMOVE_STEP, e))?;
    }
    let found = run(host, REMOVE_USER_CERT, &environment(dir), REMOVE_STEP)?;
    let thumbprint = found.trim();
    if thumbprint.is_empty() {
        return Ok(());
    }
    let script = untrust_machine_script(thumbprint)
        .ok_or_else(|| failure(REMOVE_STEP, format!("impressão digital inesperada: {thumbprint}")))?;
    elevate(host, &script, MACHINE_CERT_STEP)
}

/// Sem o `app.txt` a DLL esconde o menu.
fn hide_menu(dir: &Path) {
    match std::fs::remove_file(dir.join(APP_FILE)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            crate::diag_log(&format!("extensão do menu: não foi possível esconder o menu: {e}"));
        }
        _ => {}
    }
}

/// A DLL pode continuar em uso pelo Explorer: aí a pasta sai no próximo início do app.
fn delete_files(dir: &Path) {
    match std::fs::remove_dir_all(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            crate::diag_log(&format!("extensão do menu: a pasta fica para o próximo início: {e}"));
            if let Err(e) = std::fs::write(dir.join(PENDING_FILE), "") {
                crate::diag_log(&format!("extensão do menu: {e}"));
            }
        }
        _ => {}
    }
}

/// O certificado do `menu.cer` (ou o embutido, se a pasta sumiu) ainda é confiável.
fn certificate_left(dir: &Path, embedded: Option<&[u8]>, host: &impl Host) -> bool {
    let saved = std::fs::read(dir.join(CER_FILE)).ok();
    saved.as_deref().or(embedded).is_some_and(|cer| host.certificate_trusted(cer))
}

/// Depois de um tempo esgotado vale o que o Windows mostra. Os arquivos ficam: o que foi pedido
/// ainda pode terminar, e o `menu.cer` é o que permite reconhecer o certificado.
fn check_after_timeout(
    dir: &Path,
    embedded: Option<&[u8]>,
    host: &impl Host,
    result: Result<(), Failure>,
) -> Result<(), Failure> {
    if !host.package_installed() && !certificate_left(dir, embedded, host) {
        return Ok(());
    }
    let first = result.err().unwrap_or_else(|| failure(REMOVE_STEP, TIMED_OUT));
    Err(Failure { message: format!("{} {PENDING_REMOVAL_HINT}", first.message), ..first })
}

/// Tenta tirar o pacote e o certificado, mesmo que um falhe, e devolve o primeiro erro. Os
/// arquivos só saem quando o certificado já saiu. `waiting`: um passo anterior passou do tempo.
fn uninstall_at(dir: &Path, embedded: Option<&[u8]>, host: &impl Host, waiting: bool) -> Result<(), Failure> {
    hide_menu(dir);
    let package = run(host, REMOVE_PACKAGE, &environment(dir), REMOVE_STEP).map(drop);
    let certificate = remove_certificate(dir, embedded, host);
    let timed_out = waiting || [&package, &certificate].iter().any(|r| matches!(r, Err(f) if f.timed_out));
    if timed_out {
        return check_after_timeout(dir, embedded, host, package.and(certificate));
    }
    if certificate.is_ok() {
        delete_files(dir);
    }
    package.and(certificate)
}

/// Regrava o `app.txt` se o .exe mudou de lugar; `true` se gravou. Sem o arquivo, o menu foi
/// escondido de propósito e continua assim.
fn refresh_app_path(dir: &Path, exe: &str) -> std::io::Result<bool> {
    let file = dir.join(APP_FILE);
    if !std::fs::read_to_string(&file).is_ok_and(|saved| saved != exe) {
        return Ok(false);
    }
    std::fs::write(file, exe).map(|()| true)
}

/// Troca a DLL e o host pelos deste .exe, se mudaram. O pacote assinado só tem o manifesto e os
/// ícones, então o pacote, o certificado e a confiança nele continuam os mesmos (sem novo UAC). Uma
/// DLL em uso não pode ser sobrescrita, mas pode ser renomeada: a antiga sai no próximo início.
fn update_binaries(dir: &Path, files: Payload) -> std::io::Result<bool> {
    binaries::delete_old(dir)?;
    let dll = binaries::replace(dir, DLL_FILE, files.dll)?;
    let host = binaries::replace(dir, HOST_FILE, files.host)?;
    Ok(dll || host)
}

/// No início do app: atualiza a extensão e o caminho do .exe, ou termina de apagar os arquivos que
/// ficaram.
fn refresh_at(dir: &Path, installed: bool, exe: &str, files: Option<Payload>) -> std::io::Result<()> {
    if installed {
        refresh_app_path(dir, exe)?;
        if let Some(files) = files.filter(|_| dir.join(APP_FILE).is_file()) {
            if update_binaries(dir, files)? {
                crate::diag_log("extensão do menu: atualizada para a desta versão");
            }
        }
    } else if dir.join(PENDING_FILE).exists() {
        delete_files(dir);
    }
    Ok(())
}

/// Ligada de verdade: pacote instalado e menu visível.
fn is_active_at(dir: &Path, installed: bool) -> bool {
    installed && dir.join(APP_FILE).is_file()
}

/// Sobrou algo de uma remoção: o pacote ou o certificado confiável.
fn has_leftovers_at(dir: &Path, embedded: Option<&[u8]>, host: &impl Host) -> bool {
    host.package_installed() || certificate_left(dir, embedded, host)
}

// ---------------- usado pelo app (pasta e sistema reais) ----------------

/// Uma operação de cada vez.
static LOCK: Mutex<()> = Mutex::new(());

fn install_dir() -> Result<PathBuf, String> {
    dirs::data_local_dir()
        .map(|d| d.join(APP_ID).join("menu"))
        .ok_or_else(|| "Não foi possível descobrir a pasta de dados do usuário.".into())
}

fn current_exe() -> Result<String, String> {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.to_str().map(str::to_string))
        .ok_or_else(|| "Não foi possível descobrir o caminho do aplicativo.".into())
}

fn report(failure: Failure) -> String {
    crate::diag_log(&failure.detail);
    failure.message
}

/// Se este executável traz a extensão e o Windows tem o menu novo.
pub fn available() -> bool {
    PAYLOAD.is_some() && system::windows_build() >= MIN_BUILD
}

/// Se o pacote está instalado para o usuário atual (consulta rápida, sem abrir processo).
pub fn is_installed() -> bool {
    package_family_name().is_some_and(|family| system::family_installed(&family))
}

fn package_family_name() -> Option<String> {
    system::family_name(PACKAGE_NAME, PUBLISHER)
}

/// Pode mostrar o pedido de autorização do Windows e leva alguns segundos.
pub fn install() -> Result<(), String> {
    let _guard = LOCK.lock().unwrap();
    let files = PAYLOAD
        .filter(|_| available())
        .ok_or("A extensão do menu do Windows 11 não está disponível neste computador.")?;
    let mut store = Default::default();
    let files = unpack(files, &mut store)
        .map_err(|e| report(failure("Não foi possível abrir os arquivos da extensão", e)))?;
    install_at(&install_dir()?, &current_exe()?, files, is_installed(), &Machine).map_err(report)
}

pub fn uninstall() -> Result<(), String> {
    let _guard = LOCK.lock().unwrap();
    let dir = install_dir()?;
    let embedded = PAYLOAD.map(|p| p.cer);
    if !dir.join(CER_FILE).exists() && !has_leftovers_at(&dir, embedded, &Machine) {
        return Ok(());
    }
    uninstall_at(&dir, embedded, &Machine, false).map_err(report)
}

/// Se o menu do Windows 11 está aparecendo (para o estado da chave).
pub fn is_active() -> bool {
    install_dir().is_ok_and(|dir| is_active_at(&dir, is_installed()))
}

/// Se uma remoção ficou pela metade (pacote ou certificado ainda na máquina). Só consulta.
pub fn has_leftovers() -> bool {
    install_dir().is_ok_and(|dir| has_leftovers_at(&dir, PAYLOAD.map(|p| p.cer), &Machine))
}

/// No início do app: atualiza o caminho do .exe, ou termina uma remoção que ficou pela metade.
pub fn refresh_on_start() -> Result<(), String> {
    let _guard = LOCK.lock().unwrap();
    let failed = |e: std::io::Error| format!("Não foi possível atualizar o caminho do app na extensão: {e}");
    let installed = is_installed();
    let mut store = Default::default();
    // só com o pacote instalado os arquivos são usados
    let files = PAYLOAD.filter(|_| installed).map(|p| unpack(p, &mut store)).transpose().map_err(failed)?;
    refresh_at(&install_dir()?, installed, &current_exe()?, files).map_err(failed)
}

#[cfg(test)]
mod tests;
