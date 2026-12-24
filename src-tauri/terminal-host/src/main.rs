//! Ver `lib.rs`. Pelo nome do arquivo (`claude.exe`, `codex.exe`…) este programa é um comando
//! interceptado; com o nome próprio, é o host e os auxiliares dele.

#[cfg(windows)]
fn main() {
    std::process::exit(windows::run());
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Só funciona no Windows.");
    std::process::exit(1);
}

#[cfg(windows)]
mod windows {
    use std::ffi::OsString;
    use std::path::PathBuf;
    use terminal_host::protocol::{ATTACH_FLAG, HOST_FLAG};
    use terminal_host::{console, host, locate, shim};
    use windows_sys::Win32::System::LibraryLoader::{SetDefaultDllDirectories, LOAD_LIBRARY_SEARCH_SYSTEM32};

    pub fn run() -> i32 {
        // a pasta do projeto pode ter DLLs de qualquer origem: só as do sistema são carregadas
        // SAFETY: chamada sem ponteiros, antes de qualquer outra thread existir
        unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) };
        let mut args = std::env::args_os().skip(1);
        if let Some(name) = std::env::current_exe().ok().as_deref().and_then(locate::command_name) {
            return shim::run(name, args.collect());
        }
        let flag = args.next().unwrap_or_default();
        let rest: Vec<OsString> = args.collect();
        match (flag.to_str(), rest.split_first()) {
            (Some(HOST_FLAG), Some((program, rest))) => run_host(program.into(), rest.to_vec()),
            (Some(shim::EXEC_FLAG), Some((program, rest))) => {
                let program = PathBuf::from(program);
                // sem isto o título da janela seria o caminho deste executável
                program.file_stem().iter().for_each(|name| console::set_title(name));
                shim::direct(&program, rest)
            }
            (Some(ATTACH_FLAG), Some((pid, []))) => match pid.to_str().and_then(|p| p.parse().ok()) {
                Some(pid) => shim::attach(pid),
                None => 2,
            },
            _ => 2,
        }
    }

    fn run_host(program: PathBuf, args: Vec<OsString>) -> i32 {
        let Ok(dir) = std::env::current_dir() else { return 1 };
        let is_exe = program.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe"));
        let program = if is_exe {
            host::Program { exe: program, args, dir }
        } else {
            // `.cmd` e `.bat`: a biblioteca padrão do Rust monta a linha do `cmd` sem brechas
            let Ok(exe) = std::env::current_exe() else { return 1 };
            let args = [shim::EXEC_FLAG.into(), program.into_os_string()].into_iter().chain(args).collect();
            host::Program { exe, args, dir }
        };
        host::run(program).map_or(1, |()| 0)
    }
}
