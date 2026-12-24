//! A chave "Abrir com IA" (botão direito de pastas, Windows): escolhe entre a extensão do
//! Windows 11 (ver `menu_extension`) e o menu de registro, e cuida deste último.
//!
//! O menu de registro fica só em `HKEY_CURRENT_USER`, sem administrador; cada item chama este
//! executável com `--open-terminal` (ver `cli`). No Windows 11 ele aparece em "Mostrar mais
//! opções", por isso é a reserva para quando a extensão não está disponível ou falha.

// fora do Windows só as funções vazias são usadas
#![cfg_attr(not(target_os = "windows"), allow(dead_code))]

use crate::menu_extension;
use serde::Serialize;

/// Base real no registro; os testes usam uma base própria.
const ROOT: &str = "Software";
/// Onde o Explorer procura: pasta, fundo de uma pasta aberta e unidade.
const BASES: [&str; 3] = [r"Classes\Directory\shell", r"Classes\Directory\Background\shell", r"Classes\Drive\shell"];
const VERB: &str = "ClaudeCodexUsage";
const MENU_TITLE: &str = "Abrir com IA";

/// (chave, destino do `--open-terminal`, texto); os mesmos itens da extensão (`shell-ext`).
const ITEMS: [(&str, &str, &str); 7] = [
    ("01claude", "claude", "Claude"),
    ("02claude-code", "claude-code", "Claude Code Mode"),
    ("03claude-chrome", "claude-chrome", "Claude Chrome"),
    ("04codex", "codex", "Codex"),
    ("05codex1", "codex1", "Codex 1"),
    ("06codex2", "codex2", "Codex 2"),
    ("07codex3", "codex3", "Codex 3"),
];

/// Um valor do registro; `name: None` é o valor padrão da chave.
#[derive(Debug, PartialEq)]
struct Entry {
    key: String,
    name: Option<&'static str>,
    value: String,
}

fn entry(key: &str, name: Option<&'static str>, value: impl Into<String>) -> Entry {
    Entry { key: key.to_string(), name, value: value.into() }
}

