//! Baixa, confere e troca o executável.
//!
//! O Windows não deixa apagar nem sobrescrever um programa aberto, mas deixa renomear. O arquivo
//! novo é gravado ao lado, testado, e só então os nomes são trocados: assim os atalhos, o início
//! com o Windows e o menu do botão direito continuam apontando para o mesmo caminho.

use super::release::Asset;
use crate::diag_log;
use semver::Version;
use sha2::{Digest, Sha256};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// O app tem ~13 MB; muito mais que isso não é ele.
const MAX_SIZE: u64 = 200 * 1024 * 1024;
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(15 * 60);
const PROBE_TIMEOUT: Duration = Duration::from_secs(30);

/// Baixa o arquivo e confere tamanho e SHA-256. Nada é gravado antes disso.
pub async fn download(client: &reqwest::Client, asset: &Asset) -> Result<Vec<u8>, String> {
    if asset.sha256.is_none() {
        return Err("o GitHub não informou o SHA-256 do arquivo".into());
    }
    if asset.size == 0 || asset.size > MAX_SIZE {
        return Err(format!("tamanho inesperado: {} bytes", asset.size));
    }
    let mut resp = client.get(&asset.url).timeout(DOWNLOAD_TIMEOUT).send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let mut bytes = Vec::with_capacity(asset.size as usize);
    while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
        bytes.extend_from_slice(&chunk);
        if bytes.len() as u64 > asset.size {
            return Err("o arquivo é maior que o anunciado".into());
        }
    }
    verify(&bytes, asset)?;
    Ok(bytes)
}

fn verify(bytes: &[u8], asset: &Asset) -> Result<(), String> {
    if bytes.len() as u64 != asset.size {
        return Err(format!("download incompleto: {} de {} bytes", bytes.len(), asset.size));
    }
    let got: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
    if asset.sha256.as_deref() != Some(got.as_str()) {
        return Err(format!("o SHA-256 não confere: {got}"));
    }
    Ok(())
}

/// `App.exe` → `App.nova.exe` / `App.antiga.exe`, na mesma pasta (renomear não muda de disco).
fn sibling(exe: &Path, kind: &str) -> PathBuf {
    let stem = exe.file_stem().unwrap_or_default().to_string_lossy();
    exe.with_file_name(format!("{stem}.{kind}.exe"))
}
fn new_path(exe: &Path) -> PathBuf {
    sibling(exe, "nova")
}
fn old_path(exe: &Path) -> PathBuf {
    sibling(exe, "antiga")
}

/// Grava a versão nova ao lado da atual e testa se ela abre. Se não abrir, o arquivo sai.
pub fn stage(exe: &Path, bytes: &[u8], probe: impl Fn(&Path) -> Result<(), String>) -> Result<(), String> {
    let new = new_path(exe);
    let result = write_synced(&new, bytes)
        .map_err(|e| format!("não foi possível gravar {}: {e}", new.display()))
        .and_then(|()| probe(&new));
    if result.is_err() {
        remove(&new);
    }
    result
}

fn write_synced(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = std::fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Põe a versão nova no lugar da atual. Se a troca falhar no meio, a atual volta.
pub fn swap(exe: &Path) -> Result<(), String> {
    let (new, old) = (new_path(exe), old_path(exe));
    if !new.is_file() {
        return Err(format!("{} não está mais lá", new.display()));
    }
    remove(&old);
    std::fs::rename(exe, &old).map_err(|e| format!("não foi possível renomear a versão atual: {e}"))?;
    std::fs::rename(&new, exe).map_err(|e| {
        let back = std::fs::rename(&old, exe);
        let state = back.map_or_else(|e| format!("e a atual ficou em {}: {e}", old.display()), |()| "a atual foi mantida".into());
        format!("não foi possível pôr a versão nova no lugar ({e}); {state}")
    })
}

/// Apaga o que uma atualização anterior deixou.
pub fn clean(exe: &Path) {
    remove(&new_path(exe));
    remove(&old_path(exe));
}

/// Pede ao Explorer que redesenhe os ícones: ele guarda o do arquivo antigo, que tinha o mesmo nome.
#[cfg(windows)]
pub fn refresh_icons() {
    use windows_sys::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
    // SAFETY: este evento não usa os dois ponteiros, que a API aceita nulos.
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as _, SHCNF_IDLIST, std::ptr::null(), std::ptr::null()) }
}

#[cfg(not(windows))]
pub fn refresh_icons() {}

fn remove(path: &Path) {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => diag_log(&format!("atualização: {} ficou: {e}", path.display())),
        _ => {}
    }
}

