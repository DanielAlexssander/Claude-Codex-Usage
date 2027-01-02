fn main() {
    // O ícone do .exe é embutido por este script. Sem isto o Cargo não percebe que os arquivos
    // de ícone mudaram e reaproveita o recurso antigo, mesmo recompilando o resto do app.
    println!("cargo:rerun-if-changed=icons");
    println!("cargo:rerun-if-changed=tauri.conf.json");
    embed_menu_extension();
    embed_terminal_host();
    tauri_build::build()
}

/// Liga o `cfg` que embute os comandos `claude` e `codex`, se o `build-terminal.ps1` os gerou. Sem eles o
/// app compila igual e só espelha os terminais.
fn embed_terminal_host() {
    println!("cargo:rustc-check-cfg=cfg(terminal_host_embedded)");
    let dist = std::path::Path::new("terminal-host/dist");
    let _ = std::fs::create_dir_all(dist);
    println!("cargo:rerun-if-changed=terminal-host/dist");
    let target = |name: &str| std::env::var(name).unwrap_or_default();
    let supported = target("CARGO_CFG_TARGET_OS") == "windows" && target("CARGO_CFG_TARGET_ARCH") == "x86_64";
    let program = dist.join("claude-codex-terminal.exe");
    if supported && program.is_file() {
        compress(&program);
        println!("cargo:rustc-cfg=terminal_host_embedded");
    }
}

/// Liga o `cfg` que embute a extensão do menu do Windows 11, se o `build-extensao.ps1` a gerou.
/// Sem ela o app compila igual e usa só o menu de registro.
fn embed_menu_extension() {
    const FILES: [&str; 4] = ["menu.msix", "claude_codex_menu.dll", "menu-host.exe", "menu.cer"];
    println!("cargo:rustc-check-cfg=cfg(menu_extension_embedded)");
    let dist = std::path::Path::new("shell-ext/dist");
    // a pasta precisa existir para o Cargo notar quando os arquivos aparecerem (sem ela, o script
    // só roda à toa a cada build)
    let _ = std::fs::create_dir_all(dist);
    println!("cargo:rerun-if-changed=shell-ext/dist");
    // a extensão é x64
    let target = |name: &str| std::env::var(name).unwrap_or_default();
    let supported = target("CARGO_CFG_TARGET_OS") == "windows" && target("CARGO_CFG_TARGET_ARCH") == "x86_64";
    if supported && FILES.iter().all(|file| dist.join(file).is_file()) {
        // o pacote e o certificado são pequenos e quase não encolhem: vão como são
        compress(&dist.join("claude_codex_menu.dll"));
        compress(&dist.join("menu-host.exe"));
        println!("cargo:rustc-cfg=menu_extension_embedded");
    }
}

/// Grava em `OUT_DIR/<nome>.br` o executável comprimido, que o app embute e abre ao instalar
/// (`src/packed.rs`).
fn compress(file: &std::path::Path) {
    let (Some(name), Ok(out)) = (file.file_name(), std::env::var("OUT_DIR")) else {
        panic!("sem nome ou OUT_DIR para comprimir {}", file.display());
    };
    let packed = std::path::Path::new(&out).join(format!("{}.br", name.to_string_lossy()));
    let params = brotli::enc::BrotliEncoderParams { quality: 9, ..Default::default() };
    let result = std::fs::read(file).and_then(|bytes| {
        let mut small = Vec::new();
        brotli::BrotliCompress(&mut bytes.as_slice(), &mut small, &params)?;
        std::fs::write(&packed, small)
    });
    if let Err(e) = result {
        panic!("não foi possível comprimir {}: {e}", file.display());
    }
}
