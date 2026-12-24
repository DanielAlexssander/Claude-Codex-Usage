//! Os objetos COM do menu: o comando raiz "Abrir com IA", os itens e o enumerador do submenu.
//!
//! O Explorer chama `GetTitle`/`GetIcon`/`GetState` ao abrir o menu: nada aqui usa a rede nem
//! espera outro processo.

use crate::launch::{self, Item};
use crate::log;
use crate::server::{Alive, CLSID};
use std::cell::{Cell, RefCell};
use std::ffi::{OsStr, OsString, c_void};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::OnceLock;
use windows::core::{implement, IUnknown, Interface, Ref, Result, BOOL, GUID, HRESULT, PCWSTR, PWSTR};
use windows::Win32::Foundation::{E_FAIL, E_NOTIMPL, E_POINTER, HMODULE, S_FALSE, S_OK};
use windows::Win32::System::Com::{CoTaskMemFree, IBindCtx, IServiceProvider};
use windows::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
    GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
};
use windows::Win32::System::Ole::{IObjectWithSite, IObjectWithSite_Impl};
use windows::Win32::UI::Shell::{
    IEnumExplorerCommand, IEnumExplorerCommand_Impl, IExplorerCommand, IExplorerCommand_Impl, IFolderView,
    IPersistFolder2, IShellBrowser, IShellItem, IShellItemArray, SHCreateItemFromIDList, SHStrDupW,
    SID_STopLevelBrowser, ECF_DEFAULT, ECF_HASSUBCOMMANDS, ECS_ENABLED, ECS_HIDDEN, SIGDN_FILESYSPATH,
};

const MENU_TITLE: &str = "Abrir com IA";
/// Maior caminho que o Windows aceita, em unidades UTF-16.
const MAX_PATH_UNITS: usize = 32_768;

/// Nenhum pânico atravessa a fronteira COM.
pub fn guard<T>(body: impl FnOnce() -> Result<T>) -> Result<T> {
    catch_unwind(AssertUnwindSafe(body)).unwrap_or_else(|_| Err(E_FAIL.into()))
}

/// Pasta desta DLL (e não a do processo que a carregou).
fn dll_dir() -> Option<&'static PathBuf> {
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    DIR.get_or_init(module_dir).as_ref()
}

fn module_dir() -> Option<PathBuf> {
    let mut module = HMODULE::default();
    let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    let address = PCWSTR(module_dir as fn() -> Option<PathBuf> as *const u16);
    // SAFETY: com FROM_ADDRESS o "nome" é um endereço dentro do módulo procurado; UNCHANGED_REFCOUNT
    // dispensa o FreeLibrary
    unsafe { GetModuleHandleExW(flags, address, &mut module) }.ok()?;
    let mut buffer = vec![0u16; MAX_PATH_UNITS];
    // SAFETY: `module` é o desta DLL e o tamanho informado é o do próprio buffer
    let length = unsafe { GetModuleFileNameW(Some(module), &mut buffer) } as usize;
    if length == 0 || length >= buffer.len() {
        return None;
    }
    PathBuf::from(OsString::from_wide(&buffer[..length])).parent().map(PathBuf::from)
}

fn app_exe() -> Option<PathBuf> {
    launch::app_exe(dll_dir()?)
}

/// Cópia do texto alocada com `CoTaskMemAlloc`, que o Explorer libera.
fn com_text(text: &OsStr) -> Result<PWSTR> {
    let wide: Vec<u16> = text.encode_wide().chain(std::iter::once(0)).collect();
    // SAFETY: texto UTF-16 terminado em zero que vive durante a chamada
    unsafe { SHStrDupW(PCWSTR(wide.as_ptr())) }
}

/// Pasta do clique: o primeiro item selecionado ou, sem seleção (fundo de uma pasta), a pasta
/// que a janela do Explorer está mostrando.
fn clicked_folder(selection: Ref<'_, IShellItemArray>, site: Option<&IUnknown>) -> Result<OsString> {
    // SAFETY: a seleção é um objeto COM vivo durante a chamada
    let selected = selection.as_ref().filter(|items| unsafe { items.GetCount() }.is_ok_and(|n| n > 0));
    let item = match selected {
        // SAFETY: idem; a contagem acima garante o primeiro item
        Some(items) => unsafe { items.GetItemAt(0) }?,
        None => shown_folder(site.ok_or(E_FAIL)?)?,
    };
    file_system_path(&item)
}

