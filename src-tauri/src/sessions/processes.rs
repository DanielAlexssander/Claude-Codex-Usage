//! Os processos do sistema, com o que interessa deles para achar os terminais.

use super::{is_claude_name, is_codex_name, ProcInfo, CODE_MODE_VAR};
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use sysinfo::{Pid, Process, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use terminal_host::protocol::HOST_EXE;

/// Linha de comando e ambiente são os de quando o processo abriu: no Windows, lidos uma vez só (uma
/// leitura que falha deixa o campo vazio e é tentada de novo). O `System` mantém o processo aberto, então
/// o pid não passa para outro enquanto o dado está guardado. Fora do Windows um `exec` troca os dois sem
/// trocar o pid.
pub(super) const LAUNCH_DATA: UpdateKind = if cfg!(windows) { UpdateKind::OnlyIfNotSet } else { UpdateKind::Always };

fn process_name(proc: &Process) -> String {
    proc.name().to_string_lossy().to_lowercase()
}

/// Do ambiente do processo só saem as variáveis pedidas aqui; o resto é descartado.
pub(super) fn variable(environ: &[OsString], name: &str) -> Option<String> {
    environ.iter().find_map(|var| {
        let var = var.to_string_lossy();
        let (key, value) = var.split_once('=')?;
        key.eq_ignore_ascii_case(name).then(|| value.to_string())
    })
}

pub(super) fn proc_info(proc: &Process) -> ProcInfo {
    ProcInfo {
        parent: proc.parent().map(Pid::as_u32),
        name: process_name(proc),
        args: proc.cmd().iter().skip(1).map(|a| a.to_string_lossy().into_owned()).collect(),
        cwd: proc.cwd().map(Path::to_path_buf),
        codex_home: variable(proc.environ(), "CODEX_HOME").map(PathBuf::from),
        code_mode: variable(proc.environ(), CODE_MODE_VAR).is_some_and(|v| v == "1"),
        intercepted: proc.exe().and_then(Path::parent).is_some_and(|dir| crate::intercept::dir().is_some_and(|own| dir == own)),
        // sem acesso ao processo (de administrador) a pasta também não é lida: aí não se conclui nada
        never_ran: proc.cwd().is_some() && proc.accumulated_cpu_time() == 0,
        started_secs: proc.start_time(),
    }
}

#[cfg(windows)]
fn same_pids<T>(live: &[u32], known: &HashMap<Pid, T>) -> bool {
    live.len() == known.len() && live.iter().all(|&pid| known.contains_key(&Pid::from_u32(pid)))
}

/// Os pids de agora. `None`: não deu para saber.
#[cfg(windows)]
fn live_pids() -> Option<Vec<u32>> {
    use windows_sys::Win32::System::ProcessStatus::K32EnumProcesses;
    let mut pids = vec![0u32; 1024];
    loop {
        let size = u32::try_from(std::mem::size_of_val(pids.as_slice())).ok()?;
        let mut used = 0;
        // SAFETY: o tamanho informado é o do próprio vetor, e `used` é um destino válido.
        if unsafe { K32EnumProcesses(pids.as_mut_ptr(), size, &mut used) } == 0 {
            return None;
        }
        // com o vetor cheio, pode ter ficado processo de fora
        if used < size {
            pids.truncate(used as usize / std::mem::size_of::<u32>());
            return Some(pids);
        }
        pids.resize(pids.len() * 2, 0);
    }
}

/// Se nenhum processo abriu nem fechou desde a última leitura do `system`. Perguntar só os pids custa
/// uma pequena fração da lista completa.
#[cfg(windows)]
pub(super) fn nothing_changed(system: &System) -> bool {
    live_pids().is_some_and(|live| same_pids(&live, system.processes()))
}

#[cfg(not(windows))]
pub(super) fn nothing_changed(_system: &System) -> bool {
    false
}

/// Os `claude`, os `codex` e os hosts: só deles se lê mais que o básico.
pub(super) fn detailed_pids(system: &System) -> Vec<Pid> {
    let wanted = |name: &str| is_codex_name(name) || is_claude_name(name) || name == HOST_EXE;
    system.processes().iter().filter(|(_, p)| wanted(&process_name(p))).map(|(&pid, _)| pid).collect()
}

/// O que se lê dos `claude`, dos `codex` e dos hosts. A pasta muda: é sempre relida.
pub(super) fn detail_kind(launch_data: UpdateKind) -> ProcessRefreshKind {
    ProcessRefreshKind::nothing()
        .without_tasks()
        .with_cpu()
        .with_cmd(launch_data)
        .with_cwd(UpdateKind::Always)
        .with_exe(UpdateKind::OnlyIfNotSet)
        .with_environ(launch_data)
}

/// Todos os processos com o básico; linha de comando, pasta e ambiente só
/// dos `claude` e `codex` e dos hosts.
/// O `System` é reaproveitado entre as leituras; os processos que morreram saem dele.
pub(super) fn system_processes(system: &mut System) -> HashMap<u32, ProcInfo> {
    let basics = ProcessRefreshKind::nothing().without_tasks();
    // o básico de um processo não muda; a pasta dos terminais é relida logo abaixo
    if !nothing_changed(system) {
        system.refresh_processes_specifics(ProcessesToUpdate::All, true, basics);
    }
    let detailed = detailed_pids(system);
    if !detailed.is_empty() {
        system.refresh_processes_specifics(ProcessesToUpdate::Some(&detailed), false, detail_kind(LAUNCH_DATA));
    }
    system.processes().iter().map(|(pid, p)| (pid.as_u32(), proc_info(p))).collect()
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::os::windows::process::CommandExt;
    use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    /// Um `cmd` com o nome do Codex, para ser detalhado, que obedece ao que se escreve nele. O
    /// subcomando sem tela impede que um app aberto nesta máquina o liste como terminal.
    struct FakeCodex {
        child: Child,
        stdin: ChildStdin,
        stdout: BufReader<ChildStdout>,
        dir: PathBuf,
    }

    impl FakeCodex {
        fn start(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("claude-usage-procs-{name}-{}", std::process::id()));
            std::fs::create_dir_all(dir.join("outra")).unwrap();
            std::fs::copy(crate::system_dir::cmd_path(), dir.join("codex.exe")).unwrap();
            let mut child = Command::new(dir.join("codex.exe"))
                .args(["app-server", "/D", "/Q", "/K"])
                .current_dir(&dir)
                .env("CODEX_HOME", "primeira")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .unwrap();
            let (stdin, stdout) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
            let mut fake = Self { child, stdin, stdout, dir };
            fake.run("rem pronto");
            fake
        }

        /// Roda o comando e espera ele terminar.
        fn run(&mut self, command: &str) {
            write!(self.stdin, "{command}\r\necho CCU_%RANDOM:~0,0%FEITO\r\n").unwrap();
            let mut line = String::new();
            while !line.contains("CCU_FEITO") {
                line.clear();
                assert!(self.stdout.read_line(&mut line).unwrap() > 0, "o cmd encerrou");
            }
        }
    }

    impl Drop for FakeCodex {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn the_list_is_the_same_only_with_exactly_the_same_pids() {
        let known: HashMap<Pid, ()> = [4, 8].map(|pid| (Pid::from_u32(pid), ())).into();
        assert!(same_pids(&[8, 4], &known));
        assert!(!same_pids(&[4], &known), "um fechou");
        assert!(!same_pids(&[4, 8, 12], &known), "um abriu");
        assert!(!same_pids(&[4, 12], &known), "um fechou e outro abriu");
        assert!(!same_pids(&[4], &HashMap::<Pid, ()>::new()), "primeira leitura");
    }

    #[test]
    fn a_process_born_between_reads_is_listed() {
        let mut system = System::new();
        system_processes(&mut system);
        system_processes(&mut system);
        let mut fake = FakeCodex::start("novo");
        let found = system_processes(&mut system);
        assert!(found.contains_key(&fake.child.id()));
        fake.run("rem ainda aqui");
    }

    #[test]
    fn of_a_running_process_only_the_folder_is_read_again() {
        let mut system = System::new();
        // o processo nasce entre duas leituras do mesmo `System`
        system_processes(&mut system);
        let mut fake = FakeCodex::start("releitura");
        let pid = fake.child.id();
        let first = system_processes(&mut system).remove(&pid).expect("o processo novo é visto");
        assert_eq!(first.codex_home, Some(PathBuf::from("primeira")));
        assert_eq!(first.args, ["app-server", "/D", "/Q", "/K"]);

        fake.run("set CODEX_HOME=segunda");
        fake.run("cd outra");
        let second = system_processes(&mut system).remove(&pid).unwrap();

        assert_eq!(second.cwd.as_deref().and_then(Path::file_name), Some("outra".as_ref()), "a pasta é a de agora");
        assert_eq!(second.codex_home, first.codex_home, "o ambiente é o de quando o processo abriu");
        assert_eq!(second.args, first.args);
    }
}
