# Gera a extensão do menu do botão direito do Windows 11 em .\src-tauri\shell-ext\dist:
#   menu.msix               pacote "sparse" (só o manifesto e os ícones), assinado
#   claude_codex_menu.dll   o menu (IExplorerCommand)
#   menu-host.exe           executável que o manifesto declara
#   menu.cer                certificado (só a parte pública) que o app passa a confiar ao instalar
# O app embute os quatro arquivos no .exe, então rode isto ANTES do build do app.
#
# O certificado é criado a cada geração, com uma chave CNG não exportável e de nome aleatório,
# usada pelo signtool e apagada logo em seguida (sempre, inclusive em erro). Não se usa .pfx: o
# signtool importaria a chave para o repositório do usuário e a deixaria lá. Se um build for morto
# antes de apagar a chave, o próximo apaga as sobras (só as com o prefixo deste script).
# Nenhum certificado entra em repositório.
#
# Uso: powershell -ExecutionPolicy Bypass -File .\build-extensao.ps1 [-Forcar]
# Nada é instalado nesta máquina. Sem o Windows SDK, avisa e termina sem erro.

param(
  # gera de novo mesmo que os fontes não tenham mudado
  [switch]$Forcar
)

$ErrorActionPreference = "Stop"

$ext = Join-Path $PSScriptRoot "src-tauri\shell-ext"
$dist = Join-Path $ext "dist"
$targetDir = Join-Path $ext "target"
$stamp = Join-Path $dist "origem.sha256"
$triple = "x86_64-pc-windows-msvc"
# igual ao Publisher do AppxManifest.xml
$publisher = "CN=Claude Codex Usage"
$codeSigningOid = "1.3.6.1.5.5.7.3.3"
$keyProvider = "Microsoft Software Key Storage Provider"
$keyBits = 2048
$keyPrefix = "claude-codex-menu-"
$outputs = "menu.msix", "claude_codex_menu.dll", "menu-host.exe", "menu.cer"

# Resumo dos fontes da extensão e deste script: se não mudou, a saída é reaproveitada.
function Get-SourceHash {
  $files = @(Get-Item -LiteralPath $PSCommandPath) + @(Get-ChildItem -LiteralPath $ext -File -Recurse |
      Where-Object { $_.FullName.Substring($ext.Length) -notmatch '^\\(target|dist)\\' })
  $sha = [System.Security.Cryptography.SHA256]::Create()
  $list = foreach ($file in ($files | Sort-Object FullName)) {
    $file.Name + ":" + [BitConverter]::ToString($sha.ComputeHash([System.IO.File]::ReadAllBytes($file.FullName)))
  }
  $total = $sha.ComputeHash([System.Text.Encoding]::UTF8.GetBytes(($list -join "`n")))
  $sha.Dispose()
  return [BitConverter]::ToString($total).Replace("-", "")
}

function Test-UpToDate {
  foreach ($name in $outputs) {
    if (-not (Test-Path -LiteralPath (Join-Path $dist $name))) { return $false }
  }
  if (-not (Test-Path -LiteralPath $stamp)) { return $false }
  return ([System.IO.File]::ReadAllText($stamp).Trim() -eq (Get-SourceHash))
}

# Pasta x64 do SDK mais novo que tenha as duas ferramentas.
function Find-SdkTools {
  $kits = Join-Path ${env:ProgramFiles(x86)} "Windows Kits\10\bin"
  if (-not (Test-Path -LiteralPath $kits)) { return $null }
  Get-ChildItem -LiteralPath $kits -Directory |
    Where-Object { $_.Name -match '^\d+(\.\d+){3}$' } |
    Sort-Object { [version]$_.Name } -Descending |
    ForEach-Object { Join-Path $_.FullName "x64" } |
    Where-Object {
      (Test-Path -LiteralPath (Join-Path $_ "makeappx.exe")) -and (Test-Path -LiteralPath (Join-Path $_ "signtool.exe"))
    } |
    Select-Object -First 1
}

function Remove-Folder($path) {
  if (Test-Path -LiteralPath $path) { Remove-Item -LiteralPath $path -Recurse -Force }
}

