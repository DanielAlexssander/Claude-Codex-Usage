use super::*;
use base64::Engine;
use std::cell::RefCell;
use std::collections::VecDeque;

const EXE: &str = r"C:\Apps & Cia\Claude + Codex Usage ação.exe";
const FILES: Payload<'static> = Payload { msix: b"msix", dll: b"dll", host: b"host", cer: b"cer-publico" };
const THUMBPRINT: &str = "0123456789ABCDEF0123456789ABCDEF01234567";
const UNTRUSTED: &str = "Deployment failed with HRESULT: 0x800B0109, root certificate not trusted";

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ccu-ext {name} & ção {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Máquina de mentira: anota o que foi pedido e simula o pacote e as lojas de certificados.
#[derive(Default)]
struct Fake {
    calls: RefCell<Vec<String>>,
    /// erro de cada `Add-AppxPackage`, na ordem; acabou a fila, dá certo
    add_errors: RefCell<VecDeque<&'static str>>,
    uac_declined: bool,
    machine_cert: RefCell<bool>,
    /// script que falha (`REMOVE_PACKAGE`, `ELEVATE`…) e o erro devolvido
    failing: Option<(&'static str, &'static str)>,
    package: RefCell<bool>,
}

impl Fake {
    fn failing_add(errors: &[&'static str]) -> Self {
        Fake { add_errors: RefCell::new(errors.iter().copied().collect()), ..Fake::default() }
    }
    fn calls(&self) -> Vec<String> {
        self.calls.borrow().clone()
    }
    fn elevate(&self, env: &[(&str, OsString)]) -> Result<String, String> {
        let script = decode(value(env, "CCU_ELEVATED"));
        let import = script.contains("$s.Add(");
        self.calls.borrow_mut().push(if import { "elevate:trust" } else { "elevate:untrust" }.into());
        if self.uac_declined {
            return Err("UAC_RECUSADO The operation was canceled by the user".into());
        }
        *self.machine_cert.borrow_mut() = import;
        Ok(String::new())
    }
}

impl Host for Fake {
    fn package_installed(&self) -> bool {
        *self.package.borrow()
    }

    fn certificate_trusted(&self, cer: &[u8]) -> bool {
        assert!(!cer.is_empty());
        *self.machine_cert.borrow()
    }

    fn run(&self, script: &str, env: &[(&str, OsString)], limit: Duration) -> Result<String, String> {
        if script == ELEVATE {
            assert_eq!(limit, ELEVATED_TIMEOUT);
            let result = self.elevate(env);
            return match self.failing {
                Some((ELEVATE, error)) => Err(error.into()),
                _ => result,
            };
        }
        assert_eq!(limit, TIMEOUT);
        let name = [(TRUST_USER, "trust-user"), (ADD_PACKAGE, "add"), (REMOVE_PACKAGE, "remove"), (REMOVE_USER_CERT, "remove-cert")]
            .into_iter()
            .find_map(|(s, name)| (s == script).then_some(name))
            .expect("script conhecido");
        self.calls.borrow_mut().push(name.into());
        if let Some((_, error)) = self.failing.filter(|(failing, _)| *failing == script) {
            return Err(error.into());
        }
        if script == ADD_PACKAGE {
            if let Some(error) = self.add_errors.borrow_mut().pop_front() {
                return Err(error.into());
            }
            *self.package.borrow_mut() = true;
        }
        if script == REMOVE_PACKAGE {
            *self.package.borrow_mut() = false;
        }
        if script == REMOVE_USER_CERT && *self.machine_cert.borrow() {
            return Ok(format!("{THUMBPRINT}\r\n"));
        }
        Ok(String::new())
    }
}

fn value<'a>(env: &'a [(&str, OsString)], name: &str) -> &'a str {
    env.iter().find(|(k, _)| *k == name).and_then(|(_, v)| v.to_str()).expect("variável")
}

fn decode(encoded: &str) -> String {
    let bytes = base64::engine::general_purpose::STANDARD.decode(encoded).unwrap();
    let units: Vec<u16> = bytes.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    String::from_utf16(&units).unwrap()
}

fn install(dir: &TempDir, installed: bool, ps: &Fake) -> Result<(), Failure> {
    install_at(&dir.0, EXE, FILES, installed, ps)
}

