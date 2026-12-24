# Gera os comandos claude e codex interceptados em .\src-tauri\terminal-host\dist. É um executável só:
# o app o embute e, ao iniciar, grava uma cópia com o nome de cada comando. Rode ANTES do build do app.
#
# Uso: powershell -ExecutionPolicy Bypass -File .\build-terminal.ps1
# Nada é instalado nesta máquina.

$ErrorActionPreference = "Stop"

$crate = Join-Path $PSScriptRoot "src-tauri\terminal-host"
$dist = Join-Path $crate "dist"
$name = "claude-codex-terminal.exe"
$triple = "x86_64-pc-windows-msvc"

Write-Host "== Gerando os comandos claude e codex ==" -ForegroundColor Cyan
$previous = $env:RUSTFLAGS
# CRT estático: a máquina pode não ter o runtime do Visual C++
$env:RUSTFLAGS = "$previous -C target-feature=+crt-static".Trim()
Push-Location -LiteralPath $crate
try {
  cargo build --release --locked --target $triple
  if ($LASTEXITCODE -ne 0) { Write-Host "Falha ao compilar os comandos (cargo, código $LASTEXITCODE)." -ForegroundColor Red; exit 1 }
} finally {
  Pop-Location
  $env:RUSTFLAGS = $previous
}

$built = Join-Path $crate "target\$triple\release\$name"
$target = Join-Path $dist $name
New-Item -ItemType Directory -Force $dist | Out-Null
# só troca se mudou: a data nova faria o app recompilar
if ((Test-Path -LiteralPath $target) -and (Get-FileHash -LiteralPath $built).Hash -eq (Get-FileHash -LiteralPath $target).Hash) {
  Write-Host "Comandos: nada mudou"
} else {
  Copy-Item -LiteralPath $built -Destination $target -Force
  Write-Host "Comandos prontos em $dist" -ForegroundColor Green
}
exit 0