/// Roda o arquivo novo só para ele dizer a versão. Pega o que o SHA-256 não pega: antivírus ou
/// política da empresa bloqueando, e uma versão publicada com o número errado (que faria o app se
/// atualizar sem parar).
pub fn probe(path: &Path, version: &Version) -> Result<(), String> {
    let mut command = Command::new(path);
    command.arg(crate::cli::IS_VERSION).arg(version.to_string());
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = command.spawn().map_err(|e| format!("a versão nova não abriu: {e}"))?;
    let deadline = Instant::now() + PROBE_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => return Err(format!("a versão nova não se reconheceu como v{version} ({status})")),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(100)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("a versão nova não respondeu".into());
            }
            Err(e) => return Err(e.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pasta própria de cada teste, apagada no fim.
    struct Dir(PathBuf);
    impl Dir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("ccu-updates-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Dir(dir)
        }
        fn exe(&self, content: &str) -> PathBuf {
            let exe = self.0.join("Claude + Codex Usage.exe");
            std::fs::write(&exe, content).unwrap();
            exe
        }
        fn files(&self) -> Vec<String> {
            let mut names: Vec<_> =
                std::fs::read_dir(&self.0).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
            names.sort();
            names
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn asset(size: u64, sha256: Option<&str>) -> Asset {
        Asset { url: "https://example.com/x.exe".into(), size, sha256: sha256.map(Into::into) }
    }
    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    #[test]
    fn only_the_exact_file_passes() {
        assert_eq!(verify(b"abc", &asset(3, Some(ABC))), Ok(()));
        assert!(verify(b"abd", &asset(3, Some(ABC))).unwrap_err().contains("SHA-256"));
        assert!(verify(b"ab", &asset(3, Some(ABC))).unwrap_err().contains("incompleto"));
        assert!(verify(b"abc", &asset(3, None)).is_err());
    }

    #[test]
    fn refuses_to_download_without_digest_or_with_an_absurd_size() {
        let client = super::super::release::client().unwrap();
        let run = |asset: Asset| tauri::async_runtime::block_on(download(&client, &asset)).unwrap_err();
        assert!(run(asset(3, None)).contains("SHA-256"));
        assert!(run(asset(0, Some(ABC))).contains("tamanho"));
        assert!(run(asset(MAX_SIZE + 1, Some(ABC))).contains("tamanho"));
    }

    #[test]
    fn the_new_version_takes_the_same_name_and_the_old_one_is_cleaned_later() {
        let dir = Dir::new("troca");
        let exe = dir.exe("antiga");
        stage(&exe, b"nova", |new| {
            assert_eq!(std::fs::read(new).unwrap(), b"nova");
            Ok(())
        })
        .unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"antiga", "gravar não troca nada");
        swap(&exe).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"nova");
        assert_eq!(dir.files(), ["Claude + Codex Usage.antiga.exe", "Claude + Codex Usage.exe"]);
        clean(&exe);
        assert_eq!(dir.files(), ["Claude + Codex Usage.exe"]);
    }

    #[test]
    fn a_version_that_does_not_open_is_thrown_away() {
        let dir = Dir::new("teste");
        let exe = dir.exe("antiga");
        assert_eq!(stage(&exe, b"nova", |_| Err("bloqueada".into())), Err("bloqueada".into()));
        assert_eq!(dir.files(), ["Claude + Codex Usage.exe"]);
        assert!(swap(&exe).is_err(), "sem arquivo novo a atual fica onde está");
        assert_eq!(std::fs::read(&exe).unwrap(), b"antiga");
    }

    #[test]
    fn cleaning_touches_nothing_else() {
        let dir = Dir::new("limpeza");
        let exe = dir.exe("atual");
        std::fs::write(dir.0.join("Claude + Codex Usage.exe.20261230.bak"), "do usuário").unwrap();
        clean(&exe);
        assert_eq!(dir.files(), ["Claude + Codex Usage.exe", "Claude + Codex Usage.exe.20261230.bak"]);
    }

    #[cfg(windows)]
    #[test]
    fn swaps_a_program_that_is_running() {
        let dir = Dir::new("aberto");
        let exe = dir.0.join("Claude + Codex Usage.exe");
        std::fs::copy(r"C:\Windows\System32\PING.EXE", &exe).unwrap();
        let mut child = Command::new(&exe).args(["-n", "30", "127.0.0.1"]).stdout(Stdio::null()).spawn().unwrap();
        stage(&exe, b"nova", |_| Ok(())).unwrap();
        let swapped = swap(&exe);
        let alive = child.try_wait().unwrap().is_none();
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(swapped, Ok(()));
        assert!(alive, "o programa aberto continua rodando");
        assert_eq!(std::fs::read(&exe).unwrap(), b"nova");
    }

    #[cfg(windows)]
    #[test]
    fn a_program_that_answers_with_an_error_is_refused() {
        // o PING não conhece a opção e sai com erro
        let error = probe(Path::new(r"C:\Windows\System32\PING.EXE"), &Version::new(1, 8, 0)).unwrap_err();
        assert!(error.contains("v1.8.0"), "{error}");
        assert!(probe(Path::new(r"C:\nao-existe\x.exe"), &Version::new(1, 8, 0)).unwrap_err().contains("não abriu"));
    }

    /// Usa a internet: `cargo test --lib real_release -- --ignored`
    #[test]
    #[ignore]
    fn real_release_downloads_and_matches() {
        tauri::async_runtime::block_on(async {
            let client = super::super::release::client().unwrap();
            let release = super::super::release::latest(&client).await.unwrap();
            let bytes = download(&client, &release.asset.unwrap()).await.unwrap();
            println!("v{}: {} bytes conferidos", release.version, bytes.len());
        });
    }
}