#[test]
fn install_writes_the_files_and_adds_the_package() {
    let (dir, ps) = (TempDir::new("instala"), Fake::default());
    install(&dir, false, &ps).unwrap();
    assert_eq!(ps.calls(), ["trust-user", "add"]);
    for (name, bytes) in [
        ("menu.msix", &b"msix"[..]),
        ("claude_codex_menu.dll", b"dll"),
        ("menu-host.exe", b"host"),
        ("menu.cer", b"cer-publico"),
        ("app.txt", EXE.as_bytes()),
    ] {
        assert_eq!(std::fs::read(dir.0.join(name)).unwrap(), bytes, "{name}");
    }
    assert!(dir.0.join("assets").join("StoreLogo.png").is_file());
}

#[test]
fn trust_error_asks_for_elevation_and_tries_once_more() {
    let (dir, ps) = (TempDir::new("uac"), Fake::failing_add(&[UNTRUSTED]));
    install(&dir, false, &ps).unwrap();
    assert_eq!(ps.calls(), ["trust-user", "add", "elevate:trust", "add"]);
}

#[test]
fn declined_elevation_undoes_everything() {
    let dir = TempDir::new("recusado");
    let ps = Fake { uac_declined: true, ..Fake::failing_add(&[UNTRUSTED]) };
    let failure = install(&dir, false, &ps).unwrap_err();
    assert!(failure.message.contains("autorização"), "{}", failure.message);
    assert_eq!(ps.calls(), ["trust-user", "add", "elevate:trust", "remove", "remove-cert"]);
    assert!(!dir.0.exists(), "os arquivos saem");
}

#[test]
fn other_errors_undo_without_elevation_and_show_only_the_code() {
    let dir = TempDir::new("falha");
    let ps = Fake::failing_add(&[r"0x80073CF3 falhou em C:\Users\fulano\menu.msix"]);
    let failure = install(&dir, false, &ps).unwrap_err();
    assert_eq!(ps.calls(), ["trust-user", "add", "remove", "remove-cert"]);
    assert!(failure.message.contains("0x80073CF3"), "{}", failure.message);
    assert!(!failure.message.contains("fulano"), "o caminho fica só no log");
    assert!(failure.detail.contains("fulano"));
    assert!(!dir.0.exists());
}

#[test]
fn failure_after_elevation_also_removes_the_machine_certificate() {
    let dir = TempDir::new("segunda");
    let ps = Fake::failing_add(&[UNTRUSTED, "0x80073CF3"]);
    install(&dir, false, &ps).unwrap_err();
    assert_eq!(
        ps.calls(),
        ["trust-user", "add", "elevate:trust", "add", "remove", "remove-cert", "elevate:untrust"]
    );
    assert!(!*ps.machine_cert.borrow());
    assert!(!dir.0.exists());
}

#[test]
fn a_previous_package_leaves_before_the_new_one() {
    let (dir, ps) = (TempDir::new("de-novo"), Fake::default());
    install(&dir, false, &ps).unwrap();
    ps.calls.borrow_mut().clear();
    // o certificado é o mesmo: continua confiável, sem pedir autorização de novo
    *ps.machine_cert.borrow_mut() = true;
    install(&dir, true, &ps).unwrap();
    assert_eq!(ps.calls(), ["remove", "trust-user", "add"]);
}

#[test]
fn another_certificate_is_removed_before_installing() {
    let (dir, ps) = (TempDir::new("outro-cert"), Fake::default());
    install(&dir, false, &ps).unwrap();
    std::fs::write(dir.0.join("menu.cer"), b"de outra versao").unwrap();
    ps.calls.borrow_mut().clear();
    install(&dir, true, &ps).unwrap();
    assert_eq!(ps.calls(), ["remove", "remove-cert", "trust-user", "add"]);
}

/// A antiga não sai: não pode ficar visível junto com o menu de registro que vai substituí-la.
#[test]
fn an_old_package_that_cannot_be_removed_is_hidden() {
    for (name, old_cer) in [("presa-igual", &b"cer-publico"[..]), ("presa-outra", b"de outra versao")] {
        let dir = TempDir::new(name);
        install(&dir, false, &Fake::default()).unwrap();
        std::fs::write(dir.0.join("menu.cer"), old_cer).unwrap();
        let ps = Fake { failing: Some((REMOVE_PACKAGE, "0x80073CFA")), ..Fake::default() };
        let failure = install(&dir, true, &ps).unwrap_err();
        assert!(failure.message.contains("0x80073CFA"), "{}", failure.message);
        assert!(!ps.calls().contains(&"add".to_string()));
        assert!(!dir.0.join("app.txt").exists(), "sem app.txt a DLL antiga some do menu");
    }
}