fn command_line(exe: &str, target: &str) -> String {
    format!(r#""{exe}" --open-terminal {target} "%V\.""#)
}

fn menu_key(root: &str, base: &str) -> String {
    format!(r"{root}\{base}\{VERB}")
}

/// Todas as chaves e valores do menu.
fn entries(root: &str, exe: &str) -> Vec<Entry> {
    let icon = format!("\"{exe}\",0");
    let mut list = Vec::new();
    for base in BASES {
        let menu = menu_key(root, base);
        list.push(entry(&menu, Some("MUIVerb"), MENU_TITLE));
        list.push(entry(&menu, Some("Icon"), icon.as_str()));
        // vazio: os itens do submenu vêm das subchaves de `shell`
        list.push(entry(&menu, Some("SubCommands"), ""));
        for (id, target, label) in ITEMS {
            let item = format!(r"{menu}\shell\{id}");
            list.push(entry(&item, Some("MUIVerb"), label));
            list.push(entry(&item, Some("Icon"), icon.as_str()));
            list.push(entry(&format!(r"{item}\command"), None, command_line(exe, target)));
        }
    }
    list
}

fn current_exe() -> Result<String, String> {
    std::env::current_exe()
        .map(|p| p.display().to_string())
        .map_err(|e| format!("Não foi possível descobrir o caminho do aplicativo: {e}"))
}

// ---------------- operações sobre uma base (a real ou a de teste) ----------------

fn is_installed_at(root: &str) -> bool {
    BASES.iter().any(|base| registry::get(&menu_key(root, base), Some("MUIVerb")).is_some())
}

/// Instalado, mas incompleto, com itens de uma versão antiga ou apontando para outro executável
/// (o .exe foi movido ou renomeado).
fn needs_refresh_at(root: &str, exe: &str) -> bool {
    let differs = |base: &str| {
        ITEMS.iter().any(|(id, target, _)| {
            let key = format!(r"{}\shell\{id}\command", menu_key(root, base));
            registry::get(&key, None) != Some(command_line(exe, target))
        })
    };
    is_installed_at(root) && BASES.into_iter().any(differs)
}

/// Tenta todas as chaves, mesmo que uma falhe, e devolve o primeiro erro.
fn uninstall_keys(root: &str, delete: impl Fn(&str) -> Result<(), u32>) -> Result<(), u32> {
    BASES.iter().map(|base| delete(&menu_key(root, base))).fold(Ok(()), Result::and)
}

fn uninstall_at(root: &str) -> Result<(), String> {
    uninstall_keys(root, registry::delete_tree)
        .map_err(|code| format!("Não foi possível remover o menu do botão direito (erro {code} do Windows)."))
}

/// Apaga a árvore antiga e regrava. Se uma gravação falhar, não deixa o menu pela metade.
fn install_at(root: &str, exe: &str) -> Result<(), String> {
    uninstall_at(root)?;
    for e in entries(root, exe) {
        if let Err(code) = registry::set(&e.key, e.name, &e.value) {
            if let Err(cleanup) = uninstall_at(root) {
                crate::diag_log(&cleanup);
            }
            return Err(format!("Não foi possível gravar o menu do botão direito (erro {code} do Windows)."));
        }
    }
    Ok(())
}

// ---------------- usado pelo app (registro real) ----------------

fn is_installed() -> bool {
    is_installed_at(ROOT)
}

fn install() -> Result<(), String> {
    let result = install_at(ROOT, &current_exe()?);
    registry::notify_shell();
    result
}

fn uninstall() -> Result<(), String> {
    let result = uninstall_at(ROOT);
    registry::notify_shell();
    result
}

/// No início do app: se o menu está instalado e o .exe mudou de lugar, regrava o caminho.
pub fn refresh_exe_path() -> Result<(), String> {
    if needs_refresh_at(ROOT, &current_exe()?) {
        install()?;
    }
    Ok(())
}

// ---------------- a chave das configurações ----------------

/// O que está ligado, para a interface.
#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum MenuState {
    Off,
    Registry,
    Extension,
    /// o menu saiu, mas o pacote ou o certificado dele continua na máquina
    RemovalPending,
}

fn state(extension: bool, registry: bool, leftovers: bool) -> MenuState {
    match (extension, registry) {
        (true, _) => MenuState::Extension,
        (false, true) => MenuState::Registry,
        (false, false) if leftovers => MenuState::RemovalPending,
        (false, false) => MenuState::Off,
    }
}

pub fn current_state() -> MenuState {
    let (extension, registry) = (menu_extension::is_active(), is_installed());
    // só vale a pena consultar as sobras com os dois menus desligados
    let leftovers = !extension && !registry && menu_extension::has_leftovers();
    state(extension, registry, leftovers)
}

/// O que a chave "Abrir com IA" pode ligar e desligar; os testes usam um de mentira.
pub trait Menus {
    fn extension_available(&self) -> bool;
    fn install_extension(&self) -> Result<(), String>;
    fn uninstall_extension(&self) -> Result<(), String>;
    fn install_registry(&self) -> Result<(), String>;
    fn uninstall_registry(&self) -> Result<(), String>;
}

/// Extensão e registro de verdade.
pub struct SystemMenus;

impl Menus for SystemMenus {
    fn extension_available(&self) -> bool {
        menu_extension::available()
    }
    fn install_extension(&self) -> Result<(), String> {
        menu_extension::install()
    }
    fn uninstall_extension(&self) -> Result<(), String> {
        menu_extension::uninstall()
    }
    fn install_registry(&self) -> Result<(), String> {
        install()
    }
    fn uninstall_registry(&self) -> Result<(), String> {
        uninstall()
    }
}

