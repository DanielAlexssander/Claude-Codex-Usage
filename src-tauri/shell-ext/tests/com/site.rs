//! Um "Explorer" de mentira: o site que o menu consulta quando não recebe a seleção (clique no
//! fundo de uma pasta). `IServiceProvider` → `IShellBrowser` → visão → `IFolderView` → pasta.
//! Também uma seleção vazia.

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use windows::core::{implement, IUnknown, Interface, Ref, Result, BOOL, GUID, PCWSTR};
use windows::Win32::Foundation::{E_NOINTERFACE, E_NOTIMPL, HWND, LPARAM, LRESULT, POINT, PROPERTYKEY, WPARAM};
use windows::Win32::System::Com::{IBindCtx, IPersist_Impl, IServiceProvider, IServiceProvider_Impl, IStream};
use windows::Win32::System::Ole::{IOleWindow_Impl, OLEMENUGROUPWIDTHS};
use windows::Win32::System::SystemServices::SFGAO_FLAGS;
use windows::Win32::UI::Controls::TBBUTTON;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::PropertiesSystem::GETPROPERTYSTOREFLAGS;
use windows::Win32::UI::Shell::{
    IEnumShellItems, IFolderView, IFolderView_Impl, ILCreateFromPathW, IPersistFolder2, IPersistFolder2_Impl,
    IPersistFolder_Impl, IShellBrowser, IShellBrowser_Impl, IShellItem, IShellItemArray, IShellItemArray_Impl,
    IShellView, SID_STopLevelBrowser, SIATTRIBFLAGS, _SVGIO,
};
use windows::Win32::UI::WindowsAndMessaging::{HMENU, MSG};

/// Site cuja janela mostra `folder`; sem pasta, não oferece o navegador.
pub fn explorer(folder: Option<PathBuf>) -> IUnknown {
    let site: IServiceProvider = Site { folder }.into();
    site.cast().expect("IUnknown")
}

pub fn empty_selection() -> IShellItemArray {
    NoItems.into()
}

#[implement(IServiceProvider)]
struct Site {
    folder: Option<PathBuf>,
}

impl IServiceProvider_Impl for Site_Impl {
    fn QueryService(&self, service: *const GUID, iid: *const GUID, object: *mut *mut c_void) -> Result<()> {
        // SAFETY: ponteiros do chamador, válidos durante a chamada
        let wanted = unsafe { *service } == SID_STopLevelBrowser;
        let Some(folder) = self.folder.clone().filter(|_| wanted) else { return Err(E_NOINTERFACE.into()) };
        let browser: IShellBrowser = Browser { folder }.into();
        // SAFETY: ponteiros do chamador; `query` soma a referência entregue
        unsafe { browser.query(iid, object) }.ok()
    }
}

#[implement(IShellBrowser)]
struct Browser {
    folder: PathBuf,
}

impl IOleWindow_Impl for Browser_Impl {
    fn GetWindow(&self) -> Result<HWND> {
        Err(E_NOTIMPL.into())
    }
    fn ContextSensitiveHelp(&self, _enter: BOOL) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}