#[test]
fn a_failed_package_removal_still_removes_the_certificate() {
    let dir = TempDir::new("pacote-falha");
    install(&dir, false, &Fake::default()).unwrap();
    let ps = Fake {
        failing: Some((REMOVE_PACKAGE, "0x80073CFA")),
        machine_cert: RefCell::new(true),
        ..Fake::default()
    };
    let failure = uninstall_at(&dir.0, None, &ps, false).unwrap_err();
    assert!(failure.message.contains("0x80073CFA"), "o primeiro erro: {}", failure.message);
    assert_eq!(ps.calls(), ["remove", "remove-cert", "elevate:untrust"]);
    assert!(!dir.0.exists(), "o certificado saiu: os arquivos também");
}

#[test]
fn files_stay_while_the_certificate_is_trusted() {
    let dir = TempDir::new("tudo-falha");
    install(&dir, false, &Fake::default()).unwrap();
    let ps = Fake {
        failing: Some((REMOVE_PACKAGE, "0x80073CFA")),
        uac_declined: true,
        machine_cert: RefCell::new(true),
        ..Fake::default()
    };
    let failure = uninstall_at(&dir.0, None, &ps, false).unwrap_err();
    assert!(failure.message.contains("0x80073CFA"), "{}", failure.message);
    assert_eq!(ps.calls(), ["remove", "remove-cert", "elevate:untrust"]);
    assert!(dir.0.join("menu.cer").is_file());
    assert!(!dir.0.join("app.txt").exists(), "o menu some mesmo assim");
}

/// O PowerShell elevado pode terminar depois: o `menu.cer` fica para reconhecer o certificado.
#[test]
fn a_timeout_keeps_the_certificate_file_and_checks_the_machine() {
    let timed_out: &'static str = "PowerShell: tempo esgotado";
    let dir = TempDir::new("tempo");
    let ps = Fake { failing: Some((ELEVATE, timed_out)), ..Fake::failing_add(&[UNTRUSTED]) };
    // nada confiável agora, mas a importação ainda pode acontecer
    let ps = Fake { uac_declined: true, ..ps };
    let failure = install(&dir, false, &ps).unwrap_err();
    assert!(failure.message.contains("demorou"), "{}", failure.message);
    assert!(dir.0.join("menu.cer").is_file(), "fica mesmo com a máquina limpa agora");
    assert!(!dir.0.join("app.txt").exists());
    assert!(!failure.message.contains("Concluir remoção"), "nada sobrou");

    // a importação aconteceu enquanto se desfazia: sobra e é avisado
    let ps = Fake { failing: Some((REMOVE_USER_CERT, timed_out)), machine_cert: RefCell::new(true), ..Fake::default() };
    let failure = uninstall_at(&dir.0, None, &ps, false).unwrap_err();
    // com o menu de registro ligado não há botão: a dica cita também a chave
    assert!(failure.message.contains("Concluir remoção, ou desligando a chave"), "{}", failure.message);
    assert!(dir.0.join("menu.cer").is_file());
}

#[test]
fn a_timeout_with_nothing_left_is_not_a_failure() {
    let dir = TempDir::new("tempo-limpo");
    install(&dir, false, &Fake::default()).unwrap();
    let ps = Fake { failing: Some((REMOVE_PACKAGE, "PowerShell: tempo esgotado")), ..Fake::default() };
    uninstall_at(&dir.0, None, &ps, false).unwrap();
    assert!(dir.0.join("menu.cer").is_file());
}

/// DLL aberta sem compartilhamento, como quando o Explorer ainda a usa.
#[cfg(target_os = "windows")]
#[test]
fn a_file_in_use_waits_for_the_next_start() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = TempDir::new("em-uso");
    install(&dir, false, &Fake::default()).unwrap();
    let dll = dir.0.join("claude_codex_menu.dll");
    let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&dll).unwrap();
    uninstall_at(&dir.0, None, &Fake::default(), false).unwrap();
    assert!(dll.exists() && dir.0.join("remover.pendente").is_file());
    assert!(!dir.0.join("app.txt").exists());
    refresh_at(&dir.0, false, EXE, None).unwrap();
    assert!(dll.exists() && dir.0.join("remover.pendente").is_file(), "ainda em uso: tenta depois");
    drop(held);
    refresh_at(&dir.0, false, EXE, None).unwrap();
    assert!(!dir.0.exists());
}