/// Liga a extensão (ou o registro, se ela não der) ou desliga os dois. Um `Err` ao ligar pode
/// ser só o aviso de que ficou o menu de registro.
pub fn set_menu(menus: &impl Menus, enabled: bool) -> Result<(), String> {
    if !enabled {
        let extension = menus.uninstall_extension();
        let registry = menus.uninstall_registry();
        return extension.and(registry);
    }
    if !menus.extension_available() {
        return menus.install_registry();
    }
    match menus.install_extension() {
        // com os dois, "Abrir com IA" apareceria duas vezes
        Ok(()) => menus.uninstall_registry(),
        Err(cause) => match menus.install_registry() {
            Ok(()) => Err(format!("{cause} O menu ficou em \"Mostrar mais opções\".")),
            Err(registry) => Err(format!("{cause} {registry}")),
        },
    }
}

// ---------------- registro do Windows ----------------

/// Acesso mínimo ao registro em `HKEY_CURRENT_USER`; os erros são códigos do Windows.
#[cfg(target_os = "windows")]
mod registry {
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        RegDeleteTreeW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
    };
    use windows_sys::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Grava um texto, criando a chave se preciso.
    pub fn set(key: &str, name: Option<&str>, value: &str) -> Result<(), u32> {
        let (key, name, data) = (wide(key), name.map(wide), wide(value));
        let name = name.as_ref().map_or(std::ptr::null(), |n| n.as_ptr());
        // SAFETY: strings UTF-16 terminadas em zero que vivem até o fim da chamada; o tamanho
        // em bytes é o do próprio buffer
        let code = unsafe {
            RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name, REG_SZ, data.as_ptr().cast(), (data.len() * 2) as u32)
        };
        if code == ERROR_SUCCESS { Ok(()) } else { Err(code) }
    }

    /// Lê um texto; `None` se a chave ou o valor não existem.
    pub fn get(key: &str, name: Option<&str>) -> Option<String> {
        let (key, name) = (wide(key), name.map(wide));
        let name = name.as_ref().map_or(std::ptr::null(), |n| n.as_ptr());
        let read = |data: *mut core::ffi::c_void, size: &mut u32| {
            // SAFETY: strings terminadas em zero; `data` é nulo (só pede o tamanho) ou um buffer
            // com pelo menos `size` bytes
            unsafe {
                RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name, RRF_RT_REG_SZ, std::ptr::null_mut(), data, size)
            }
        };
        let mut size = 0u32;
        if read(std::ptr::null_mut(), &mut size) != ERROR_SUCCESS {
            return None;
        }
        let mut data = vec![0u16; (size as usize).div_ceil(2)];
        if read(data.as_mut_ptr().cast(), &mut size) != ERROR_SUCCESS {
            return None;
        }
        data.truncate(size as usize / 2);
        while data.last() == Some(&0) {
            data.pop();
        }
        Some(String::from_utf16_lossy(&data))
    }

    /// Apaga a chave e tudo dentro dela; chave que não existe não é erro.
    pub fn delete_tree(key: &str) -> Result<(), u32> {
        let key = wide(key);
        // SAFETY: string UTF-16 terminada em zero que vive até o fim da chamada
        match unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) } {
            ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => Ok(()),
            code => Err(code),
        }
    }

    /// Avisa o Explorer de que as entradas mudaram.
    pub fn notify_shell() {
        // SAFETY: com SHCNE_ASSOCCHANGED e SHCNF_IDLIST os dois itens são nulos
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, std::ptr::null(), std::ptr::null()) }
    }
}

#[cfg(not(target_os = "windows"))]
mod registry {
    pub fn set(_key: &str, _name: Option<&str>, _value: &str) -> Result<(), u32> {
        // 50 = ERROR_NOT_SUPPORTED: o menu só existe no Windows
        Err(50)
    }
    pub fn get(_key: &str, _name: Option<&str>) -> Option<String> {
        None
    }
    pub fn delete_tree(_key: &str) -> Result<(), u32> {
        Ok(())
    }
    pub fn notify_shell() {}
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = r"C:\Apps & Cia\Claude + Codex Usage.exe";