/// A pasta aberta na janela do Explorer, alcançada pelo site do comando.
fn shown_folder(site: &IUnknown) -> Result<IShellItem> {
    let services: IServiceProvider = site.cast()?;
    // SAFETY: objetos COM vivos; a lista devolvida por `GetCurFolder` é nossa e é liberada aqui
    unsafe {
        let browser: IShellBrowser = services.QueryService(&SID_STopLevelBrowser)?;
        let view: IFolderView = browser.QueryActiveShellView()?.cast()?;
        let folder: IPersistFolder2 = view.GetFolder()?;
        let pidl = folder.GetCurFolder()?;
        let item = SHCreateItemFromIDList(pidl);
        CoTaskMemFree(Some(pidl as *const c_void));
        item
    }
}

fn file_system_path(item: &IShellItem) -> Result<OsString> {
    // SAFETY: o texto devolvido é terminado em zero, copiado e liberado em seguida
    unsafe {
        let name = item.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = OsString::from_wide(name.as_wide());
        CoTaskMemFree(Some(name.0 as *const c_void));
        Ok(path)
    }
}

/// O comando raiz (`item` vazio) ou um item do submenu. O apartamento é STA.
#[implement(IExplorerCommand, IObjectWithSite, Agile = false)]
pub struct Command {
    item: Option<Item>,
    /// Quem está mostrando o menu; o Explorer informa por `SetSite`.
    site: RefCell<Option<IUnknown>>,
    _alive: Alive,
}

impl Command {
    pub fn root() -> Self {
        Command { item: None, site: RefCell::new(None), _alive: Alive::new() }
    }

    fn child(item: Item, site: Option<IUnknown>) -> Self {
        Command { item: Some(item), site: RefCell::new(site), _alive: Alive::new() }
    }

    fn title(&self) -> &'static str {
        self.item.map_or(MENU_TITLE, |item| item.title)
    }

    /// Abre o terminal pelo app e volta na hora. A falha fica no `erro.log`.
    fn open(&self, selection: Ref<'_, IShellItemArray>) -> Result<()> {
        let Some(item) = self.item else { return Err(E_NOTIMPL.into()) };
        self.launch(item, selection).map_err(|cause| {
            log::failure(&format!("não foi possível abrir {}: {cause}", item.title));
            E_FAIL.into()
        })
    }

    fn launch(&self, item: Item, selection: Ref<'_, IShellItemArray>) -> std::result::Result<(), String> {
        let site = self.site.borrow().clone();
        let folder = clicked_folder(selection, site.as_ref()).map_err(|e| format!("pasta não identificada: {e}"))?;
        let exe = app_exe().ok_or("o app não foi encontrado (app.txt)")?;
        let spawned = launch::command(&exe, item.target, &folder).spawn();
        spawned.map(drop).map_err(|e| format!("{}: {e}", exe.display()))
    }
}

impl IObjectWithSite_Impl for Command_Impl {
    fn SetSite(&self, site: Ref<'_, IUnknown>) -> Result<()> {
        guard(|| {
            // o anterior é solto depois do empréstimo: o `Release` dele pode chamar de volta
            drop(self.site.replace(site.cloned()));
            Ok(())
        })
    }

    fn GetSite(&self, iid: *const GUID, object: *mut *mut c_void) -> Result<()> {
        guard(|| {
            if iid.is_null() || object.is_null() {
                return Err(E_POINTER.into());
            }
            // SAFETY: `object` não é nulo e é do chamador
            unsafe { object.write(std::ptr::null_mut()) };
            let site = self.site.borrow().clone().ok_or(E_FAIL)?;
            // SAFETY: ponteiros conferidos; `query` soma a referência que o chamador recebe
            unsafe { site.query(iid, object) }.ok()
        })
    }
}

impl IExplorerCommand_Impl for Command_Impl {
    fn GetTitle(&self, _selection: Ref<'_, IShellItemArray>) -> Result<PWSTR> {
        guard(|| com_text(OsStr::new(self.title())))
    }