#[test]
fn start_up_leaves_a_folder_without_the_pending_mark() {
    let dir = TempDir::new("sem-marca");
    std::fs::create_dir_all(&dir.0).unwrap();
    std::fs::write(dir.0.join("menu.cer"), FILES.cer).unwrap();
    refresh_at(&dir.0, false, EXE, None).unwrap();
    assert!(dir.0.join("menu.cer").is_file(), "o certificado ainda pode precisar sair");
}

#[test]
fn a_hidden_package_counts_as_leftover_not_as_active() {
    let dir = TempDir::new("estado");
    let ps = Fake::default();
    assert!(!is_active_at(&dir.0, false) && !has_leftovers_at(&dir.0, None, &ps));
    install(&dir, false, &ps).unwrap();
    assert!(is_active_at(&dir.0, true));
    std::fs::remove_file(dir.0.join("app.txt")).unwrap();
    assert!(!is_active_at(&dir.0, true), "menu escondido");
    assert!(has_leftovers_at(&dir.0, None, &ps), "o pacote continua");
    *ps.package.borrow_mut() = false;
    assert!(!has_leftovers_at(&dir.0, None, &ps));
    *ps.machine_cert.borrow_mut() = true;
    assert!(has_leftovers_at(&dir.0, None, &ps), "certificado confiável");
    // sem a pasta, o certificado embutido é o que dá para conferir
    std::fs::remove_dir_all(&dir.0).unwrap();
    assert!(has_leftovers_at(&dir.0, Some(FILES.cer), &ps));
    assert!(!has_leftovers_at(&dir.0, None, &ps));
}

#[test]
fn uninstall_elevates_only_for_the_machine_store() {
    let (dir, ps) = (TempDir::new("remove"), Fake::default());
    install(&dir, false, &ps).unwrap();
    ps.calls.borrow_mut().clear();
    uninstall_at(&dir.0, None, &ps, false).unwrap();
    assert_eq!(ps.calls(), ["remove", "remove-cert"]);
    assert!(!dir.0.exists());

    install(&dir, false, &ps).unwrap();
    ps.calls.borrow_mut().clear();
    *ps.machine_cert.borrow_mut() = true;
    uninstall_at(&dir.0, None, &ps, false).unwrap();
    assert_eq!(ps.calls(), ["remove", "remove-cert", "elevate:untrust"]);
}

#[test]
fn declined_elevation_on_removal_keeps_the_certificate_file_for_later() {
    let dir = TempDir::new("fica");
    install(&dir, false, &Fake::default()).unwrap();
    let ps = Fake { uac_declined: true, machine_cert: RefCell::new(true), ..Fake::default() };
    let failure = uninstall_at(&dir.0, None, &ps, false).unwrap_err();
    assert!(failure.message.contains("certificado"), "{}", failure.message);
    assert!(dir.0.join("menu.cer").is_file(), "a digital vem deste arquivo");
}

/// Sem o `menu.cer` (pasta apagada à mão), a digital vem do certificado embutido.
#[test]
fn uninstall_without_the_folder_uses_the_embedded_certificate() {
    let (dir, ps) = (TempDir::new("sem-pasta"), Fake::default());
    uninstall_at(&dir.0, Some(FILES.cer), &ps, false).unwrap();
    assert_eq!(ps.calls(), ["remove", "remove-cert"]);
    assert!(!dir.0.exists());
}

#[test]
fn app_path_is_rewritten_only_when_the_executable_moved() {
    let dir = TempDir::new("caminho");
    assert!(!refresh_app_path(&dir.0, EXE).unwrap(), "sem a pasta não há o que regravar");
    std::fs::create_dir_all(&dir.0).unwrap();
    assert!(!refresh_app_path(&dir.0, EXE).unwrap(), "sem app.txt o menu está escondido");
    assert!(!dir.0.join("app.txt").exists());
    std::fs::write(dir.0.join("app.txt"), EXE).unwrap();
    assert!(!refresh_app_path(&dir.0, EXE).unwrap());
    assert!(refresh_app_path(&dir.0, r"D:\outro\app.exe").unwrap());
    assert_eq!(std::fs::read_to_string(dir.0.join("app.txt")).unwrap(), r"D:\outro\app.exe");
}

