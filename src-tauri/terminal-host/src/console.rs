//! O console da janela em que o comando foi digitado: modo cru, leitura de teclas e tamanho.

use crate::protocol::Size;
use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::AsRawHandle;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows_sys::Win32::System::Console::{
    GetConsoleMode, GetConsoleOutputCP, GetConsoleScreenBufferInfo, GetStdHandle, ReadConsoleW, SetConsoleCtrlHandler,
    SetConsoleMode, SetConsoleOutputCP, SetConsoleTitleW, CONSOLE_SCREEN_BUFFER_INFO, CTRL_BREAK_EVENT, CTRL_C_EVENT,
    DISABLE_NEWLINE_AUTO_RETURN, ENABLE_EXTENDED_FLAGS, ENABLE_PROCESSED_OUTPUT, ENABLE_QUICK_EDIT_MODE,
    ENABLE_VIRTUAL_TERMINAL_INPUT, ENABLE_VIRTUAL_TERMINAL_PROCESSING, ENABLE_WRAP_AT_EOL_OUTPUT, STD_INPUT_HANDLE,
    STD_OUTPUT_HANDLE,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

const UTF8: u32 = 65001;

fn mode(handle: HANDLE) -> Option<u32> {
    let mut mode = 0;
    // SAFETY: um handle inválido só faz a consulta falhar
    (unsafe { GetConsoleMode(handle, &mut mode) } != 0).then_some(mode)
}

/// Se a entrada e a saída são o console (e não um arquivo ou pipe).
pub fn is_interactive() -> bool {
    // SAFETY: consulta sem efeitos
    [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE].into_iter().all(|std| mode(unsafe { GetStdHandle(std) }).is_some())
}

/// Se este processo roda como administrador.
pub fn is_elevated() -> bool {
    let mut token: HANDLE = std::ptr::null_mut();
    let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
    let mut size = std::mem::size_of::<TOKEN_ELEVATION>() as u32;
    // SAFETY: destinos locais com o tamanho informado; o token é fechado uma vez
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let ok = GetTokenInformation(token, TokenElevation, (&raw mut elevation).cast(), size, &mut size);
        CloseHandle(token);
        ok != 0 && elevation.TokenIsElevated != 0
    }
}

/// Ctrl+C e Ctrl+Break são da CLI, não deste processo. O manipulador (ao contrário de "ignorar") não
/// é herdado pelos processos que ele abre.
pub fn leave_interrupts_to_the_child() {
    unsafe extern "system" fn handler(event: u32) -> i32 {
        matches!(event, CTRL_C_EVENT | CTRL_BREAK_EVENT) as i32
    }
    // SAFETY: a função vive enquanto o processo existir
    unsafe { SetConsoleCtrlHandler(Some(handler), 1) };
}

pub fn set_title(title: &OsStr) {
    let wide: Vec<u16> = title.encode_wide().chain(std::iter::once(0)).collect();
    // SAFETY: texto terminado em zero que vive durante a chamada
    unsafe { SetConsoleTitleW(wide.as_ptr()) };
}

/// O console em modo cru; volta ao que era quando sai de cena.
pub struct RawConsole {
    input: File,
    output: File,
    modes: (u32, u32),
    code_page: u32,
}

fn open(name: &str) -> io::Result<File> {
    OpenOptions::new().read(true).write(true).open(name)
}

impl RawConsole {
    pub fn enter() -> io::Result<Self> {
        let (input, output) = (open("CONIN$")?, open("CONOUT$")?);
        let (Some(old_in), Some(old_out)) = (mode(input.as_raw_handle()), mode(output.as_raw_handle())) else {
            return Err(io::Error::last_os_error());
        };
        // a seleção com o mouse continua como o usuário deixou
        let raw_in = ENABLE_VIRTUAL_TERMINAL_INPUT | (old_in & (ENABLE_EXTENDED_FLAGS | ENABLE_QUICK_EDIT_MODE));
        let raw_out = ENABLE_PROCESSED_OUTPUT
            | ENABLE_WRAP_AT_EOL_OUTPUT
            | ENABLE_VIRTUAL_TERMINAL_PROCESSING
            | DISABLE_NEWLINE_AUTO_RETURN;
        // SAFETY: handles abertos acima; as chamadas só mudam o modo deste console
        unsafe {
            let code_page = GetConsoleOutputCP();
            let console = RawConsole { input, output, modes: (old_in, old_out), code_page };
            // em caso de erro o `Drop` devolve o que já mudou
            if SetConsoleMode(console.output.as_raw_handle(), raw_out) == 0
                || SetConsoleMode(console.input.as_raw_handle(), raw_in) == 0
            {
                return Err(io::Error::last_os_error());
            }
            SetConsoleOutputCP(UTF8);
            Ok(console)
        }
    }

