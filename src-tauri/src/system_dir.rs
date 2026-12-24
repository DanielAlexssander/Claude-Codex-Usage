//! Pasta de sistema do Windows, para chamar os programas dele pelo caminho completo: pelo nome, um
//! executável com o mesmo nome ao lado do app ou na pasta aberta seria executado antes.

use std::path::PathBuf;

#[cfg(target_os = "windows")]
pub fn directory() -> PathBuf {
    use windows_sys::Win32::Foundation::MAX_PATH;
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

    let mut buffer = [0u16; MAX_PATH as usize];
    // SAFETY: o tamanho informado é o do próprio buffer
    let length = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), MAX_PATH) } as usize;
    match buffer.get(..length) {
        Some(path) if length > 0 => String::from_utf16_lossy(path).into(),
        _ => r"C:\Windows\System32".into(),
    }
}

#[cfg(not(target_os = "windows"))]
pub fn directory() -> PathBuf {
    PathBuf::new()
}

/// O `cmd.exe` do sistema.
#[cfg(target_os = "windows")]
pub fn cmd_path() -> PathBuf {
    directory().join("cmd.exe")
}
