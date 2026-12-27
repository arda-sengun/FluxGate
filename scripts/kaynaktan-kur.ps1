# Kaynağı derler, kurulum programını yapar ve açar. Depodaki kaynaktan-kur.cmd bunu çağırır.
# Hiçbir şey indirip kurmaz: eksik araç varsa adını ve resmî kurma komutunu yazar, durur.
# -YalnizDerle: kurulum programını açmadan bırakır.
param([string]$MakeNsis, [switch]$YalnizDerle)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$pf86 = ${env:ProgramFiles(x86)}

$missing = @()
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
if (-not (Test-Path "$cargoHome\bin\cargo.exe")) {
    $missing += , @('Rust', 'winget install Rustlang.Rustup')
}
$vswhere = "$pf86\Microsoft Visual Studio\Installer\vswhere.exe"
$tools = if (Test-Path $vswhere) {
    & $vswhere -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
}
if (-not $tools) {
    $missing += , @('Visual Studio C++ Build Tools', ('winget install Microsoft.VisualStudio.2022.BuildTools --override ' +
            '"--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"'))
}
if (-not $MakeNsis) {
    $places = @("$pf86\NSIS\makensis.exe", "$env:ProgramFiles\NSIS\makensis.exe",
        (Get-Command makensis.exe -ErrorAction SilentlyContinue).Source)
    $MakeNsis = $places | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
}
if (-not $MakeNsis -or -not (Test-Path $MakeNsis)) { $missing += , @('NSIS 3', 'winget install NSIS.NSIS') }

if ($missing) {
    Write-Host 'Eksik araçlar var. Kurup bu dosyayı yeniden çalıştır.'
    Write-Host 'Some tools are missing. Install them, then run this file again.'
    foreach ($m in $missing) { Write-Host "`n  $($m[0])`n    $($m[1])" }
    exit 1
}

Write-Host 'Derleniyor, ilk seferinde birkaç dakika sürer. / Building, the first time takes a few minutes.'
& "$PSScriptRoot\paketle.ps1" -MakeNsis $MakeNsis
$setup = Get-ChildItem "$root\target\paket\cikti\FluxGate-*-kurulum.exe" | Select-Object -First 1
if ($YalnizDerle) { exit 0 }
Write-Host 'Kurulum programı açılıyor. / Opening the installer.'
Start-Process $setup.FullName