    pub fn writer(&self) -> io::Result<Writer> {
        Ok(Writer { output: self.output.try_clone()?, partial: Vec::new() })
    }

    pub fn reader(&self) -> io::Result<Reader> {
        Ok(Reader { input: self.input.try_clone()?, surrogate: None })
    }

    pub fn size(&self) -> Option<Size> {
        size_of(&self.output)
    }

    /// Outra referência ao console, para acompanhar o tamanho dele.
    pub fn output(&self) -> io::Result<File> {
        self.output.try_clone()
    }
}

/// Área visível (o buffer pode ter muito mais linhas).
pub fn size_of(output: &File) -> Option<Size> {
    // SAFETY: estrutura só de números, preenchida pela chamada
    let info = unsafe {
        let mut info: CONSOLE_SCREEN_BUFFER_INFO = std::mem::zeroed();
        if GetConsoleScreenBufferInfo(output.as_raw_handle(), &mut info) == 0 {
            return None;
        }
        info
    };
    let window = info.srWindow;
    let span = |from: i16, to: i16| u16::try_from(i32::from(to) - i32::from(from) + 1).unwrap_or(0);
    Some(Size { cols: span(window.Left, window.Right), rows: span(window.Top, window.Bottom) }.sane())
}

/// Linha do cursor dentro da área visível.
pub fn cursor_row(output: &File) -> u16 {
    // SAFETY: como em `size_of`
    unsafe {
        let mut info: CONSOLE_SCREEN_BUFFER_INFO = std::mem::zeroed();
        if GetConsoleScreenBufferInfo(output.as_raw_handle(), &mut info) == 0 {
            return 0;
        }
        u16::try_from(info.dwCursorPosition.Y - info.srWindow.Top).unwrap_or(0)
    }
}

impl Drop for RawConsole {
    fn drop(&mut self) {
        // SAFETY: os handles continuam abertos até o fim desta função
        unsafe {
            SetConsoleMode(self.input.as_raw_handle(), self.modes.0);
            SetConsoleMode(self.output.as_raw_handle(), self.modes.1);
            SetConsoleOutputCP(self.code_page);
        }
    }
}

/// Escreve no console sem partir um caractere no meio.
pub struct Writer {
    output: File,
    partial: Vec<u8>,
}

impl Writer {
    pub fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        let mut all = std::mem::take(&mut self.partial);
        all.extend_from_slice(bytes);
        self.partial = all.split_off(all.len() - incomplete_tail(&all));
        self.output.write_all(&all)
    }
}

/// Quantos bytes do fim são o começo de um caractere UTF-8 ainda incompleto.
fn incomplete_tail(bytes: &[u8]) -> usize {
    let from_end = |n: usize| bytes[bytes.len() - n];
    for n in 1..=bytes.len().min(3) {
        let needed = match from_end(n) {
            0xc0..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf7 => 4,
            0x80..=0xbf => continue,
            _ => return 0,
        };
        return if needed > n { n } else { 0 };
    }
    0
}

/// Lê as teclas já como sequências de terminal, em UTF-8.
pub struct Reader {
    input: File,
    surrogate: Option<u16>,
}

impl Reader {
    /// Bloqueia até haver teclas; `None` quando o console se foi.
    pub fn read(&mut self) -> Option<Vec<u8>> {
        let mut units = [0u16; 4096];
        let mut read = 0;
        // SAFETY: o buffer tem o tamanho informado e vive durante a chamada
        let ok = unsafe {
            ReadConsoleW(self.input.as_raw_handle(), units.as_mut_ptr().cast(), units.len() as u32, &mut read, std::ptr::null())
        };
        if ok == 0 {
            return None;
        }
        let mut all: Vec<u16> = self.surrogate.take().into_iter().chain(units[..read as usize].iter().copied()).collect();
        // metade de um caractere: a outra vem na próxima leitura
        if all.last().is_some_and(|u| (0xd800..0xdc00).contains(u)) {
            self.surrogate = all.pop();
        }
        Some(String::from_utf16_lossy(&all).into_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_character_is_never_cut_in_half() {
        for (text, cut, tail) in [("ação", 2, 1), ("日", 1, 1), ("日", 2, 2), ("🎉", 3, 3), ("ação", 3, 0), ("abc", 3, 0), ("", 0, 0)] {
            assert_eq!(incomplete_tail(&text.as_bytes()[..cut]), tail, "{text} até {cut}");
        }
    }
}
