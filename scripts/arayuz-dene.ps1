# Uygulamayı geçici olarak kurar ve normal yetkiyle açar. Enter'a basınca tamamen kaldırır.
# Kurarken ve kaldırırken birer kez yönetici izni ister.
$exe = "$(Split-Path $PSScriptRoot)\target\release\mydpi-service.exe"
if (-not (Test-Path $exe)) { throw 'Önce derle: cargo build --release' }
function Invoke-Setup($what) {
    $p = Start-Process $exe -ArgumentList $what -Verb RunAs -WindowStyle Hidden -Wait -PassThru
    if ($p.ExitCode) { throw "$what başarısız (kod $($p.ExitCode))" }
}
try {
    Invoke-Setup 'install'
    Start-Process "$env:ProgramFiles\MyDpi\mydpi-app.exe"
    Write-Host 'Uygulama açıldı. Pencereyi kapatırsan motor arkada çalışmayı sürdürür.' -ForegroundColor Green
    while ((Read-Host "Pencereyi yeniden açmak için A yazıp Enter'a, kaldırmak için yalnızca Enter'a bas").Trim() -eq 'a') {
        Start-Process "$env:ProgramFiles\MyDpi\mydpi-app.exe"
    }
} finally {
    Remove-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name MyDpi -ErrorAction SilentlyContinue
    Invoke-Setup 'uninstall'
    Write-Host 'Kaldırıldı.' -ForegroundColor Green
}
