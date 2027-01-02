//! Leitura da tela visível dos terminais abertos e envio das teclas que o usuário digita na janela
//! "Agentes".
//!
//! Para ler o console de outro processo é preciso se acoplar a ele, e quem está acoplado morre
//! quando o console fecha. Por isso a leitura roda num processo auxiliar (este mesmo .exe com
//! `--console-snapshot`), que fica vivo atendendo pedidos: recebe no stdin uma lista JSON de pids
//! por linha (ou `{"pid", "keys"}`, para digitar) e devolve no stdout uma linha JSON por pid. Sai quando o stdin fecha. O lado do app
//! está em `screen_reader`. O conteúdo das telas e o que é digitado
//! nunca vão para log nem para disco.

use crate::console_input::KeyInput;
use serde::{Deserialize, Serialize};

pub const SNAPSHOT_FLAG: &str = "--console-snapshot";

/// Máximo de processos lidos de uma vez.
pub const MAX_PIDS: usize = 64;

/// Células de um pedido de leitura ao console (32 KB, dentro do limite de todas as versões do Windows).
#[cfg(any(target_os = "windows", test))]
const READ_CELLS: i16 = 8192;

/// Cor padrão do terminal (no lugar do índice 0–15 da paleta do console).
#[cfg(any(target_os = "windows", test))]
const DEFAULT_COLOR: i8 = -1;

