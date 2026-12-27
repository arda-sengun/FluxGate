# Arayüz denemesinin yönetici yetkisi isteyen yarısı: servisi kurar, öbür yarı (arayuz-servis-test.mjs)
# bitene kadar bekler, kaldırır. Yalnızca adı belli dört şeyi yapar: motoru çökertmek, motoru dışarıdan
# kapatmak, gözetmeni öldürmek, servisi yeniden başlatmak.
# Kullanım: arayuz-yonetici.ps1 <mydpi-service.exe> <haberleşme klasörü>
param([string]$Exe, [string]$Dir)
$ErrorActionPreference = 'Stop'
function Say($name, $text = '') { [IO.File]::WriteAllText("$Dir\$name", $text) }
function Get-Proc($mode) { Get-CimInstance Win32_Process -Filter "Name='mydpi-service.exe'" | Where-Object { $_.CommandLine -match "$mode`"?\s*$" } }
Add-Type -Namespace T -Name Nt -MemberDefinition '[DllImport("kernel32.dll")] public static extern bool TerminateProcess(IntPtr h, int code);'
# Süreç nesnesi elde tutulur: bırakılırsa çöp toplayıcı tutamacı kapatıyor, çağrı sessizce boşa gidiyordu.
function Stop-WithCode($id, $code) {
    $p = Get-Process -Id $id
    if (-not [T.Nt]::TerminateProcess($p.Handle, $code)) { throw "süreç $id sonlandırılamadı" }
    [GC]::KeepAlive($p)
}
$ends = @{ 'cokert-engine' = 'engine', 0xC0000005; 'kapat-engine' = 'engine', 1; 'oldur-service' = 'service', 1 }
$report = 'BAŞARILI'
try {
    & $Exe install
    if ($LASTEXITCODE) { throw 'kurulum başarısız' }
    Say 'kuruldu'
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while (-not (Test-Path "$Dir\bitti") -and $clock.Elapsed.TotalMinutes -lt 8) {
        foreach ($flag in $ends.Keys) {
            if (Test-Path "$Dir\$flag") {
                Remove-Item "$Dir\$flag"
                $mode, $code = $ends[$flag]
                Get-Proc $mode | ForEach-Object { Stop-WithCode $_.ProcessId $code }
            }
        }
        if (Test-Path "$Dir\yeniden-baslat") { Restart-Service MyDpi; Remove-Item "$Dir\yeniden-baslat" }
        Start-Sleep -Milliseconds 100
    }
    if (-not (Test-Path "$Dir\bitti")) { $report = 'süre doldu' }
} catch { $report = "HATA: $($_.Exception.Message)" }
finally {
    if (Test-Path "$env:ProgramFiles\MyDpi\service.log") { Copy-Item "$env:ProgramFiles\MyDpi\service.log" "$Dir\servis.log" }
    & $Exe uninstall; $code = $LASTEXITCODE
    $left = @(Get-Service MyDpi -ErrorAction SilentlyContinue).Count + [int](Test-Path "$env:ProgramFiles\MyDpi") + @(Get-CimInstance Win32_SystemDriver -Filter "Name='WinDivert'").Count
    if ($code -or $left) { $report += "; kaldırma kodu $code, kalan $left" }
    Say 'kaldirildi' $report
}