    fn value<'a>(list: &'a [Entry], key: &str, name: Option<&str>) -> Option<&'a str> {
        list.iter().find(|e| e.key == key && e.name == name).map(|e| e.value.as_str())
    }

    #[test]
    fn builds_the_menu_under_the_three_bases() {
        let list = entries("Software", EXE);
        for base in [r"Directory\shell", r"Directory\Background\shell", r"Drive\shell"] {
            let menu = format!(r"Software\Classes\{base}\ClaudeCodexUsage");
            assert_eq!(value(&list, &menu, Some("MUIVerb")), Some("Abrir com IA"));
            assert_eq!(value(&list, &menu, Some("SubCommands")), Some(""));
            assert_eq!(value(&list, &menu, Some("Icon")), Some(format!("\"{EXE}\",0").as_str()));
            let claude = format!(r"{menu}\shell\01claude");
            assert_eq!(value(&list, &claude, Some("MUIVerb")), Some("Claude"));
            assert_eq!(value(&list, &claude, Some("Icon")), Some(format!("\"{EXE}\",0").as_str()));
            assert_eq!(
                value(&list, &format!(r"{claude}\command"), None),
                Some(format!(r#""{EXE}" --open-terminal claude "%V\.""#).as_str())
            );
            let code = format!(r"{menu}\shell\02claude-code");
            assert_eq!(value(&list, &code, Some("MUIVerb")), Some("Claude Code Mode"));
            let chrome = format!(r"{menu}\shell\03claude-chrome");
            assert_eq!(value(&list, &chrome, Some("MUIVerb")), Some("Claude Chrome"));
            assert_eq!(
                value(&list, &format!(r"{chrome}\command"), None),
                Some(format!(r#""{EXE}" --open-terminal claude-chrome "%V\.""#).as_str())
            );
            for (id, target, title) in [("04codex", "codex", "Codex"), ("05codex1", "codex1", "Codex 1"), ("07codex3", "codex3", "Codex 3")] {
                let item = format!(r"{menu}\shell\{id}");
                assert_eq!(value(&list, &item, Some("MUIVerb")), Some(title));
                let command = format!(r#""{EXE}" --open-terminal {target} "%V\.""#);
                assert_eq!(value(&list, &format!(r"{item}\command"), None), Some(command.as_str()));
            }
        }
    }

    /// Menus de mentira: anota o que foi pedido e falha onde o teste mandar.
    #[derive(Default)]
    struct Fake {
        calls: std::cell::RefCell<Vec<&'static str>>,
        available: bool,
        failing: &'static [&'static str],
    }

    impl Fake {
        fn run(&self, what: &'static str) -> Result<(), String> {
            self.calls.borrow_mut().push(what);
            if self.failing.contains(&what) { Err(format!("falhou: {what}.")) } else { Ok(()) }
        }
    }

    impl Menus for Fake {
        fn extension_available(&self) -> bool {
            self.available
        }
        fn install_extension(&self) -> Result<(), String> {
            self.run("+extensao")
        }
        fn uninstall_extension(&self) -> Result<(), String> {
            self.run("-extensao")
        }
        fn install_registry(&self) -> Result<(), String> {
            self.run("+registro")
        }
        fn uninstall_registry(&self) -> Result<(), String> {
            self.run("-registro")
        }
    }

    fn toggle(available: bool, failing: &'static [&'static str], enabled: bool) -> (Vec<&'static str>, Result<(), String>) {
        let fake = Fake { available, failing, ..Fake::default() };
        let result = set_menu(&fake, enabled);
        (fake.calls.into_inner(), result)
    }

    #[test]
    fn turning_on_prefers_the_extension_and_drops_the_registry_menu() {
        assert_eq!(toggle(true, &[], true), (vec!["+extensao", "-registro"], Ok(())));
        assert_eq!(toggle(false, &[], true), (vec!["+registro"], Ok(())));
    }

    #[test]
    fn a_failed_extension_falls_back_to_the_registry_and_warns() {
        let (calls, result) = toggle(true, &["+extensao"], true);
        assert_eq!(calls, ["+extensao", "+registro"]);
        let warning = result.unwrap_err();
        assert!(warning.starts_with("falhou: +extensao.") && warning.contains("Mostrar mais opções"), "{warning}");
        let (_, result) = toggle(true, &["+extensao", "+registro"], true);
        let error = result.unwrap_err();
        assert!(error.contains("+extensao") && error.contains("+registro"), "{error}");
    }

    #[test]
    fn turning_off_removes_both_even_if_one_fails() {
        assert_eq!(toggle(true, &[], false), (vec!["-extensao", "-registro"], Ok(())));
        let (calls, result) = toggle(false, &["-extensao"], false);
        assert_eq!(calls, ["-extensao", "-registro"]);
        assert_eq!(result, Err("falhou: -extensao.".into()));
    }

    #[test]
    fn state_shows_the_extension_over_the_registry() {
        assert_eq!(state(true, true, true), MenuState::Extension);
        assert_eq!(state(true, false, false), MenuState::Extension);
        assert_eq!(state(false, true, true), MenuState::Registry);
        assert_eq!(state(false, false, false), MenuState::Off);
        // desligado, mas o certificado (ou o pacote) continua: não é "desligado" de verdade
        assert_eq!(state(false, false, true), MenuState::RemovalPending);
        assert_eq!(serde_json::to_string(&MenuState::Registry).unwrap(), r#""registry""#);
        assert_eq!(serde_json::to_string(&MenuState::RemovalPending).unwrap(), r#""removal_pending""#);
    }

    #[test]
    fn removal_tries_the_three_bases_and_returns_the_first_error() {
        let calls = std::cell::RefCell::new(Vec::new());
        let result = uninstall_keys("Software", |key| {
            calls.borrow_mut().push(key.to_string());
            if calls.borrow().len() < 3 { Err(calls.borrow().len() as u32) } else { Ok(()) }
        });
        assert_eq!(result, Err(1));
        assert_eq!(calls.borrow().len(), 3);
    }

    /// Ida e volta no registro de verdade, numa base de teste apagada mesmo se o teste falhar.
    #[cfg(target_os = "windows")]
    #[test]
    fn registry_round_trip() {
        struct Cleanup(String);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = registry::delete_tree(&self.0);
            }
        }
        let root = format!(r"Software\ClaudeCodexUsageTest-{}", std::process::id());
        let _cleanup = Cleanup(root.clone());
        let menu = format!(r"{root}\Classes\Directory\Background\shell\ClaudeCodexUsage");
        let command = format!(r"{menu}\shell\01claude\command");

        assert!(!is_installed_at(&root));
        assert!(!needs_refresh_at(&root, EXE));
        install_at(&root, EXE).unwrap();
        assert!(is_installed_at(&root));
        assert_eq!(registry::get(&menu, Some("SubCommands")).as_deref(), Some(""));
        assert_eq!(registry::get(&command, None), Some(command_line(EXE, "claude")));
        assert!(!needs_refresh_at(&root, EXE));
        assert!(needs_refresh_at(&root, r"D:\outro\app.exe"));

        // basta uma base ter a chave para o menu contar como instalado (e ser regravado inteiro)
        registry::delete_tree(&format!(r"{root}\Classes\Directory\shell\ClaudeCodexUsage")).unwrap();
        assert!(is_installed_at(&root));
        assert!(needs_refresh_at(&root, EXE));

        // menu de uma versão antiga: faltam itens de hoje, e regravar apaga os que saíram
        install_at(&root, EXE).unwrap();
        registry::delete_tree(&format!(r"{menu}\shell\02claude-code")).unwrap();
        registry::set(&format!(r"{menu}\shell\02codex"), Some("MUIVerb"), "Codex").unwrap();
        assert!(needs_refresh_at(&root, EXE));
        install_at(&root, EXE).unwrap();
        assert_eq!(registry::get(&format!(r"{menu}\shell\02codex"), Some("MUIVerb")), None);

        uninstall_at(&root).unwrap();
        assert!(!is_installed_at(&root));
        assert_eq!(registry::get(&command, None), None);
        assert_eq!(registry::get(&menu, Some("MUIVerb")), None);
        uninstall_at(&root).unwrap();
    }
}
