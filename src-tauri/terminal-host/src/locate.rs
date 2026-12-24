//! Acha a CLI de verdade no PATH e decide quando um comando abre a interface no terminal.

use crate::protocol::HOST_EXE;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// Comandos que este programa intercepta (o nome da cópia dele).
pub const COMMANDS: [&str; 5] = ["claude", "codex", "codex1", "codex2", "codex3"];

/// Na mesma pasta, a ordem do `PATHEXT` padrão do Windows.
const EXTENSIONS: [&str; 4] = ["com", "exe", "bat", "cmd"];

/// Subcomandos e opções do Claude Code que respondem e saem, sem abrir a interface.
const CLAUDE_HEADLESS: &[&str] = &[
    "-p", "--print", "-v", "--version", "-h", "--help", "agents", "auth", "auto-mode", "config", "doctor", "gateway",
    "install", "mcp", "plugin", "plugins", "project", "remote-control", "rc", "setup-token", "ultrareview", "update",
    "upgrade",
];
/// Idem, no Codex.
const CODEX_HEADLESS: &[&str] = &[
    "-V", "--version", "-h", "--help", "a", "app", "app-server", "apply", "cloud", "completion", "debug", "doctor", "e",
    "exec", "exec-server", "features", "help", "login", "logout", "mcp", "mcp-server", "p", "plugin", "proto",
    "remote-control", "responses-api-proxy", "review", "sandbox", "stdio-to-uds", "update",
];

/// O comando interceptado que este executável representa, pelo nome dele.
pub fn command_name(exe: &Path) -> Option<&'static str> {
    let stem = exe.file_stem()?.to_str()?.to_ascii_lowercase();
    COMMANDS.into_iter().find(|c| *c == stem)
}

/// O programa que o comando abriria sem a interceptação: o primeiro do PATH fora da pasta `own`. A
/// pasta atual não entra na busca: um `claude.bat` baixado junto com um projeto não pode rodar. Outra
/// cópia destes comandos (há um host ao lado) também não: uma chamaria a outra sem parar.
pub fn real_program(name: &str, path: &OsStr, own: &Path) -> Option<PathBuf> {
    let own = std::fs::canonicalize(own).ok();
    std::env::split_paths(path)
        .filter(|dir| dir.is_absolute())
        .filter(|dir| own.is_none() || std::fs::canonicalize(dir).ok() != own)
        .filter(|dir| !dir.join(HOST_EXE).is_file())
        .flat_map(|dir| EXTENSIONS.map(|ext| dir.join(format!("{name}.{ext}"))))
        .find(|file| file.is_file())
}

/// Se os argumentos abrem a interface no terminal. Na dúvida, sim: um subcomando desconhecido só
/// roda dentro do terminal mantido, com o mesmo resultado.
pub fn opens_interface(name: &str, args: &[OsString]) -> bool {
    let headless = if name == "claude" { CLAUDE_HEADLESS } else { CODEX_HEADLESS };
    let is_headless = |arg: &OsString| arg.to_str().is_some_and(|a| headless.contains(&a));
    // um subcomando só vale antes de qualquer outro texto; uma opção, em qualquer lugar
    let subcommand = args.first().filter(|a| !a.to_string_lossy().starts_with('-'));
    let options = args.iter().take_while(|a| *a != "--").filter(|a| a.to_string_lossy().starts_with('-'));
    // `-p` do Codex escolhe um perfil; `-c`, `-m`… levam valores, que não são opções
    !subcommand.is_some_and(is_headless) && !options.into_iter().any(is_headless)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn recognizes_the_commands_by_the_file_name() {
        assert_eq!(command_name(Path::new("/x/Claude.exe")), Some("claude"));
        assert_eq!(command_name(Path::new("/x/codex2.exe")), Some("codex2"));
        assert_eq!(command_name(Path::new("/x/claude-codex-terminal.exe")), None);
    }

    #[test]
    fn finds_the_first_real_program_outside_its_own_folder() {
        let base = std::env::temp_dir().join(format!("ccu-path-{}", std::process::id()));
        let dirs = ["own", "copia", "a", "b"].map(|d| base.join(d));
        dirs.iter().for_each(|d| std::fs::create_dir_all(d).unwrap());
        let [own, copy, a, b] = &dirs;
        for file in [own.join("claude.exe"), copy.join("claude.exe"), copy.join(HOST_EXE), a.join("claude.cmd"), a.join("codex.exe"), a.join("codex.cmd"), b.join("claude.exe")] {
            std::fs::write(file, "").unwrap();
        }
        let path = std::env::join_paths([OsStr::new("relativa")].into_iter().chain(dirs.iter().map(|d| d.as_os_str()))).unwrap();
        let found = |name| real_program(name, &path, own);
        assert_eq!(found("claude"), Some(a.join("claude.cmd")), "vale a ordem das pastas, sem a outra cópia do app");
        assert_eq!(found("codex"), Some(a.join("codex.exe")), "na mesma pasta, .exe antes de .cmd");
        assert_eq!(found("codex1"), None);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn only_the_interface_is_kept() {
        for shown in [vec![], vec!["--chrome"], vec!["--resume", "id"], vec!["corrija o update"], vec!["-c"], vec!["oi", "mcp"]] {
            assert!(opens_interface("claude", &args(&shown)), "{shown:?}");
        }
        for direct in [vec!["-p", "oi"], vec!["--model", "opus", "--print"], vec!["mcp", "list"], vec!["update"], vec!["--version"]] {
            assert!(!opens_interface("claude", &args(&direct)), "{direct:?}");
        }
        assert!(opens_interface("codex", &args(&["-p", "rapido"])), "no Codex, -p é o perfil");
        assert!(opens_interface("codex1", &args(&["resume", "id"])));
        assert!(!opens_interface("codex", &args(&["exec", "oi"])));
        assert!(!opens_interface("codex2", &args(&["login"])));
    }
}
