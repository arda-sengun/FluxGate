# Motoru ve gözetmeni art arda zorla öldürür; her seferinde motorun yeniden
# açılabildiğini denetler. İlk açılamamada durur. Yönetici yetkisi ister.
# Kullanım: stress-test.ps1 <mydpi-service.exe> <rapor> [tur]
param([string]$Exe, [string]$Out, [int]$Rounds = 15)
$ErrorActionPreference = 'Stop'
$lines = New-Object Collections.Generic.List[string]
function Add-Line($s) { $lines.Add($s); [IO.File]::WriteAllLines($Out, $lines) }
$logFile = "$env:ProgramFiles\MyDpi\service.log"
function Get-Log { if (Test-Path $logFile) { @(Get-Content $logFile -Encoding UTF8) } else { @() } }
function Get-Starts { @(Get-Log | Where-Object { $_ -match 'motor çalışıyor' }).Count }
function Get-Engine($mode) { Get-CimInstance Win32_Process -Filter "Name='mydpi-service.exe'" | Where-Object { $_.CommandLine -match "$mode`"?\s*$" } }
function Wait-Start($after) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.Elapsed.TotalSeconds -lt 8) {
        if ((Get-Starts) -gt $after) { return $sw.ElapsedMilliseconds }
        if (@(Get-Log | Where-Object { $_ -match 'açılamadı' }).Count) { return $null }
        Start-Sleep -Milliseconds 50
    }
    return $null
}
$ok = $true
Add-Type -Namespace T -Name Nt -MemberDefinition '[DllImport("kernel32.dll")] public static extern bool TerminateProcess(IntPtr h, int code);'
# Süreç nesnesi elde tutulur: bırakılırsa çöp toplayıcı tutamacı kapatıyor, çağrı sessizce boşa gidiyordu.
function Stop-WithCode($id, $code) {
    $p = Get-Process -Id $id
    if (-not [T.Nt]::TerminateProcess($p.Handle, $code)) { throw "süreç $id sonlandırılamadı" }
    [GC]::KeepAlive($p)
}
try {
    & $Exe install
    Start-Service MyDpi
    if ($null -eq (Wait-Start 0)) { throw 'ilk açılış başarısız' }
    $times = @{ engine = @(); service = @() }
    # Sırayla öldürülür: yalnızca motor art arda 5 kez ölürse gözetmen bilerek
    # bir dakika ara verir; gözetmen yenilenince bu sayaç sıfırlanır.
    :rounds foreach ($i in 1..$Rounds) {
        foreach ($mode in 'engine', 'service') {
            # Her turda ömrünün farklı bir anında ölsün.
            Start-Sleep -Milliseconds (($i * 37) % 400)
            $before = Get-Starts
            # Motor çökmüş gibi biter: dışarıdan kapatılan motor bilerek yeniden açılmaz.
            $code = if ($mode -eq 'engine') { 0xC0000005 } else { 1 }
            Stop-WithCode (Get-Engine $mode).ProcessId $code
            $t = Wait-Start $before
            if ($null -eq $t) { $ok = $false; break rounds }
            $times[$mode] += $t
        }
    }
    foreach ($mode in 'engine', 'service') {
        $sorted = @($times[$mode] | Sort-Object)
        $spread = if ($sorted.Count) { "ortanca $($sorted[[int][math]::Floor($sorted.Count / 2)]) ms, en çok $($sorted[-1]) ms" }
        Add-Line ("[{0}] {1} öldürüldü, {2}/{3} kez geri açıldı: {4}" -f $(if ($sorted.Count -eq $Rounds) { 'GEÇTİ' } else { 'KALDI' }), $mode, $sorted.Count, $Rounds, $spread)
    }
    & "$env:SystemRoot\System32\curl.exe" -s -o NUL -m 6 https://discord.com/
    if ($LASTEXITCODE) { $ok = $false }
    Add-Line "sonda discord.com: curl=$LASTEXITCODE"
    if (-not $ok) { Get-Log | Select-Object -Last 12 | ForEach-Object { Add-Line "   $_" } }
} catch { $ok = $false; Add-Line "HATA: $($_.Exception.Message)" }
finally {
    & $Exe uninstall; if ($LASTEXITCODE) { $ok = $false; Add-Line 'kaldırma başarısız' }
    Add-Line "SONUÇ: $(if ($ok) { 'BAŞARILI' } else { 'BAŞARISIZ' })"
}
