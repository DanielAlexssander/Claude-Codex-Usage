//! O que o COM pede de uma DLL: a fábrica de objetos, as funções exportadas e a contagem que diz
//! quando ela pode ser descarregada.

use crate::command::{guard, Command};
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use windows::core::{implement, IUnknown, Interface, Ref, Result, BOOL, GUID, HRESULT};
use windows::Win32::Foundation::{
    CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_POINTER, S_FALSE, S_OK,
};
use windows::Win32::System::Com::{IClassFactory, IClassFactory_Impl};
use windows::Win32::UI::Shell::IExplorerCommand;

/// Classe do comando raiz; o mesmo valor está no `AppxManifest.xml`.
pub const CLSID: GUID = GUID::from_u128(0x415BA53C_CAF0_47B1_AEEA_3F99C76D40AC);

/// Objetos vivos mais os `LockServer`; em zero, a DLL pode sair da memória.
static ALIVE: AtomicUsize = AtomicUsize::new(0);

/// Cada objeto COM guarda um destes: conta ao nascer e ao ser liberado.
pub struct Alive(());

impl Alive {
    pub fn new() -> Self {
        ALIVE.fetch_add(1, Ordering::SeqCst);
        Alive(())
    }
}

impl Drop for Alive {
    fn drop(&mut self) {
        ALIVE.fetch_sub(1, Ordering::SeqCst);
    }
}

#[implement(IClassFactory)]
struct Factory {
    _alive: Alive,
}

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(&self, outer: Ref<'_, IUnknown>, iid: *const GUID, object: *mut *mut c_void) -> Result<()> {
        guard(|| {
            if iid.is_null() || object.is_null() {
                return Err(E_POINTER.into());
            }
            // SAFETY: `object` não é nulo e aponta para onde o chamador quer o resultado
            unsafe { object.write(std::ptr::null_mut()) };
            if outer.is_some() {
                return Err(CLASS_E_NOAGGREGATION.into());
            }
            let root: IExplorerCommand = Command::root().into();
            // SAFETY: ponteiros conferidos acima; `query` soma a referência que o chamador recebe
            unsafe { root.query(iid, object) }.ok()
        })
    }

    fn LockServer(&self, lock: BOOL) -> Result<()> {
        if lock.as_bool() {
            ALIVE.fetch_add(1, Ordering::SeqCst);
        } else {
            ALIVE.fetch_sub(1, Ordering::SeqCst);
        }
        Ok(())
    }
}

/// Entrega a fábrica do comando.
///
/// # Safety
/// Chamada pelo COM: os três ponteiros são nulos ou válidos.
#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(
    clsid: *const GUID,
    iid: *const GUID,
    object: *mut *mut c_void,
) -> HRESULT {
    if clsid.is_null() || iid.is_null() || object.is_null() {
        return E_POINTER;
    }
    // SAFETY: conferidos acima
    unsafe {
        object.write(std::ptr::null_mut());
        if *clsid != CLSID {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
    }
    let created = guard(|| {
        let factory: IClassFactory = Factory { _alive: Alive::new() }.into();
        // SAFETY: ponteiros conferidos; `query` soma a referência que o chamador recebe
        unsafe { factory.query(iid, object) }.ok()
    });
    created.map_or_else(|e| e.code(), |()| S_OK)
}

#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    if ALIVE.load(Ordering::SeqCst) == 0 {
        S_OK
    } else {
        S_FALSE
    }
}
