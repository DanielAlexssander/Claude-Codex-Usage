//! O que o menu mostra e o que ele executa, sem nada de COM.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Caminho do .exe do app, gravado por ele ao lado da DLL.
pub const APP_FILE: &str = "app.txt";

/// Um item do submenu: o destino aceito por `--open-terminal` e o texto.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Item {
    pub target: &'static str,
    pub title: &'static str,
}

/// Os itens do submenu, na ordem em que aparecem.
pub const ITEMS: [Item; 7] = [
    Item { target: "claude", title: "Claude" },
    Item { target: "claude-code", title: "Claude Code Mode" },
    Item { target: "claude-chrome", title: "Claude Chrome" },
    Item { target: "codex", title: "Codex" },
    Item { target: "codex1", title: "Codex 1" },
    Item { target: "codex2", title: "Codex 2" },
    Item { target: "codex3", title: "Codex 3" },
];
/// Subcomando do app que abre o terminal (ver `cli.rs` do app).
const OPEN_TERMINAL: &str = "--open-terminal";

/// O .exe do app, se `app.txt` existe e aponta para um arquivo que ainda existe. Caminho relativo
/// é recusado: seria procurado na pasta do processo que hospeda a DLL.
pub fn app_exe(dll_dir: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(dll_dir.join(APP_FILE)).ok()?;
    let path = PathBuf::from(text.trim_start_matches('\u{feff}').trim());
    (path.is_absolute() && path.is_file()).then_some(path)
}

/// `<exe> --open-terminal <destino> <pasta>`, um argumento por vez (nada montado à mão).
pub fn command(exe: &Path, target: &str, folder: &OsStr) -> Command {
    let mut command = Command::new(exe);
    command.arg(OPEN_TERMINAL).arg(target).arg(folder);
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("ccu-menu-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn app_path_needs_the_file_and_the_executable() {
        let tmp = TempDir::new("app");
        assert_eq!(app_exe(&tmp.0), None);
        let exe = tmp.0.join("Claude + Codex ação.exe");
        std::fs::write(tmp.0.join(APP_FILE), exe.to_str().unwrap()).unwrap();
        assert_eq!(app_exe(&tmp.0), None, "o .exe ainda não existe");
        std::fs::write(&exe, "").unwrap();
        assert_eq!(app_exe(&tmp.0), Some(exe.clone()));
        // BOM e quebra de linha de quem editar o arquivo à mão
        std::fs::write(tmp.0.join(APP_FILE), format!("\u{feff}{}\r\n", exe.display())).unwrap();
        assert_eq!(app_exe(&tmp.0), Some(exe));
        std::fs::write(tmp.0.join(APP_FILE), "").unwrap();
        assert_eq!(app_exe(&tmp.0), None);
    }

    #[test]
    fn lists_claude_and_every_codex_account() {
        let titles = ITEMS.map(|i| (i.target, i.title));
        let expected = [
            ("claude", "Claude"),
            ("claude-code", "Claude Code Mode"),
            ("claude-chrome", "Claude Chrome"),
            ("codex", "Codex"),
            ("codex1", "Codex 1"),
            ("codex2", "Codex 2"),
            ("codex3", "Codex 3"),
        ];
        assert_eq!(titles, expected);
    }

    #[test]
    fn command_passes_each_value_as_its_own_argument() {
        let folder = OsStr::new(r#"C:\a b & %PATH% ção"#);
        let cmd = command(Path::new(r"C:\Apps & Cia\app.exe"), "claude-code", folder);
        assert_eq!(cmd.get_program(), r"C:\Apps & Cia\app.exe");
        let args: Vec<_> = cmd.get_args().collect();
        assert_eq!(args, [OsStr::new("--open-terminal"), OsStr::new("claude-code"), folder]);
    }
}