# CRT estático: a DLL é carregada numa máquina que pode não ter o runtime do Visual C++.
function Build-Crate {
  $previous = $env:RUSTFLAGS
  $env:RUSTFLAGS = "$previous -C target-feature=+crt-static".Trim()
  # dentro da crate, para valer a configuração do cargo de src-tauri
  Push-Location -LiteralPath $ext
  try {
    cargo build --release --target $triple --target-dir $targetDir
    if ($LASTEXITCODE -ne 0) { throw "Falha ao compilar a extensão (cargo, código $LASTEXITCODE)." }
  } finally {
    Pop-Location
    $env:RUSTFLAGS = $previous
  }
}

function Copy-Binaries($destination) {
  $built = Join-Path $targetDir "$triple\release"
  foreach ($name in "claude_codex_menu.dll", "menu-host.exe") {
    $source = Join-Path $built $name
    $text = [System.Text.Encoding]::ASCII.GetString([System.IO.File]::ReadAllBytes($source))
    if ($text -match 'VCRUNTIME\d+\.dll|api-ms-win-crt-') { throw "$name depende do runtime do Visual C++." }
    Copy-Item -LiteralPath $source -Destination $destination
  }
}

# Só o manifesto e os ícones vão no pacote; /nv porque os executáveis ficam fora dele.
function New-Package($makeappx, $msix) {
  $stage = Join-Path $targetDir "pacote"
  Remove-Folder $stage
  New-Item -ItemType Directory -Force (Join-Path $stage "assets") | Out-Null
  Copy-Item -LiteralPath (Join-Path $ext "AppxManifest.xml") -Destination $stage
  Get-ChildItem -LiteralPath (Join-Path $ext "assets") -Filter *.png |
    Copy-Item -Destination (Join-Path $stage "assets")
  $log = & $makeappx pack /o /nv /d $stage /p $msix
  if ($LASTEXITCODE -ne 0) {
    $log | Write-Host
    throw "O makeappx recusou o pacote (código $LASTEXITCODE)."
  }
}

# Só lê a assinatura. A raiz não é confiável nesta máquina (nada é importado), e isso é esperado.
function Assert-Signature($msix, $certificate) {
  $signature = Get-AuthenticodeSignature -LiteralPath $msix
  $signer = $signature.SignerCertificate
  if ($null -eq $signer -or $signer.Thumbprint -ne $certificate.Thumbprint -or
    $signature.Status -in "NotSigned", "HashMismatch") {
    throw "A assinatura do pacote não confere (situação: $($signature.Status))."
  }
  Write-Host "  Assinado por $($signer.Subject), válido até $($signer.NotAfter.ToString('yyyy-MM-dd')) (situação: $($signature.Status))."
}

# Um build morto no meio não passa pelo finally: apaga as chaves que ele deixou, só as deste
# script. O .NET não lista chaves CNG; o certutil lista, um nome por linha.
function Remove-LeftoverKeys {
  $certutil = Join-Path ([Environment]::SystemDirectory) "certutil.exe"
  $list = & $certutil -user -csp $keyProvider -key
  if ($LASTEXITCODE -ne 0) {
    Write-Warning "Não foi possível listar as chaves antigas (certutil, código $LASTEXITCODE)."
    return
  }
  $provider = New-Object System.Security.Cryptography.CngProvider -ArgumentList $keyProvider
  $pattern = "^\s*($([regex]::Escape($keyPrefix))\S+)\s*$"
  foreach ($line in $list) {
    if ($line -cnotmatch $pattern) { continue }
    $name = $Matches[1]
    try {
      [System.Security.Cryptography.CngKey]::Open($name, $provider).Delete()
      Write-Host "Extensão do menu: apagada a chave que um build anterior deixou ($name)."
    } catch {
      Write-Warning "Não foi possível apagar a chave ${name}: $($_.Exception.Message)"
    }
  }
}