#[test]
fn elevated_scripts_carry_only_base64_and_the_thumbprint() {
    let trust = trust_machine_script(b"abc'; Remove-Item x #");
    assert!(trust.contains("'YWJjJzsgUmVtb3ZlLUl0ZW0geCAj'"), "{trust}");
    assert!(trust.contains("'TrustedPeople', 'LocalMachine'"));
    assert!(!trust.contains("Remove-Item x"));
    let untrust = untrust_machine_script(THUMBPRINT).unwrap();
    assert!(untrust.contains(THUMBPRINT) && untrust.contains(".Remove("));
    for bad in ["", "abc", "0123456789ABCDEF0123456789ABCDEF0123456'", "x'; calc; '"] {
        assert_eq!(untrust_machine_script(bad), None, "{bad}");
    }
}

#[test]
fn scripts_never_touch_root_stores_or_developer_mode() {
    let trust = trust_machine_script(b"x");
    let all = [TRUST_USER, ADD_PACKAGE, REMOVE_PACKAGE, REMOVE_USER_CERT, ELEVATE, &trust];
    for script in all {
        for forbidden in ["'Root'", "AllowUnsigned", "AppModelUnlock", "\""] {
            assert!(!script.contains(forbidden), "{forbidden} em {script}");
        }
    }
    assert!(ADD_PACKAGE.contains("$env:CCU_MSIX") && ADD_PACKAGE.contains("$env:CCU_DIR"));
}

#[test]
fn manifest_uses_the_same_package_identity() {
    let manifest = include_str!("../../shell-ext/AppxManifest.xml");
    assert!(manifest.contains(&format!("Name=\"{PACKAGE_NAME}\"")));
    assert!(manifest.contains(&format!("Publisher=\"{PUBLISHER}\"")));
}

#[cfg(target_os = "windows")]
mod windows_only {
    use super::*;

    #[test]
    fn family_name_comes_from_the_identity() {
        let family = package_family_name().expect("nome da família");
        let id = family.strip_prefix("ClaudeCodexUsage.Menu_").expect(&family);
        assert_eq!(id.len(), 13, "{family}");
        // só consulta: não depende de o pacote estar ou não instalado nesta máquina
        let _ = is_installed();
    }

    fn run(script: &str, env: &[(&str, OsString)], limit: Duration) -> Result<String, String> {
        Machine.run(script, env, limit)
    }

    #[test]
    fn powershell_receives_paths_by_environment() {
        let path = OsString::from(r"C:\Apps & Cia\50% 'ação' $x");
        let out = run("Write-Output $env:CCU_TESTE", &[("CCU_TESTE", path.clone())], TIMEOUT).unwrap();
        assert_eq!(out.trim(), path.to_str().unwrap());
    }

    #[test]
    fn powershell_errors_come_back_with_the_hresult() {
        let error = run("throw 'falhou com 0x800B0109 na ação'", &[], TIMEOUT).unwrap_err();
        assert!(error.contains("0x800B0109 na ação"), "{error}");
    }

    #[test]
    fn powershell_has_a_time_limit() {
        let started = std::time::Instant::now();
        let error = run("Start-Sleep -Seconds 30", &[], Duration::from_secs(2)).unwrap_err();
        assert!(error.contains("tempo"), "{error}");
        assert!(started.elapsed() < Duration::from_secs(15));
    }

    /// O passo elevado sem o `RunAs` (nada pede autorização): os argumentos chegam ao outro
    /// PowerShell, num comando do tamanho do real, e o código de saída volta.
    #[test]
    fn elevation_passes_the_encoded_command_and_the_exit_code() {
        let script = format!("#{}\nexit 42", "x".repeat(trust_machine_script(&[7; 900]).len()));
        let utf16: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let env = [
            ("CCU_POWERSHELL", powershell_path().into_os_string()),
            ("CCU_ELEVATED", base64::engine::general_purpose::STANDARD.encode(utf16).into()),
        ];
        let without_uac = ELEVATE.replace(" -Verb RunAs", "");
        assert_ne!(without_uac, ELEVATE);
        let error = run(&without_uac, &env, TIMEOUT).unwrap_err();
        assert!(error.contains("código de saída 42"), "{error}");
    }

    /// Consulta só de leitura: o módulo dos pacotes carrega no PowerShell que o app abre.
    #[test]
    fn package_module_loads() {
        let env = [("CCU_PACKAGE", OsString::from("ClaudeCodexUsage.NaoExiste"))];
        let out = run("Get-AppxPackage -Name $env:CCU_PACKAGE", &env, TIMEOUT).unwrap();
        assert_eq!(out.trim(), "");
    }

