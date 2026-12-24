//! Abre o host de um terminal, em segundo plano. Usado pelos comandos interceptados e pelo app.

use crate::protocol::{HOST_EXE, HOST_FLAG};
use std::ffi::OsString;
use std::io;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use windows_sys::Win32::System::Threading::{CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS};

/// O host (na pasta `own`) só abre `program` depois que alguém se conecta para mostrá-lo.
/// `configure` ajusta a pasta e o ambiente, que a CLI herda.
pub fn start_host(
    own: &Path,
    program: &Path,
    args: &[OsString],
    configure: impl Fn(&mut Command),
) -> io::Result<Child> {
    let spawn = |flags: u32| {
        let mut command = Command::new(own.join(HOST_EXE));
        command.arg(HOST_FLAG).arg(program).args(args);
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(flags);
        configure(&mut command);
        command.spawn()
    };
    let flags = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
    // fora do grupo do terminal, que ao fechar pode encerrar tudo o que abriu; nem todos permitem
    spawn(flags | CREATE_BREAKAWAY_FROM_JOB).or_else(|_| spawn(flags))
}