impl IShellBrowser_Impl for Browser_Impl {
    fn InsertMenusSB(&self, _menu: HMENU, _widths: *mut OLEMENUGROUPWIDTHS) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn SetMenuSB(&self, _menu: HMENU, _res: isize, _window: HWND) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn RemoveMenusSB(&self, _menu: HMENU) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn SetStatusTextSB(&self, _text: &PCWSTR) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn EnableModelessSB(&self, _enable: BOOL) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn TranslateAcceleratorSB(&self, _message: *const MSG, _id: u16) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn BrowseObject(&self, _pidl: *const ITEMIDLIST, _flags: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn GetViewStateStream(&self, _mode: u32) -> Result<IStream> {
        Err(E_NOTIMPL.into())
    }
    fn GetControlWindow(&self, _id: u32) -> Result<HWND> {
        Err(E_NOTIMPL.into())
    }
    fn SendControlMsg(&self, _id: u32, _msg: u32, _w: WPARAM, _l: LPARAM, _result: *mut LRESULT) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn QueryActiveShellView(&self) -> Result<IShellView> {
        let view: IFolderView = View { folder: self.folder.clone() }.into();
        let view: IUnknown = view.cast()?;
        // SAFETY: a DLL só chama `QueryInterface` na visão, que todo objeto COM tem; os métodos
        // de `IShellView` nunca são usados
        Ok(unsafe { IShellView::from_raw(view.into_raw()) })
    }
    fn OnViewWindowActive(&self, _view: Ref<'_, IShellView>) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn SetToolbarItems(&self, _buttons: *const TBBUTTON, _count: u32, _flags: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}

#[implement(IFolderView)]
struct View {
    folder: PathBuf,
}

impl IFolderView_Impl for View_Impl {
    fn GetFolder(&self, iid: *const GUID, object: *mut *mut c_void) -> Result<()> {
        let folder: IPersistFolder2 = Folder { path: self.folder.clone() }.into();
        // SAFETY: ponteiros do chamador; `query` soma a referência entregue
        unsafe { folder.query(iid, object) }.ok()
    }
    fn GetCurrentViewMode(&self) -> Result<u32> {
        Err(E_NOTIMPL.into())
    }
    fn SetCurrentViewMode(&self, _mode: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Item(&self, _index: i32) -> Result<*mut ITEMIDLIST> {
        Err(E_NOTIMPL.into())
    }
    fn ItemCount(&self, _flags: &_SVGIO) -> Result<i32> {
        Err(E_NOTIMPL.into())
    }
    fn Items(&self, _flags: &_SVGIO, _iid: *const GUID, _object: *mut *mut c_void) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn GetSelectionMarkedItem(&self) -> Result<i32> {
        Err(E_NOTIMPL.into())
    }
    fn GetFocusedItem(&self) -> Result<i32> {
        Err(E_NOTIMPL.into())
    }
    fn GetItemPosition(&self, _pidl: *const ITEMIDLIST) -> Result<POINT> {
        Err(E_NOTIMPL.into())
    }
    fn GetSpacing(&self, _spacing: *mut POINT) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn GetDefaultSpacing(&self) -> Result<POINT> {
        Err(E_NOTIMPL.into())
    }
    fn GetAutoArrange(&self) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn SelectItem(&self, _index: i32, _flags: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn SelectAndPositionItems(&self, _count: u32, _pidls: *const *const ITEMIDLIST, _points: *const POINT, _flags: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}

#[implement(IPersistFolder2)]
struct Folder {
    path: PathBuf,
}

impl IPersist_Impl for Folder_Impl {
    fn GetClassID(&self) -> Result<GUID> {
        Err(E_NOTIMPL.into())
    }
}

impl IPersistFolder_Impl for Folder_Impl {
    fn Initialize(&self, _pidl: *const ITEMIDLIST) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}

impl IPersistFolder2_Impl for Folder_Impl {
    fn GetCurFolder(&self) -> Result<*mut ITEMIDLIST> {
        let path: Vec<u16> = self.path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        // SAFETY: caminho terminado em zero; o chamador libera a lista com `CoTaskMemFree`
        let pidl = unsafe { ILCreateFromPathW(PCWSTR(path.as_ptr())) };
        if pidl.is_null() { Err(E_NOINTERFACE.into()) } else { Ok(pidl) }
    }
}

#[implement(IShellItemArray)]
struct NoItems;

impl IShellItemArray_Impl for NoItems_Impl {
    fn GetCount(&self) -> Result<u32> {
        Ok(0)
    }
    fn GetItemAt(&self, _index: u32) -> Result<IShellItem> {
        Err(E_NOTIMPL.into())
    }
    fn BindToHandler(&self, _context: Ref<'_, IBindCtx>, _id: *const GUID, _iid: *const GUID, _object: *mut *mut c_void) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn GetPropertyStore(&self, _flags: GETPROPERTYSTOREFLAGS, _iid: *const GUID, _object: *mut *mut c_void) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn GetPropertyDescriptionList(&self, _key: *const PROPERTYKEY, _iid: *const GUID, _object: *mut *mut c_void) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn GetAttributes(&self, _flags: SIATTRIBFLAGS, _mask: SFGAO_FLAGS) -> Result<SFGAO_FLAGS> {
        Err(E_NOTIMPL.into())
    }
    fn EnumItems(&self) -> Result<IEnumShellItems> {
        Err(E_NOTIMPL.into())
    }
}