    /// O processo elevado não tem saída capturada: o HRESULT volta como código de saída.
    #[test]
    fn an_elevated_error_comes_back_as_the_hresult() {
        let script = elevated_script("[System.IO.File]::ReadAllText('Q:\\nao\\existe')");
        let utf16: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let env = [
            ("CCU_POWERSHELL", powershell_path().into_os_string()),
            ("CCU_ELEVATED", base64::engine::general_purpose::STANDARD.encode(utf16).into()),
        ];
        let error = run(&ELEVATE.replace(" -Verb RunAs", ""), &env, TIMEOUT).unwrap_err();
        assert!(error.contains("0x80070003"), "{error}");
        assert!(failure("Passo", error).message.contains("0x80070003"));
    }

    /// Só leitura: acha um certificado que já está no repositório e não acha um inventado.
    #[test]
    fn certificate_lookup_reads_the_real_stores() {
        let script = "$s = New-Object System.Security.Cryptography.X509Certificates.X509Store -ArgumentList 'Root', 'LocalMachine'
                      $s.Open('ReadOnly'); [Convert]::ToBase64String($s.Certificates[0].RawData); $s.Close()";
        let encoded = run(script, &[], TIMEOUT).unwrap();
        let der = base64::engine::general_purpose::STANDARD.decode(encoded.trim()).unwrap();
        assert!(system::certificate_in_store(&der, "Root"));
        assert!(!system::certificate_in_store(&der, "TrustedPeople"));
        assert!(!system::certificate_in_store(b"isto nao e um certificado", "Root"));
        assert!(!Machine.certificate_trusted(&der));
    }

    /// Só analisa a sintaxe: nenhum script é executado.
    #[test]
    fn every_script_parses() {
        let trust = trust_machine_script(b"x");
        let untrust = untrust_machine_script(THUMBPRINT).unwrap();
        for script in [TRUST_USER, ADD_PACKAGE, REMOVE_PACKAGE, REMOVE_USER_CERT, ELEVATE, &trust, &untrust] {
            let check = "$e = $null; [void][System.Management.Automation.Language.Parser]::ParseInput($env:CCU_SCRIPT, \
                         [ref]$null, [ref]$e); $e | ForEach-Object { $_.Message }";
            let env = [("CCU_SCRIPT", OsString::from(script))];
            assert_eq!(run(check, &env, TIMEOUT).unwrap().trim(), "", "{script}");
        }
    }
}

#[test]
fn a_new_version_replaces_only_the_binaries_even_when_in_use() {
    let (dir, ps) = (TempDir::new("atualiza"), Fake::default());
    install(&dir, false, &ps).unwrap();
    let new = Payload { msix: b"msix-novo", dll: b"dll-nova", host: b"host", cer: b"cer-novo" };
    let read = |name: &str| std::fs::read(dir.0.join(name)).unwrap();
    let old_files = || {
        std::fs::read_dir(&dir.0).unwrap().filter(|e| e.as_ref().unwrap().path().to_string_lossy().ends_with(".antiga")).count()
    };

    let calls = ps.calls().len();
    refresh_at(&dir.0, true, EXE, Some(new)).unwrap();
    assert_eq!(read(DLL_FILE), b"dll-nova");
    // o pacote instalado e o certificado confiável são os de antes: nada a pedir ao Windows
    assert_eq!((read(MSIX_FILE), read(CER_FILE)), (b"msix".to_vec(), b"cer-publico".to_vec()));
    assert_eq!(ps.calls().len(), calls);
    assert_eq!(old_files(), 1);

    refresh_at(&dir.0, true, EXE, Some(new)).unwrap();
    assert_eq!(old_files(), 0, "a antiga sai no início seguinte");

    // menu escondido de propósito ou extensão não instalada: nada é trocado
    hide_menu(&dir.0);
    refresh_at(&dir.0, true, EXE, Some(FILES)).unwrap();
    assert_eq!(read(DLL_FILE), b"dll-nova");
}

#[cfg(menu_extension_embedded)]
#[test]
fn the_embedded_binaries_unpack_to_the_built_files() {
    let packed = PAYLOAD.unwrap();
    let mut store = Default::default();
    let files = unpack(packed, &mut store).unwrap();
    assert_eq!(files.dll, include_bytes!("../../shell-ext/dist/claude_codex_menu.dll"));
    assert_eq!(files.host, include_bytes!("../../shell-ext/dist/menu-host.exe"));
    assert_eq!((files.msix, files.cer), (packed.msix, packed.cer), "os pequenos vão como são");
    assert!(packed.dll.len() < files.dll.len() / 2 && packed.host.len() < files.host.len() / 2, "vão comprimidos");
}