# Chave RSA só para esta geração: não exportável, com nome aleatório, apagada por quem a criou.
function New-SigningKey {
  $crypto = "System.Security.Cryptography"
  $parameters = New-Object "$crypto.CngKeyCreationParameters"
  $parameters.Provider = New-Object "$crypto.CngProvider" -ArgumentList $keyProvider
  $parameters.ExportPolicy = "None"
  $parameters.KeyUsage = "Signing"
  $parameters.Parameters.Add((New-Object "$crypto.CngProperty" -ArgumentList "Length",
      ([BitConverter]::GetBytes($keyBits)), "None"))
  $name = $keyPrefix + [Guid]::NewGuid().ToString("N")
  return [System.Security.Cryptography.CngKey]::Create(
    [System.Security.Cryptography.CngAlgorithm]::Rsa, $name, $parameters)
}

# Certificado autoassinado de assinatura de código, sem CA.
function New-SigningCertificate($rsa) {
  $x509 = "System.Security.Cryptography.X509Certificates"
  $request = New-Object "$x509.CertificateRequest" -ArgumentList $publisher, $rsa,
    ([System.Security.Cryptography.HashAlgorithmName]::SHA256),
    ([System.Security.Cryptography.RSASignaturePadding]::Pkcs1)
  $usages = New-Object System.Security.Cryptography.OidCollection
  [void]$usages.Add((New-Object System.Security.Cryptography.Oid -ArgumentList $codeSigningOid))
  $extensions = $request.CertificateExtensions
  $extensions.Add((New-Object "$x509.X509BasicConstraintsExtension" -ArgumentList $false, $false, 0, $true))
  $extensions.Add((New-Object "$x509.X509KeyUsageExtension" -ArgumentList "DigitalSignature", $true))
  $extensions.Add((New-Object "$x509.X509EnhancedKeyUsageExtension" -ArgumentList $usages, $true))
  $now = [DateTimeOffset]::UtcNow
  return $request.CreateSelfSigned($now.AddDays(-1), $now.AddYears(10))
}

# Assina o pacote e grava em $cer o certificado (só a parte pública).
function Add-Signature($signtool, $msix, $cer) {
  $key = New-SigningKey
  try {
    $rsa = New-Object System.Security.Cryptography.RSACng -ArgumentList $key
    $certificate = New-SigningCertificate $rsa
    [System.IO.File]::WriteAllBytes($cer, $certificate.Export("Cert"))
    & $signtool sign /q /fd SHA256 /f $cer /csp $keyProvider /kc $key.KeyName $msix
    if ($LASTEXITCODE -ne 0) { throw "O signtool não assinou o pacote (código $LASTEXITCODE)." }
    Assert-Signature $msix $certificate
  } finally {
    # sempre, inclusive em erro: a chave privada não sobrevive à geração
    $key.Delete()
  }
}

function Build-Extension($sdk) {
  # sem saída antiga: uma falha no meio não pode deixar arquivos que não combinam
  Remove-Folder $dist
  Build-Crate
  $work = Join-Path $targetDir "saida"
  Remove-Folder $work
  New-Item -ItemType Directory -Force $work | Out-Null
  Copy-Binaries $work
  $msix = Join-Path $work "menu.msix"
  New-Package (Join-Path $sdk "makeappx.exe") $msix
  Add-Signature (Join-Path $sdk "signtool.exe") $msix (Join-Path $work "menu.cer")
  New-Item -ItemType Directory -Force $dist | Out-Null
  foreach ($name in $outputs) {
    Copy-Item -LiteralPath (Join-Path $work $name) -Destination $dist
  }
  [System.IO.File]::WriteAllText($stamp, (Get-SourceHash))
}

try {
  Remove-LeftoverKeys
  if (-not $Forcar -and (Test-UpToDate)) {
    Write-Host "Extensão do menu: os fontes não mudaram, reaproveitando $dist"
    exit 0
  }
  $sdk = Find-SdkTools
  if (-not $sdk) {
    Remove-Folder $dist
    Write-Warning "Windows SDK (makeappx.exe e signtool.exe) não encontrado: o app será gerado sem a extensão do menu do Windows 11."
    exit 0
  }
  Write-Host "== Gerando a extensão do menu do Windows 11 ==" -ForegroundColor Cyan
  Build-Extension $sdk
  Write-Host "Extensão do menu pronta em $dist" -ForegroundColor Green
  exit 0
} catch {
  Write-Host "Extensão do menu: $($_.Exception.Message)" -ForegroundColor Red
  exit 1
}