/// (texto, cor do texto, cor do fundo); no JSON vira `[texto, fg, bg]`.
pub type ScreenRun = (String, i8, i8);

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct TerminalScreen {
    pub cols: u16,
    pub rows: u16,
    /// coluna e linha do cursor, se ele está visível nesta área
    #[serde(default)]
    pub cursor: Option<(u16, u16)>,
    pub lines: Vec<Vec<ScreenRun>>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ConsoleSnapshot {
    pub pid: u32,
    /// janela que mostra o terminal; `None` se não houver janela visível
    pub hwnd: Option<isize>,
    pub title: Option<String>,
    pub screen: Option<TerminalScreen>,
    /// resposta a um pedido de digitação: se o terminal aceitou as teclas
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub typed: Option<bool>,
    /// processos que dividem o console com este
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub processes: Vec<u32>,
}

/// O que o app pede ao auxiliar, uma linha JSON por pedido.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(untagged)]
pub enum Request {
    Read(Vec<u32>),
    Type { pid: u32, keys: Vec<KeyInput> },
}

/// Uma célula do console: unidade UTF-16 e atributos (`CHAR_INFO` sem depender do Windows).
#[cfg(any(target_os = "windows", test))]
#[derive(Clone, Copy)]
struct Cell {
    unit: u16,
    attr: u16,
}

/// Cores (texto, fundo) dos atributos, com o vídeo reverso aplicado e o padrão do console em -1.
#[cfg(any(target_os = "windows", test))]
fn colors(attr: u16) -> (i8, i8) {
    const REVERSE_VIDEO: u16 = 0x4000; // COMMON_LVB_REVERSE_VIDEO
    let (mut fg, mut bg) = ((attr & 0x0F) as i8, ((attr >> 4) & 0x0F) as i8);
    if attr & REVERSE_VIDEO != 0 {
        std::mem::swap(&mut fg, &mut bg);
    }
    (if fg == 7 { DEFAULT_COLOR } else { fg }, if bg == 0 { DEFAULT_COLOR } else { bg })
}

/// Junta as células de uma linha em trechos de mesma cor.
#[cfg(any(target_os = "windows", test))]
fn runs_from_cells(cells: &[Cell]) -> Vec<ScreenRun> {
    const TRAILING_BYTE: u16 = 0x0200; // COMMON_LVB_TRAILING_BYTE
    // agrupa ainda em UTF-16: um par substituto só vira caractere depois de reunido
    let mut groups: Vec<(Vec<u16>, (i8, i8))> = Vec::new();
    for cell in cells {
        // a segunda metade de um caractere largo repete o da primeira (ou traz o resto do par)
        if cell.attr & TRAILING_BYTE != 0 && !(0xDC00..=0xDFFF).contains(&cell.unit) {
            continue;
        }
        let unit = if cell.unit < 0x20 || cell.unit == 0x7F { u16::from(b' ') } else { cell.unit };
        let color = colors(cell.attr);
        match groups.last_mut() {
            Some((units, last)) if *last == color => units.push(unit),
            _ => groups.push((vec![unit], color)),
        }
    }
    trim_line_end(groups.into_iter().map(|(units, (fg, bg))| (String::from_utf16_lossy(&units), fg, bg)).collect())
}

/// Tira os espaços do fim da linha que estão sobre o fundo padrão (não mudam nada na tela).
#[cfg(any(target_os = "windows", test))]
fn trim_line_end(mut runs: Vec<ScreenRun>) -> Vec<ScreenRun> {
    while let Some((text, _, DEFAULT_COLOR)) = runs.last_mut() {
        text.truncate(text.trim_end_matches(' ').len());
        if !text.is_empty() {
            break;
        }
        runs.pop();
    }
    runs
}

/// Faixas (primeira linha, quantas) para ler a área em pedidos que caibam em `READ_CELLS`. Cada pedido
/// é uma ida ao console: um por linha custava três vezes mais.
#[cfg(any(target_os = "windows", test))]
fn row_blocks(top: i16, rows: i16, cols: i16) -> impl Iterator<Item = (i16, i16)> {
    let most = (READ_CELLS / cols.max(1)).max(1);
    (0..rows).step_by(most as usize).map(move |done| (top + done, most.min(rows - done)))
}

/// Um pedido; linha inválida não pede nada.
#[cfg(any(target_os = "windows", test))]
fn parse_request(line: &str) -> Request {
    // 0 é o processo ocioso; u32::MAX é ATTACH_PARENT_PROCESS
    let real = |pid: u32| pid != 0 && pid != u32::MAX;
    match serde_json::from_str(line) {
        Ok(Request::Read(pids)) => Request::Read(pids.into_iter().filter(|&pid| real(pid)).take(MAX_PIDS).collect()),
        Ok(Request::Type { pid, keys }) if real(pid) => Request::Type { pid, keys },
        _ => Request::Read(Vec::new()),
    }
}

/// Modo auxiliar (`--console-snapshot`): devolve o código de saída do processo.
#[cfg(target_os = "windows")]
pub fn run_helper() -> i32 {
    match win::serve() {
        Ok(()) => 0,
        Err(e) => {
            crate::diag_log(&format!("leitor de terminais: {e}"));
            1
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn run_helper() -> i32 {
    1
}

#[cfg(target_os = "windows")]
mod win {
    use super::{parse_request, row_blocks, runs_from_cells, Cell, ConsoleSnapshot, Request, ScreenRun, TerminalScreen};
    use crate::console_input::{strokes, KeyInput, Stroke};
    use std::fs::File;
    use std::io::{self, BufRead, BufReader, Write};
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::ptr::{null, null_mut};
    use std::sync::mpsc::{self, Receiver};
    use windows_sys::Win32::Foundation::{
        DuplicateHandle, DUPLICATE_SAME_ACCESS, FALSE, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE, TRUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
    use windows_sys::Win32::System::Console::{
        AttachConsole, FreeConsole, GetConsoleCursorInfo, GetConsoleScreenBufferInfo, GetConsoleTitleW,
        GetConsoleProcessList, GetConsoleWindow, GetStdHandle, ReadConsoleOutputW, SetConsoleCtrlHandler, SetStdHandle, WriteConsoleInputW,
        CHAR_INFO, CONSOLE_CURSOR_INFO, CONSOLE_SCREEN_BUFFER_INFO, COORD, INPUT_RECORD, INPUT_RECORD_0, KEY_EVENT,
        KEY_EVENT_RECORD, KEY_EVENT_RECORD_0, SMALL_RECT, STD_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MapVirtualKeyW, MAPVK_VK_TO_VSC};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetAncestor, IsWindowVisible, GA_ROOTOWNER};

    const MAX_COLS: i16 = 400;
    const MAX_ROWS: i16 = 200;
    const TITLE_UNITS: usize = 1024;
    const MAX_CONSOLE_PROCESSES: usize = 256;

    /// Atende os pedidos até o stdin fechar.
    pub(super) fn serve() -> io::Result<()> {
        // duplicados antes do primeiro AttachConsole, que pode trocar os handles padrão
        let input = duplicate_std(STD_INPUT_HANDLE)?;
        let mut out = duplicate_std(STD_OUTPUT_HANDLE)?;
        // SAFETY: deixa o processo sem entrada padrão. Com uma leitura pendente no pipe, qualquer
        // consulta ao mesmo handle (o `AttachConsole` faz) ficaria bloqueada.
        unsafe { SetStdHandle(STD_INPUT_HANDLE, null_mut()) };
        for request in listen(input) {
            match request {
                Request::Read(pids) => {
                    for pid in pids {
                        reply(&mut out, &read_terminal(pid))?;
                    }
                }
                Request::Type { pid, keys } => reply(&mut out, &type_into(pid, &keys))?,
            }
        }
        Ok(())
    }

    fn reply(out: &mut File, snapshot: &ConsoleSnapshot) -> io::Result<()> {
        let mut line = serde_json::to_vec(snapshot)?;
        line.push(b'\n');
        out.write_all(&line)
    }

    /// Lê os pedidos numa thread própria. Stdin fechado (o app saiu ou quer encerrar) derruba o
    /// processo dali mesmo, ainda que a thread principal esteja presa numa chamada ao console:
    /// o auxiliar nunca fica órfão.
    fn listen(input: File) -> Receiver<Request> {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(input).lines() {
                let Ok(line) = line else { break };
                if tx.send(parse_request(&line)).is_err() {
                    break;
                }
            }
            std::process::exit(0);
        });
        rx
    }

    fn duplicate_std(which: STD_HANDLE) -> io::Result<File> {
        // SAFETY: consulta sem ponteiros.
        let handle = unsafe { GetStdHandle(which) };
        // INVALID_HANDLE_VALUE também é o pseudo-handle do processo: não pode ser duplicado
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::new(io::ErrorKind::NotFound, "sem entrada ou saída padrão"));
        }
        let mut copy: HANDLE = null_mut();
        // SAFETY: `handle` foi conferido e `copy` é um destino válido para o novo handle.
        let ok = unsafe {
            let process = GetCurrentProcess();
            DuplicateHandle(process, handle, process, &mut copy, 0, FALSE, DUPLICATE_SAME_ACCESS)
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: handle recém-duplicado, com um único dono (o `File` fecha ao sair de escopo).
        Ok(unsafe { File::from_raw_handle(copy) })
    }

    /// Roda `body` acoplado ao console do processo; `None` se não deu para acoplar.
    fn attached<T>(pid: u32, body: impl FnOnce() -> T) -> Option<T> {
        // SAFETY: solta o console atual (se houver) e acopla ao do processo; não há ponteiros.
        let attached = unsafe {
            FreeConsole();
            AttachConsole(pid)
        };
        if attached == 0 {
            return None;
        }
        // SAFETY: sem rotina e com TRUE, só faz este processo ignorar Ctrl+C.
        unsafe { SetConsoleCtrlHandler(None, TRUE) };
        let result = body();
        // SAFETY: desacopla do console.
        unsafe { FreeConsole() };
        Some(result)
    }

    fn read_terminal(pid: u32) -> ConsoleSnapshot {
        let read = attached(pid, || (terminal_window(), console_title(), visible_screen(), console_processes()));
        let (hwnd, title, screen, processes) = read.unwrap_or_default();
        ConsoleSnapshot { pid, hwnd, title, screen, typed: None, processes }
    }

    fn type_into(pid: u32, keys: &[KeyInput]) -> ConsoleSnapshot {
        let typed = attached(pid, || write_input(&strokes(keys))).unwrap_or(false);
        ConsoleSnapshot { pid, hwnd: None, title: None, screen: None, typed: Some(typed), processes: vec![] }
    }

    fn write_input(strokes: &[Stroke]) -> bool {
        /// o console recebe em partes: um pedido enorme de uma vez falha
        const CHUNK: usize = 512;
        let Some(input) = open_console("CONIN$") else { return false };
        let records: Vec<INPUT_RECORD> = strokes.iter().flat_map(|s| [record(s, TRUE), record(s, FALSE)]).collect();
        records.chunks(CHUNK).all(|part| {
            let mut written = 0u32;
            // SAFETY: handle aberto acima; ponteiro e tamanho são os da própria fatia.
            let ok = unsafe { WriteConsoleInputW(input.as_raw_handle(), part.as_ptr(), part.len() as u32, &mut written) };
            ok != 0 && written as usize == part.len()
        })
    }

    fn record(stroke: &Stroke, down: i32) -> INPUT_RECORD {
        // SAFETY: consulta sem ponteiros.
        let scan = unsafe { MapVirtualKeyW(stroke.vk.into(), MAPVK_VK_TO_VSC) } as u16;
        let event = KEY_EVENT_RECORD {
            bKeyDown: down,
            wRepeatCount: 1,
            wVirtualKeyCode: stroke.vk,
            wVirtualScanCode: scan,
            uChar: KEY_EVENT_RECORD_0 { UnicodeChar: stroke.unit },
            dwControlKeyState: stroke.state,
        };
        INPUT_RECORD { EventType: KEY_EVENT as u16, Event: INPUT_RECORD_0 { KeyEvent: event } }
    }

    /// Janela em que o terminal aparece (no Windows Terminal, a dona da janela do console).
    fn terminal_window() -> Option<isize> {
        // SAFETY: consultas sem ponteiros; o HWND nulo é tratado antes de ser usado.
        unsafe {
            let console = GetConsoleWindow();
            if console.is_null() {
                return None;
            }
            let owner = GetAncestor(console, GA_ROOTOWNER);
            (!owner.is_null() && IsWindowVisible(owner) != 0).then_some(owner as isize)
        }
    }

    fn console_processes() -> Vec<u32> {
        let mut pids = [0u32; MAX_CONSOLE_PROCESSES];
        // SAFETY: o tamanho informado é o do próprio vetor.
        let count = unsafe { GetConsoleProcessList(pids.as_mut_ptr(), pids.len() as u32) } as usize;
        // com mais processos do que cabe, nada é escrito
        let own = std::process::id();
        pids.get(..count).unwrap_or_default().iter().copied().filter(|&pid| pid != own).collect()
    }

    fn console_title() -> Option<String> {
        let mut buf = [0u16; TITLE_UNITS];
        // SAFETY: o buffer tem o tamanho informado.
        let len = unsafe { GetConsoleTitleW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
        (len > 0).then(|| String::from_utf16_lossy(&buf[..len.min(buf.len())]))
    }

    /// `CONIN$` ou `CONOUT$` do console acoplado.
    fn open_console(name: &str) -> Option<OwnedHandle> {
        let name: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: nome terminado em zero; os ponteiros nulos são parâmetros opcionais.
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return None;
        }
        // SAFETY: handle válido recém-aberto, com um único dono (fechado no drop).
        Some(unsafe { OwnedHandle::from_raw_handle(handle) })
    }

    /// Área visível do console, lida em blocos (`ReadConsoleOutputW` limita cada chamada).
    fn visible_screen() -> Option<TerminalScreen> {
        let console = open_console("CONOUT$")?;
        let handle = console.as_raw_handle();
        // SAFETY: a estrutura só tem inteiros; zero é um valor válido.
        let mut info: CONSOLE_SCREEN_BUFFER_INFO = unsafe { std::mem::zeroed() };
        // SAFETY: handle aberto acima e destino válido.
        if unsafe { GetConsoleScreenBufferInfo(handle, &mut info) } == 0 {
            return None;
        }
        let window = info.srWindow;
        let cols = (window.Right - window.Left + 1).clamp(0, MAX_COLS);
        let rows = (window.Bottom - window.Top + 1).clamp(0, MAX_ROWS);
        // passando do limite, ficam as linhas de baixo (onde está o andamento)
        let top = window.Bottom - rows + 1;
        let mut lines = Vec::with_capacity(rows as usize);
        for (first, count) in row_blocks(top, rows, cols) {
            lines.extend(read_rows(handle, window.Left, first, cols, count)?);
        }
        let (x, y) = (info.dwCursorPosition.X - window.Left, info.dwCursorPosition.Y - top);
        let inside = (0..cols).contains(&x) && (0..rows).contains(&y);
        let cursor = (inside && cursor_visible(handle)).then_some((x as u16, y as u16));
        Some(TerminalScreen { cols: cols as u16, rows: rows as u16, cursor, lines })
    }

    fn cursor_visible(console: HANDLE) -> bool {
        let mut info = CONSOLE_CURSOR_INFO { dwSize: 0, bVisible: FALSE };
        // SAFETY: handle aberto por quem chama e destino válido.
        unsafe { GetConsoleCursorInfo(console, &mut info) != 0 && info.bVisible != 0 }
    }

    fn read_rows(console: HANDLE, left: i16, y: i16, cols: i16, rows: i16) -> Option<Vec<Vec<ScreenRun>>> {
        let width = cols as usize;
        // SAFETY: CHAR_INFO só tem inteiros; zero é um valor válido.
        let mut buf: Vec<CHAR_INFO> = vec![unsafe { std::mem::zeroed() }; width * rows as usize];
        let mut region = SMALL_RECT { Left: left, Top: y, Right: left + cols - 1, Bottom: y + rows - 1 };
        let size = COORD { X: cols, Y: rows };
        // SAFETY: o buffer tem cols × rows células, o tamanho informado.
        let ok = unsafe { ReadConsoleOutputW(console, buf.as_mut_ptr(), size, COORD { X: 0, Y: 0 }, &mut region) };
        if ok == 0 {
            return None;
        }
        Some((0..rows as usize).map(|row| row_runs(&buf[row * width..][..width])).collect())
    }

    fn row_runs(row: &[CHAR_INFO]) -> Vec<ScreenRun> {
        let cells: Vec<Cell> = row
            .iter()
            // SAFETY: a versão W preenche a variante UnicodeChar da união.
            .map(|c| Cell { unit: unsafe { c.Char.UnicodeChar }, attr: c.Attributes })
            .collect();
        runs_from_cells(&cells)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const HELPER_VAR: &str = "CCU_TEST_SCREEN_HELPER";

    /// O auxiliar das telas é o próprio executável dos testes: o app compilado não é aberto.
    #[cfg(windows)]
    pub(crate) fn test_helper() -> std::io::Result<crate::screen_reader::HelperProcess> {
        let mut cmd = std::process::Command::new(std::env::current_exe()?);
        cmd.args(["console::tests::serve_as_screen_helper", "--exact", "--ignored", "--nocapture"]);
        cmd.env(HELPER_VAR, "1");
        crate::screen_reader::HelperProcess::spawn(cmd)
    }

    #[test]
    #[ignore = "só serve de auxiliar para outros testes"]
    fn serve_as_screen_helper() {
        if std::env::var_os(HELPER_VAR).is_some() {
            std::process::exit(run_helper());
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_big_screen_is_read_whole_and_in_order() {
        use crate::screen_reader::ScreenReader;
        use std::os::windows::process::CommandExt;
        use std::time::{Duration, Instant};
        // 200 × 60 são 12000 células: mais de um pedido ao console
        let script = "mode con cols=200 lines=60 >nul & (for /L %i in (1,1,55) do @echo linha-%i) >CON";
        let mut console = std::process::Command::new(crate::system_dir::cmd_path())
            .raw_arg(format!("/D /Q /K \"{script}\""))
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .creation_flags(0x0800_0000)
            .spawn()
            .unwrap();
        let (mut reader, start) = (ScreenReader::default(), Instant::now());
        let screen = loop {
            let round = reader.read(&[console.id()], Instant::now(), test_helper);
            let screen = round.snapshots.into_iter().find_map(|s| s.screen);
            let done = screen.as_ref().is_some_and(|s| s.lines.iter().flatten().any(|run| run.0.contains("linha-55")));
            if done || start.elapsed() > Duration::from_secs(20) {
                break screen;
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        let _ = console.kill();
        let _ = console.wait();

        let screen = screen.expect("a tela do console de teste");
        assert_eq!(screen.lines.len(), usize::from(screen.rows));
        let numbers: Vec<usize> = screen
            .lines
            .iter()
            .filter_map(|runs| runs.iter().map(|r| r.0.as_str()).collect::<String>().strip_prefix("linha-")?.parse().ok())
            .collect();
        // numa máquina que não comporta a janela pedida, ficam só as últimas
        let first = *numbers.first().expect("as linhas escritas");
        assert_eq!(numbers, (first..=55).collect::<Vec<_>>());
        assert!(numbers.len() >= usize::from(screen.rows).saturating_sub(5).min(55));
        // num console pequeno a tela cabe num pedido só e a leitura em vários blocos fica sem teste: só o
        // CI, que não tem monitor, pode passar assim
        if row_blocks(0, screen.rows as i16, screen.cols as i16).count() < 2 {
            let size = format!("console de {}x{}: a leitura em vários blocos não foi testada", screen.cols, screen.rows);
            assert!(std::env::var_os("CI").is_some(), "{size}");
            // direto no stderr, que o `cargo test` não esconde
            let _ = std::io::Write::write_all(&mut std::io::stderr(), format!("AVISO: {size}\n").as_bytes());
        }
    }

    const TRAILING: u16 = 0x0200;
    const LEADING: u16 = 0x0100;
    const REVERSE: u16 = 0x4000;
    const DEFAULT: u16 = 0x07;

    fn cells(text: &str, attr: u16) -> Vec<Cell> {
        text.encode_utf16().map(|unit| Cell { unit, attr }).collect()
    }

    fn run(text: &str, fg: i8, bg: i8) -> ScreenRun {
        (text.to_string(), fg, bg)
    }

    #[test]
    fn the_rows_are_asked_in_as_few_blocks_as_fit_one_request() {
        let blocks = |top, rows, cols| row_blocks(top, rows, cols).collect::<Vec<_>>();
        assert_eq!(blocks(100, 31, 120), [(100, 31)], "uma tela comum vai num pedido só");
        assert_eq!(blocks(5, 60, 200), [(5, 40), (45, 20)]);
        assert_eq!(blocks(0, 200, 400).iter().map(|b| b.1).sum::<i16>(), 200);
        assert!(blocks(0, 200, 400).iter().all(|&(_, rows)| i32::from(rows) * 400 <= i32::from(READ_CELLS)));
        assert!(blocks(0, 0, 80).is_empty());
        assert_eq!(blocks(0, 3, 0), [(0, 3)], "sem colunas não há o que limitar");
    }

    #[test]
    fn joins_cells_with_the_same_color_and_maps_defaults() {
        let line = [cells("ab", DEFAULT), cells("cd", 0x0A), cells("ef", 0x1F)].concat();
        assert_eq!(runs_from_cells(&line), [run("ab", -1, -1), run("cd", 10, -1), run("ef", 15, 1)]);
    }

    #[test]
    fn drops_the_trailing_half_of_wide_characters() {
        let mut line = vec![
            Cell { unit: '漢' as u16, attr: DEFAULT | LEADING },
            Cell { unit: '漢' as u16, attr: DEFAULT | TRAILING },
        ];
        line.extend(cells("x", DEFAULT));
        assert_eq!(runs_from_cells(&line), [run("漢x", -1, -1)]);
    }

    #[test]
    fn keeps_surrogate_pairs_split_between_the_two_halves() {
        let units: Vec<u16> = "🚀".encode_utf16().collect();
        let line = [
            Cell { unit: units[0], attr: DEFAULT | LEADING },
            Cell { unit: units[1], attr: DEFAULT | TRAILING },
        ];
        assert_eq!(runs_from_cells(&line), [run("🚀", -1, -1)]);
    }

    #[test]
    fn applies_reverse_video_before_mapping_defaults() {
        let line = [cells("a", DEFAULT | REVERSE), cells("b", 0x70 | REVERSE)].concat();
        assert_eq!(runs_from_cells(&line), [run("a", 0, 7), run("b", -1, -1)]);
    }

    #[test]
    fn trims_trailing_spaces_only_on_the_default_background() {
        let line = [cells("oi  ", DEFAULT), cells("   ", 0x0A)].concat();
        assert_eq!(runs_from_cells(&line), [run("oi", -1, -1)]);
        let line = [cells("oi", DEFAULT), cells("  ", 0x10 | DEFAULT), cells("  ", DEFAULT)].concat();
        assert_eq!(runs_from_cells(&line), [run("oi", -1, -1), run("  ", -1, 1)]);
        assert!(runs_from_cells(&cells("     ", DEFAULT)).is_empty());
    }

    #[test]
    fn blank_and_control_cells_become_spaces() {
        let line = [Cell { unit: 'a' as u16, attr: DEFAULT }, Cell { unit: 0, attr: DEFAULT }, Cell { unit: 'b' as u16, attr: DEFAULT }];
        assert_eq!(runs_from_cells(&line), [run("a b", -1, -1)]);
    }

    #[test]
    fn helper_json_round_trips() {
        let list = vec![
            ConsoleSnapshot {
                pid: 10,
                hwnd: Some(0x1234),
                title: Some("título".into()),
                screen: Some(TerminalScreen { cols: 80, rows: 2, cursor: Some((3, 0)), lines: vec![vec![run("olá", 10, -1)], vec![]] }),
                typed: None,
                processes: vec![10, 12],
            },
            ConsoleSnapshot { pid: 11, hwnd: None, title: None, screen: None, typed: Some(true), processes: vec![] },
        ];
        let json = serde_json::to_string(&list).unwrap();
        assert!(json.contains(r#"["olá",10,-1]"#), "trecho deve sair como lista: {json}");
        assert!(json.contains(r#""screen":null"#));
        assert_eq!(serde_json::from_str::<Vec<ConsoleSnapshot>>(&json).unwrap(), list);
    }

    #[test]
    fn requests_ignore_invalid_values_and_respect_the_limit() {
        // 0 é o processo ocioso e u32::MAX é ATTACH_PARENT_PROCESS
        let nothing = Request::Read(vec![]);
        assert_eq!(parse_request("[5,0,4294967295,7]"), Request::Read(vec![5, 7]));
        for garbage in ["", "x", "[-1]", "{\"pid\":1}", r#"{"pid":0,"keys":[]}"#, r#"{"pid":4294967295,"keys":[]}"#] {
            assert_eq!(parse_request(garbage), nothing, "{garbage}");
        }
        let many = serde_json::to_string(&(1..200).collect::<Vec<u32>>()).unwrap();
        assert_eq!(parse_request(&many), Request::Read((1..=MAX_PIDS as u32).collect()));
    }

    #[test]
    fn typing_requests_round_trip() {
        let request = Request::Type { pid: 9, keys: vec![KeyInput::Text { text: "oi".into() }] };
        let line = serde_json::to_string(&request).unwrap();
        assert_eq!(line, r#"{"pid":9,"keys":[{"text":"oi"}]}"#);
        assert_eq!(parse_request(&line), request);
        assert_eq!(serde_json::to_string(&Request::Read(vec![1, 2])).unwrap(), "[1,2]");
    }
}
