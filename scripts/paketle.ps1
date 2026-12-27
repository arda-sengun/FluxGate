# Yayın dosyalarını derler, denetler ve makensis verilirse kurulum programını yapar.
# Çıktı: target\paket\cikti
param([string]$MakeNsis)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$version = [regex]::Match((Get-Content "$root\Cargo.toml" -Raw), '(?m)^version = "([\d.]+)"').Groups[1].Value
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
$rustupHome = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { "$env:USERPROFILE\.rustup" }
# Çalışma zamanı programın içinde: başka bilgisayarda vcruntime140.dll aranmasın.
# Derleyenin klasör yolları programda kalmasın.
$flags = @('-C', 'target-feature=+crt-static', '--remap-path-prefix', "$root=mydpi",
    '--remap-path-prefix', "$cargoHome=cargo", '--remap-path-prefix', "$rustupHome=rustup")
$env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]0x1f
$env:CARGO_TARGET_DIR = "$root\target\paket"
Push-Location $root
try {
    & "$cargoHome\bin\cargo.exe" build --release --locked --quiet -p mydpi-app -p mydpi-service
    if ($LASTEXITCODE) { throw 'derleme başarısız' }
} finally {
    Pop-Location
    Remove-Item Env:CARGO_ENCODED_RUSTFLAGS, Env:CARGO_TARGET_DIR
}

$stage = "$root\target\paket\dosyalar"; $out = "$root\target\paket\cikti"
foreach ($d in $stage, $out) { if (Test-Path $d) { Remove-Item $d -Recurse }; [void](New-Item -ItemType Directory $d) }
Copy-Item "$root\target\paket\release\mydpi-app.exe", "$root\target\paket\release\mydpi-service.exe",
    "$root\vendor\windivert\WinDivert.dll", "$root\vendor\windivert\WinDivert64.sys" $stage
Copy-Item "$root\LICENSE" "$stage\LICENSE.txt"
Copy-Item "$root\vendor\windivert\LICENSE" "$stage\WinDivert-LICENSE.txt"
Copy-Item "$root\THIRD-PARTY-LICENSES.txt" $stage

foreach ($f in 'mydpi-app.exe', 'mydpi-service.exe') {
    $text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes("$stage\$f"))
    if ($text -match '(?i)vcruntime140|msvcp140') { throw "$f ek çalışma zamanı istiyor" }
    $user = [regex]::Escape($env:USERNAME)
    if ($text -match "(?i)[\\/]Users[\\/]$user") { throw "$f içinde yerel klasör yolu var" }
}
if (-not $MakeNsis) { Write-Host "Dosyalar hazır: $stage (kurulum programı için -MakeNsis <makensis.exe>)"; return }
$setup = "$out\FluxGate-$version-kurulum.exe"
& $MakeNsis /V2 /WX /INPUTCHARSET UTF8 "/DVERSION=$version" "/DSTAGE=$stage" "/DOUT=$setup" "$root\kurulum\fluxgate.nsi"
if ($LASTEXITCODE) { throw 'kurulum programı yapılamadı' }
$hash = (Get-FileHash $setup -Algorithm SHA256).Hash.ToLower()
[IO.File]::WriteAllText("$out\SHA256SUMS", "$hash  $(Split-Path $setup -Leaf)`n")
Write-Host "$setup`n$hash"
