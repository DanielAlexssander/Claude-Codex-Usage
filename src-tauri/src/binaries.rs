//! Troca de executáveis e DLLs que podem estar em uso. O Windows não deixa sobrescrevê-los, mas deixa
//! renomeá-los: o antigo sai de lado e é apagado numa próxima vez, quando ninguém mais o usa.

use std::io;
use std::path::Path;

const OLD_SUFFIX: &str = ".antiga";
const NEW_SUFFIX: &str = ".nova";

/// Deixa `dir/name` com este conteúdo; `true` se mudou.
pub fn replace(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<bool> {
    let file = dir.join(name);
    if std::fs::read(&file).is_ok_and(|saved| saved == bytes) {
        return Ok(false);
    }
    let new = dir.join(format!("{name}{NEW_SUFFIX}"));
    std::fs::write(&new, bytes)?;
    let aside = set_aside(dir, name)?;
    if let Err(e) = std::fs::rename(&new, &file) {
        // sem o novo, o antigo volta
        if let Some(aside) = aside {
            std::fs::rename(aside, &file)?;
        }
        return Err(e);
    }
    Ok(true)
}

/// Tira `dir/name` do lugar, mesmo em uso; `None` se não existia.
fn set_aside(dir: &Path, name: &str) -> io::Result<Option<std::path::PathBuf>> {
    // um nome livre: o da vez anterior ainda pode estar em uso
    let free = (0..).map(|n| dir.join(format!("{name}.{}-{n}{OLD_SUFFIX}", std::process::id()))).find(|p| !p.exists());
    let Some(aside) = free else { return Ok(None) };
    match std::fs::rename(dir.join(name), &aside) {
        Ok(()) => Ok(Some(aside)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Tira o arquivo do lugar e tenta apagá-lo.
pub fn remove(dir: &Path, name: &str) -> io::Result<()> {
    if let Some(aside) = set_aside(dir, name)? {
        // em uso: sai em `delete_old`
        let _ = std::fs::remove_file(aside);
    }
    Ok(())
}

/// Apaga os que ficaram de lado; os que continuam em uso esperam a próxima vez.
pub fn delete_old(dir: &Path) -> io::Result<()> {
    for entry in std::fs::read_dir(dir)?.filter_map(Result::ok) {
        if entry.file_name().to_string_lossy().ends_with(OLD_SUFFIX) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_and_removes_leaving_nothing_behind() {
        let dir = std::env::temp_dir().join(format!("ccu-binarios-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(replace(&dir, "a.exe", b"1").unwrap());
        assert!(!replace(&dir, "a.exe", b"1").unwrap(), "igual: nada a fazer");
        assert!(replace(&dir, "a.exe", b"2").unwrap());
        assert!(replace(&dir, "a.exe", b"3").unwrap());
        assert_eq!(std::fs::read(dir.join("a.exe")).unwrap(), b"3");
        delete_old(&dir).unwrap();
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        remove(&dir, "a.exe").unwrap();
        remove(&dir, "a.exe").unwrap();
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
