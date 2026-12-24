//! Carrega a DLL compilada e fala com ela por COM, como o Explorer. Nada é registrado e nenhum
//! terminal é aberto: o "app" de mentira é uma cópia deste executável, que só grava os argumentos
//! que recebeu.

/// Faz o papel do app quando é chamado pelo menu.
fn record_arguments() -> std::io::Result<()> {
    let list: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    let out = std::env::current_exe()?.with_extension("args");
    let partial = out.with_extension("parcial");
    std::fs::write(&partial, list.join("\n"))?;
    std::fs::rename(partial, out)
}

#[cfg(windows)]
#[path = "com/site.rs"]
mod site;

fn main() {
    if std::env::args_os().any(|a| a == "--open-terminal") {
        record_arguments().expect("gravar os argumentos");
        return;
    }
    #[cfg(windows)]
    com::run();
}

#[cfg(windows)]
mod com {
    use crate::site;
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};
    use windows::core::{s, Interface, GUID, HRESULT, PCWSTR, PWSTR};
    use windows::Win32::Foundation::{CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, FreeLibrary, S_FALSE, S_OK};
    use windows::Win32::System::Com::{
        CoInitializeEx, CoTaskMemFree, IAgileObject, IClassFactory, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::System::Ole::IObjectWithSite;
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows::Win32::UI::Shell::{
        IEnumExplorerCommand, IExplorerCommand, IShellItem, IShellItemArray, SHCreateItemFromParsingName,
        SHCreateShellItemArrayFromShellItem, ECF_DEFAULT, ECF_HASSUBCOMMANDS, ECS_ENABLED, ECS_HIDDEN,
    };

    /// O mesmo do `AppxManifest.xml`.
    const CLSID: GUID = GUID::from_u128(0x415BA53C_CAF0_47B1_AEEA_3F99C76D40AC);

    type GetClassObject = unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut c_void) -> HRESULT;
    type CanUnloadNow = unsafe extern "system" fn() -> HRESULT;

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
    }

    /// Lê e libera um texto alocado pela DLL.
    fn take(text: windows::core::Result<PWSTR>) -> String {
        let text = text.expect("texto do comando");
        // SAFETY: texto terminado em zero, alocado com CoTaskMemAlloc pela DLL
        unsafe {
            let copy = text.to_string().expect("UTF-16 válido");
            CoTaskMemFree(Some(text.0 as *const c_void));
            copy
        }
    }

    fn title(command: &IExplorerCommand) -> String {
        // SAFETY: objeto COM vivo; sem seleção
        take(unsafe { command.GetTitle(None) })
    }

    fn state(command: &IExplorerCommand) -> u32 {
        // SAFETY: objeto COM vivo; sem seleção
        unsafe { command.GetState(None, false) }.expect("estado")
    }

    fn flags(command: &IExplorerCommand) -> u32 {
        // SAFETY: objeto COM vivo
        unsafe { command.GetFlags() }.expect("opções")
    }

    fn next(children: &IEnumExplorerCommand, count: usize) -> (Vec<IExplorerCommand>, HRESULT) {
        let mut slots: Vec<Option<IExplorerCommand>> = vec![None; count];
        let mut fetched = 0u32;
        // SAFETY: `slots` tem `count` posições e `fetched` é um u32 válido
        let code = unsafe { children.Next(&mut slots, Some(&mut fetched)) };
        (slots.into_iter().take(fetched as usize).flatten().collect(), code)
    }

    fn children(root: &IExplorerCommand) -> Vec<IExplorerCommand> {
        // SAFETY: objeto COM vivo
        let list = unsafe { root.EnumSubCommands() }.expect("submenu");
        next(&list, 16).0
    }

    fn titles(list: &[IExplorerCommand]) -> Vec<String> {
        list.iter().map(title).collect()
    }

    fn selection(folder: &Path) -> IShellItemArray {
        let path = wide(folder);
        // SAFETY: caminho terminado em zero que vive durante a chamada
        unsafe {
            let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None).expect("item");
            SHCreateShellItemArrayFromShellItem(&item).expect("seleção")
        }
    }

    fn wait_for(file: &Path) -> String {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !file.exists() {
            assert!(Instant::now() < deadline, "o app de mentira não foi executado");
            std::thread::sleep(Duration::from_millis(50));
        }
        std::fs::read_to_string(file).expect("ler os argumentos")
    }

    struct Dll {
        get_class_object: GetClassObject,
        can_unload_now: CanUnloadNow,
        module: windows::Win32::Foundation::HMODULE,
    }

    fn load(path: &Path) -> Dll {
        let name = wide(path);
        // SAFETY: caminho terminado em zero; os dois símbolos têm as assinaturas do COM
        unsafe {
            let module = LoadLibraryW(PCWSTR(name.as_ptr())).expect("carregar a DLL");
            let factory = GetProcAddress(module, s!("DllGetClassObject")).expect("DllGetClassObject");
            let unload = GetProcAddress(module, s!("DllCanUnloadNow")).expect("DllCanUnloadNow");
            Dll {
                get_class_object: std::mem::transmute::<unsafe extern "system" fn() -> isize, GetClassObject>(factory),
                can_unload_now: std::mem::transmute::<unsafe extern "system" fn() -> isize, CanUnloadNow>(unload),
                module,
            }
        }
    }

    impl Dll {
        fn class_object(&self, clsid: &GUID) -> (Option<IClassFactory>, HRESULT) {
            let mut raw = std::ptr::null_mut();
            // SAFETY: ponteiros válidos; `raw` recebe uma referência que passa a ser nossa
            unsafe {
                let code = (self.get_class_object)(clsid, &IClassFactory::IID, &mut raw);
                ((!raw.is_null()).then(|| IClassFactory::from_raw(raw)), code)
            }
        }

        fn unload_code(&self) -> HRESULT {
            // SAFETY: função exportada sem argumentos
            unsafe { (self.can_unload_now)() }
        }

        fn root(&self) -> IExplorerCommand {
            let factory = self.class_object(&CLSID).0.expect("fábrica");
            // SAFETY: fábrica viva; sem agregação
            unsafe { factory.CreateInstance(None) }.expect("comando raiz")
        }
    }

    /// Pasta de teste com espaço, `&`, `%` e acento; a DLL é uma cópia dentro dela.
    struct Sandbox {
        base: PathBuf,
        dll_dir: PathBuf,
        app: PathBuf,
        home: PathBuf,
        local: PathBuf,
    }

    impl Sandbox {
        fn new() -> Self {
            let base = std::env::temp_dir().join(format!("ccu menu & %t% ção {}", std::process::id()));
            let _ = std::fs::remove_dir_all(&base);
            let (dll_dir, home) = (base.join("menu"), base.join("home"));
            std::fs::create_dir_all(&dll_dir).unwrap();
            std::fs::create_dir_all(&home).unwrap();
            // `CCU_MENU_DLL` confere outra DLL, ex.: a de release que vai embutida no app
            let built = std::env::var_os("CCU_MENU_DLL")
                .map_or_else(|| std::env::current_exe().unwrap().with_file_name("claude_codex_menu.dll"), PathBuf::from);
            std::fs::copy(&built, dll_dir.join("claude_codex_menu.dll")).expect("DLL compilada");
            let app = base.join("Claude + Codex ação.exe");
            let local = base.join("local");
            Sandbox { base, dll_dir, app, home, local }
        }
    }

    fn check_factory(dll: &Dll) {
        let (factory, code) = dll.class_object(&GUID::from_u128(1));
        assert!(factory.is_none());
        assert_eq!(code, CLASS_E_CLASSNOTAVAILABLE);
        let root = dll.root();
        let factory = dll.class_object(&CLSID).0.unwrap();
        // SAFETY: fábrica viva; `root` como objeto externo pede agregação, que é recusada
        let aggregated: windows::core::Result<IExplorerCommand> = unsafe { factory.CreateInstance(&root) };
        assert_eq!(aggregated.unwrap_err().code(), CLASS_E_NOAGGREGATION);
    }

    fn check_hidden_without_the_app(dll: &Dll, sandbox: &Sandbox) {
        let root = dll.root();
        assert_eq!(title(&root), "Abrir com IA");
        assert_eq!(flags(&root), ECF_HASSUBCOMMANDS.0 as u32);
        assert_eq!(state(&root), ECS_HIDDEN.0 as u32, "sem app.txt");
        assert!(children(&root).iter().all(|c| state(c) == ECS_HIDDEN.0 as u32));
        std::fs::write(sandbox.dll_dir.join("app.txt"), sandbox.app.to_str().unwrap()).unwrap();
        assert_eq!(state(&root), ECS_HIDDEN.0 as u32, "app.txt aponta para um .exe que não existe");
    }

    const TITLES: [&str; 7] = ["Claude", "Claude Code Mode", "Claude Chrome", "Codex", "Codex 1", "Codex 2", "Codex 3"];

    fn check_menu(dll: &Dll, sandbox: &Sandbox) {
        let root = dll.root();
        assert_eq!(state(&root), ECS_ENABLED.0 as u32);
        // SAFETY: objeto COM vivo; sem seleção
        let icon = take(unsafe { root.GetIcon(None) });
        assert_eq!(icon, format!("{},0", sandbox.app.display()));
        let list = children(&root);
        assert_eq!(titles(&list), TITLES);
        for child in &list {
            assert_eq!(state(child), ECS_ENABLED.0 as u32);
            assert_eq!(flags(child), ECF_DEFAULT.0 as u32);
            // SAFETY: objeto COM vivo
            assert!(unsafe { child.EnumSubCommands() }.is_err());
        }
    }

    fn check_enumerator(dll: &Dll) {
        let root = dll.root();
        // SAFETY: objetos COM vivos
        unsafe {
            let list = root.EnumSubCommands().unwrap();
            let (first, code) = next(&list, 1);
            assert_eq!((titles(&first), code), (vec!["Claude".to_string()], S_OK));
            let copy = list.Clone().unwrap();
            let (rest, code) = next(&list, 9);
            assert_eq!(titles(&rest), TITLES[1..]);
            assert_eq!(code, S_FALSE);
            assert_eq!(titles(&next(&copy, 1).0), ["Claude Code Mode"], "a cópia guarda a posição");
            list.Reset().unwrap();
            list.Skip(6).unwrap();
            assert_eq!(titles(&next(&list, 1).0), ["Codex 3"]);
            assert_eq!(next(&list, 1).1, S_FALSE);
        }
    }

    fn check_invoke(dll: &Dll, sandbox: &Sandbox) {
        let folder = sandbox.base.join("projeto a & b %PATH% é");
        std::fs::create_dir_all(&folder).unwrap();
        let claude = children(&dll.root()).remove(0);
        // SAFETY: objetos COM vivos
        unsafe { claude.Invoke(&selection(&folder), None) }.expect("executar o item");
        let got = wait_for(&sandbox.app.with_extension("args"));
        assert_eq!(got, format!("--open-terminal\nclaude\n{}", folder.display()));
        // SAFETY: objeto COM vivo; sem seleção não há pasta para abrir
        assert!(unsafe { claude.Invoke(None, None) }.is_err());
    }

    /// Objetos de apartamento único: nada de se declarar livres de thread.
    fn check_not_agile(dll: &Dll) {
        let root = dll.root();
        assert!(root.cast::<IAgileObject>().is_err(), "comando");
        // SAFETY: objeto COM vivo
        let list = unsafe { root.EnumSubCommands() }.unwrap();
        assert!(list.cast::<IAgileObject>().is_err(), "enumerador");
    }

    fn log_lines(sandbox: &Sandbox) -> Vec<String> {
        let log = sandbox.local.join("com.claudeusage.widget").join("erro.log");
        std::fs::read_to_string(log).unwrap_or_default().lines().map(str::to_string).collect()
    }

    /// `[2026-01-02 03:04:05] mensagem`, o mesmo formato das linhas do app.
    fn assert_log_line(line: &str) {
        let shape: String = line.chars().take(22).map(|c| if c.is_ascii_digit() { '0' } else { c }).collect();
        assert_eq!(shape, "[0000-00-00 00:00:00] ", "{line}");
        assert!(line[22..].starts_with("menu do botão direito: "), "{line}");
    }

    /// O Explorer não mostra nada quando o clique falha: fica no `erro.log` do app.
    fn check_failures_are_logged(dll: &Dll, sandbox: &Sandbox) {
        let claude = children(&dll.root()).remove(0);
        assert!(log_lines(sandbox).is_empty());
        // SAFETY: objeto COM vivo; sem seleção e sem site não há pasta
        assert!(unsafe { claude.Invoke(None, None) }.is_err());
        assert_eq!(log_lines(sandbox).len(), 1);
        assert_log_line(&log_lines(sandbox)[0]);

        let broken = sandbox.base.join("nao-executa.exe");
        std::fs::write(&broken, "isto não é um programa").unwrap();
        std::fs::write(sandbox.dll_dir.join("app.txt"), broken.to_str().unwrap()).unwrap();
        // SAFETY: objetos COM vivos
        assert!(unsafe { claude.Invoke(&selection(&sandbox.base), None) }.is_err());
        let lines = log_lines(sandbox);
        assert_eq!(lines.len(), 2);
        assert_log_line(&lines[1]);
        assert!(lines[1].contains("nao-executa.exe"), "{}", lines[1]);
        std::fs::write(sandbox.dll_dir.join("app.txt"), sandbox.app.to_str().unwrap()).unwrap();
    }

    fn opened_folder(sandbox: &Sandbox, command: &IExplorerCommand, selected: Option<&IShellItemArray>) -> String {
        let record = sandbox.app.with_extension("args");
        let _ = std::fs::remove_file(&record);
        // SAFETY: objetos COM vivos
        unsafe { command.Invoke(selected, None) }.expect("executar o item");
        wait_for(&record)
    }

    fn set_site(command: &IExplorerCommand, site: Option<&windows::core::IUnknown>) {
        let object: IObjectWithSite = command.cast().expect("IObjectWithSite");
        // SAFETY: objetos COM vivos
        unsafe { object.SetSite(site) }.expect("guardar o site");
    }

    /// Sem seleção (nula ou vazia), a pasta vem da janela do Explorer.
    fn check_site(dll: &Dll, sandbox: &Sandbox) {
        let folder = sandbox.base.join("fundo da pasta & ç");
        std::fs::create_dir_all(&folder).unwrap();
        let expected = format!("--open-terminal\nclaude\n{}", folder.display());
        let explorer = site::explorer(Some(folder));
        let root = dll.root();
        set_site(&root, Some(&explorer));
        let object: IObjectWithSite = root.cast().unwrap();
        // SAFETY: objeto COM vivo
        let kept: windows::core::IUnknown = unsafe { object.GetSite() }.expect("devolver o site");
        assert_eq!(kept, explorer);
        // os itens do submenu recebem o site do comando raiz
        let claude = children(&root).remove(0);
        assert_eq!(opened_folder(sandbox, &claude, None), expected);
        assert_eq!(opened_folder(sandbox, &claude, Some(&site::empty_selection())), expected);
        // um site sem navegador dá erro, sem derrubar o processo
        set_site(&claude, Some(&site::explorer(None)));
        // SAFETY: objeto COM vivo
        assert!(unsafe { claude.Invoke(None, None) }.is_err());
        set_site(&claude, None);
        set_site(&root, None);
        // SAFETY: objeto COM vivo
        assert!(unsafe { object.GetSite::<windows::core::IUnknown>() }.is_err());
    }

    pub fn run() {
        let sandbox = Sandbox::new();
        std::env::set_var("USERPROFILE", &sandbox.home);
        std::env::set_var("LOCALAPPDATA", &sandbox.local);
        // SAFETY: primeira chamada COM desta thread
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok().expect("COM");
        let dll = load(&sandbox.dll_dir.join("claude_codex_menu.dll"));

        assert_eq!(dll.unload_code(), S_OK, "nada criado ainda");
        check_factory(&dll);
        check_hidden_without_the_app(&dll, &sandbox);
        std::fs::copy(std::env::current_exe().unwrap(), &sandbox.app).unwrap();
        check_menu(&dll, &sandbox);
        check_enumerator(&dll);
        check_invoke(&dll, &sandbox);
        check_not_agile(&dll);
        std::fs::remove_dir_all(&sandbox.local).ok();
        check_failures_are_logged(&dll, &sandbox);
        check_site(&dll, &sandbox);
        let alive = dll.root();
        assert_eq!(dll.unload_code(), S_FALSE, "há um objeto vivo");
        drop(alive);
        assert_eq!(dll.unload_code(), S_OK, "todos os objetos foram liberados");

        // SAFETY: nenhum objeto da DLL está vivo
        unsafe { FreeLibrary(dll.module) }.expect("descarregar a DLL");
        if let Err(e) = std::fs::remove_dir_all(&sandbox.base) {
            eprintln!("pasta de teste não apagada: {e}");
        }
        println!("test com: ok (DLL carregada, menu, submenu, ocultação, execução, site, registro de erro e descarga)");
    }
}
