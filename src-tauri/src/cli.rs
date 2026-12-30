//! Subcomandos do próprio executável, tratados antes de o Tauri (e a instância única) existir.

use crate::{console, diag_log, startup, terminal};
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

const OPEN_TERMINAL: &str = "--open-terminal";
/// `--is-version 1.8.0`: sai com 0 se este executável é essa versão. A versão em uso roda isto no
/// arquivo novo antes de trocar (ver `updates::install::probe`): toda versão futura precisa responder.
pub const IS_VERSION: &str = "--is-version";
const OPEN_TERMINAL_USAGE: &str = "Uso: --open-terminal <claude|claude-code|claude-chrome|codex|codex1|codex2|codex3> <pasta>";

/// `Some(código)`: era um subcomando e o processo deve encerrar; `None`: abre o app normalmente.
/// `args` não inclui o nome do programa.
pub fn handle(args: &[OsString]) -> Option<i32> {
    match args.first()?.to_str()? {
        OPEN_TERMINAL => Some(open_terminal(&args[1..])),
        IS_VERSION => Some(i32::from(args.get(1).is_none_or(|v| v != env!("CARGO_PKG_VERSION")))),
        console::SNAPSHOT_FLAG => Some(console::run_helper()),
        _ => None,
    }
}

fn open_terminal(rest: &[OsString]) -> i32 {
    match parse_open_terminal(rest).and_then(|(target, dir)| terminal::open_dir(target, &dir)) {
        Ok(()) => 0,
        Err(e) => {
            diag_log(&format!("menu do botão direito: {e}"));
            startup::message_box("Claude + Codex Usage", &e, false, true);
            1
        }
    }
}

/// Argumentos depois de `--open-terminal`: destino e pasta.
fn parse_open_terminal(rest: &[OsString]) -> Result<(&str, PathBuf), String> {
    let [target, folder] = rest else {
        return Err(OPEN_TERMINAL_USAGE.into());
    };
    let Some(target) = target.to_str().filter(|t| terminal::is_target(t)) else {
        return Err(format!("Destino desconhecido: {}", target.to_string_lossy()));
    };
    Ok((target, folder_arg(folder)))
}

/// O menu passa `"%V\."` (sem o `\.`, a barra de `C:\` escaparia a aspa final). Aqui o sufixo sai,
/// e a raiz de unidade fica com a barra: `C:` sozinho seria "a pasta atual de C".
fn folder_arg(raw: &OsStr) -> PathBuf {
    let Some(bytes) = raw.as_encoded_bytes().strip_suffix(br"\.") else {
        return raw.into();
    };
    // SAFETY: o corte é logo antes de um trecho ASCII, uma fronteira que o `OsStr` permite
    let dir = unsafe { OsStr::from_encoded_bytes_unchecked(bytes) };
    let mut dir = dir.to_os_string();
    if bytes.ends_with(b":") {
        dir.push(r"\");
    }
    dir.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn normal_startup_is_not_a_subcommand() {
        assert_eq!(handle(&args(&[])), None);
        assert_eq!(handle(&args(&["--autostart"])), None);
    }

    #[test]
    fn tells_its_version_to_who_is_updating() {
        assert_eq!(handle(&args(&[IS_VERSION, env!("CARGO_PKG_VERSION")])), Some(0));
        assert_eq!(handle(&args(&[IS_VERSION, "0.0.1"])), Some(1));
        assert_eq!(handle(&args(&[IS_VERSION])), Some(1));
    }

    #[test]
    fn parses_every_known_target() {
        for target in ["claude", "claude-code", "claude-chrome", "codex", "codex1", "codex2", "codex3"] {
            let list = args(&[target, r"C:\dev\app\."]);
            let (got, dir) = parse_open_terminal(&list).unwrap();
            assert_eq!(got, target);
            assert_eq!(dir, Path::new(r"C:\dev\app"));
        }
    }

    #[test]
    fn rejects_unknown_target_and_missing_folder() {
        assert!(parse_open_terminal(&args(&["powershell", r"C:\x"])).unwrap_err().contains("powershell"));
        assert!(parse_open_terminal(&args(&["codex4", r"C:\x"])).is_err());
        assert!(parse_open_terminal(&args(&["claude"])).is_err());
        assert!(parse_open_terminal(&args(&[])).is_err());
        assert!(parse_open_terminal(&args(&["claude", r"C:\a", "sobra"])).is_err());
    }

    /// Nome de pasta com UTF-16 inválido (o NTFS aceita) chega inteiro.
    #[cfg(target_os = "windows")]
    #[test]
    fn folder_name_is_not_converted_with_losses() {
        use std::os::windows::ffi::OsStringExt;
        let units: Vec<u16> = r"C:\x".encode_utf16().chain([0xD800]).collect();
        let odd = OsString::from_wide(&units);
        let with_suffix: Vec<u16> = units.iter().copied().chain(r"\.".encode_utf16()).collect();
        for raw in [odd.clone(), OsString::from_wide(&with_suffix)] {
            let list = [OsString::from("claude"), raw];
            let (_, dir) = parse_open_terminal(&list).unwrap();
            assert_eq!(dir.as_os_str(), odd);
        }
    }

    #[test]
    fn folder_argument_drops_the_menu_suffix_and_keeps_drive_roots() {
        let dir = |raw: &str| folder_arg(OsStr::new(raw)).to_string_lossy().into_owned();
        assert_eq!(dir(r"C:\."), r"C:\");
        assert_eq!(dir(r"C:\\."), r"C:\");
        assert_eq!(dir(r"C:\a b\."), r"C:\a b");
        assert_eq!(dir(r"C:\50% & ação\."), r"C:\50% & ação");
        assert_eq!(dir(r"C:\sem-sufixo"), r"C:\sem-sufixo");
    }
}