    /// O ícone do próprio .exe do app.
    fn GetIcon(&self, _selection: Ref<'_, IShellItemArray>) -> Result<PWSTR> {
        guard(|| {
            let mut icon = app_exe().ok_or(E_NOTIMPL)?.into_os_string();
            icon.push(",0");
            com_text(&icon)
        })
    }

    fn GetToolTip(&self, _selection: Ref<'_, IShellItemArray>) -> Result<PWSTR> {
        Err(E_NOTIMPL.into())
    }

    fn GetCanonicalName(&self) -> Result<GUID> {
        Ok(if self.item.is_none() { CLSID } else { GUID::zeroed() })
    }

    /// Sem o app (desinstalado ou movido), o menu some em vez de falhar ao clicar.
    fn GetState(&self, _selection: Ref<'_, IShellItemArray>, _ok_to_be_slow: BOOL) -> Result<u32> {
        guard(|| Ok(if app_exe().is_some() { ECS_ENABLED.0 } else { ECS_HIDDEN.0 } as u32))
    }

    fn Invoke(&self, selection: Ref<'_, IShellItemArray>, _context: Ref<'_, IBindCtx>) -> Result<()> {
        guard(|| self.open(selection))
    }

    fn GetFlags(&self) -> Result<u32> {
        Ok(if self.item.is_none() { ECF_HASSUBCOMMANDS.0 } else { ECF_DEFAULT.0 } as u32)
    }

    fn EnumSubCommands(&self) -> Result<IEnumExplorerCommand> {
        guard(|| {
            if self.item.is_some() {
                return Err(E_NOTIMPL.into());
            }
            let site = self.site.borrow().clone();
            Ok(Children::new(launch::ITEMS.to_vec(), 0, site).into())
        })
    }
}

/// Enumerador do submenu. Não se declara livre de thread (o apartamento é STA), então a posição
/// não precisa de trava.
#[implement(IEnumExplorerCommand, Agile = false)]
struct Children {
    items: Vec<Item>,
    position: Cell<usize>,
    site: Option<IUnknown>,
    _alive: Alive,
}

impl Children {
    fn new(items: Vec<Item>, position: usize, site: Option<IUnknown>) -> Self {
        Children { items, position: Cell::new(position), site, _alive: Alive::new() }
    }

    /// Escreve até `count` comandos em `slots` e devolve quantos foram.
    ///
    /// # Safety
    /// `slots` tem espaço para `count` ponteiros, possivelmente não inicializados.
    unsafe fn fill(&self, count: usize, slots: *mut Option<IExplorerCommand>) -> usize {
        let start = self.position.get();
        let mut written = 0;
        for item in self.items.iter().skip(start).take(count) {
            let command: IExplorerCommand = Command::child(*item, self.site.clone()).into();
            // SAFETY: `written < count`; `write` não descarta o lixo que estava na posição
            unsafe { slots.add(written).write(Some(command)) };
            written += 1;
        }
        self.position.set(start + written);
        written
    }
}

impl IEnumExplorerCommand_Impl for Children_Impl {
    fn Next(&self, count: u32, slots: *mut Option<IExplorerCommand>, fetched: *mut u32) -> HRESULT {
        // o COM só permite omitir `fetched` quando se pede um único item
        if slots.is_null() || (fetched.is_null() && count != 1) {
            return E_POINTER;
        }
        let written = guard(|| {
            // SAFETY: o chamador garante `count` posições em `slots`
            Ok(unsafe { self.fill(count as usize, slots) })
        });
        match written {
            Ok(written) => {
                if !fetched.is_null() {
                    // SAFETY: não é nulo e é do chamador
                    unsafe { fetched.write(written as u32) };
                }
                if written == count as usize { S_OK } else { S_FALSE }
            }
            Err(e) => e.code(),
        }
    }

    fn Skip(&self, count: u32) -> Result<()> {
        let position = self.position.get().saturating_add(count as usize);
        self.position.set(position.min(self.items.len()));
        Ok(())
    }

    fn Reset(&self) -> Result<()> {
        self.position.set(0);
        Ok(())
    }

    fn Clone(&self) -> Result<IEnumExplorerCommand> {
        guard(|| Ok(Children::new(self.items.clone(), self.position.get(), self.site.clone()).into()))
    }
}
