# Servisi kurar, motoru ve gözetmeni öldürür/dondurur, internetin durumunu ölçer, kaldırır.
# Yönetici yetkisi ister. Kullanım: crash-test.ps1 <mydpi-service.exe> <rapor> [-Donma]
# -Donma: yalnızca donan motor; motor altı yerine iki kez açılır.
param([string]$Exe, [string]$Out, [switch]$Donma)
$ErrorActionPreference = 'Stop'
$script:ok = $true
$lines = New-Object Collections.Generic.List[string]
function Add-Line($s) { $lines.Add($s); [IO.File]::WriteAllLines($Out, $lines) }
function Test-That($cond, $what) { if (-not $cond) { $script:ok = $false }; Add-Line ("[{0}] {1}" -f $(if ($cond) { 'GEÇTİ' } else { 'KALDI' }), $what) }
$curl = "$env:SystemRoot\System32\curl.exe"
function Get-Site($url, $max = 8) {
    $r = & $curl -s -o NUL -m $max -w '%{http_code} %{time_total}' $url
    $f = $r -split ' '
    [pscustomobject]@{ Ok = ($LASTEXITCODE -eq 0 -and $f[0] -ne '000'); Sec = [double]::Parse($f[1], [Globalization.CultureInfo]::InvariantCulture) }
}
function Get-Proc($mode) { Get-CimInstance Win32_Process -Filter "Name='mydpi-service.exe'" | Where-Object { $_.CommandLine -match "$mode`"?\s*$" } }
function Test-Driver { $null -ne (Get-CimInstance Win32_SystemDriver -Filter "Name='WinDivert'") }
function Wait-Until($what, $limit, [scriptblock]$cond) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.Elapsed.TotalSeconds -lt $limit) { if (& $cond) { return [math]::Round($sw.Elapsed.TotalSeconds, 1) }; Start-Sleep -Milliseconds 150 }
    return $null
}
$discord = { (Get-Site 'https://discord.com/' 4).Ok }
Add-Type -Namespace T -Name Nt -MemberDefinition '[DllImport("ntdll.dll")] public static extern int NtSuspendProcess(IntPtr h); [DllImport("kernel32.dll")] public static extern bool TerminateProcess(IntPtr h, int code);'
# Süreç nesnesi elde tutulur: bırakılırsa çöp toplayıcı tutamacı kapatıyor, çağrı sessizce boşa gidiyordu.
function Stop-WithCode($id, $code) {
    $p = Get-Process -Id $id
    if (-not [T.Nt]::TerminateProcess($p.Handle, $code)) { throw "süreç $id sonlandırılamadı" }
    [GC]::KeepAlive($p)
}
function Suspend-Proc($id) {
    $p = Get-Process -Id $id
    $r = [T.Nt]::NtSuspendProcess($p.Handle)
    if ($r) { throw ('süreç {0} dondurulamadı: 0x{1:X8}' -f $id, $r) }
    [GC]::KeepAlive($p)
}
try {
    & $Exe install; Test-That ($LASTEXITCODE -eq 0) 'kurulum'
    Test-That (-not (& $discord)) 'servis kapalıyken discord.com açılmıyor'
    Start-Service MyDpi
    $t = Wait-Until 'discord' 15 $discord; Test-That ($null -ne $t) "servis açıkken discord.com açıldı ($t sn)"

    if (-not $Donma) {
    Add-Line '== Motor çöktü'
    $old = (Get-Proc engine).ProcessId; Stop-WithCode $old 0xC0000005
    $s = Get-Site 'https://example.com/'; Test-That $s.Ok "hemen ardından example.com $($s.Sec) sn"
    $t = Wait-Until 'motor' 15 { $p = Get-Proc engine; $p -and $p.ProcessId -ne $old }; Test-That ($null -ne $t) "motor yeniden başladı ($t sn)"
    $t = Wait-Until 'discord' 15 $discord; Test-That ($null -ne $t) "discord.com yeniden açıldı ($t sn)"

    }
    Add-Line '== Motor donduruldu'
    $old = (Get-Proc engine).ProcessId; Suspend-Proc $old
    $s = Get-Site 'https://example.com/' 15; Test-That $s.Ok "donmuşken başlatılan example.com $($s.Sec) sn içinde açıldı"
    $t = Wait-Until 'bekçi' 10 { -not (Get-Process -Id $old -ErrorAction SilentlyContinue) }; Test-That ($null -ne $t) 'bekçi donmuş motoru kapattı'
    $s = Get-Site 'https://example.com/'; Test-That ($s.Ok -and $s.Sec -lt 3) "sonrasında example.com $($s.Sec) sn"
    $t = Wait-Until 'discord' 15 $discord; Test-That ($null -ne $t) "discord.com yeniden açıldı ($t sn)"

    if (-not $Donma) {
    Add-Line '== Gözetmen zorla öldürüldü'
    $old = (Get-Proc engine).ProcessId; Stop-Process -Id (Get-Proc service).ProcessId -Force
    $s = Get-Site 'https://example.com/'; Test-That $s.Ok "hemen ardından example.com $($s.Sec) sn"
    Test-That (-not (Get-Process -Id $old -ErrorAction SilentlyContinue)) 'motor da onunla kapandı'
    $t = Wait-Until 'servis' 20 { (Get-Service MyDpi).Status -eq 'Running' }; Test-That ($null -ne $t) "Windows servisi yeniden başlattı ($t sn)"
    $t = Wait-Until 'discord' 15 $discord; Test-That ($null -ne $t) "discord.com yeniden açıldı ($t sn)"

    Add-Line '== Motor donmuşken gözetmen öldürüldü'
    $old = (Get-Proc engine).ProcessId; Suspend-Proc $old; Stop-Process -Id (Get-Proc service).ProcessId -Force
    $s = Get-Site 'https://example.com/' 20; Test-That $s.Ok "o anda başlatılan example.com $($s.Sec) sn içinde açıldı"
    $t = Wait-Until 'eski motor' 15 { -not (Get-Process -Id $old -ErrorAction SilentlyContinue) }; Test-That ($null -ne $t) 'donmuş motor kapatıldı'
    $t = Wait-Until 'discord' 15 $discord; Test-That ($null -ne $t) "discord.com yeniden açıldı ($t sn)"

    Add-Line '== Motoru başka bir program kapattı'
    Stop-Process -Id (Get-Proc engine).ProcessId -Force
    $t = Wait-Until 'sürücü' 5 { -not (Test-Driver) }; Test-That ($null -ne $t) "sürücü kalktı ($t sn)"
    $t = Wait-Until 'motor' 8 { (Get-Proc engine) -or (Test-Driver) }; Test-That ($null -eq $t) 'motor 8 sn boyunca kendiliğinden açılmadı'
    Test-That ((Get-Service MyDpi).Status -eq 'Running') 'servis çalışmayı sürdürüyor'
    $s = Get-Site 'https://example.com/'; Test-That $s.Ok "example.com $($s.Sec) sn"
    Restart-Service MyDpi
    $t = Wait-Until 'discord' 15 $discord; Test-That ($null -ne $t) "servis yeniden başlayınca discord.com açıldı ($t sn)"

    }
    Add-Line '== Normal kapanma'
    $sw = [Diagnostics.Stopwatch]::StartNew(); Stop-Service MyDpi; $ms = $sw.ElapsedMilliseconds
    Test-That (-not (Test-Driver)) "servis durdu, sürücü kalktı ($ms ms)"
    Test-That (-not (Get-Proc engine)) 'motor süreci kalmadı'
    $s = Get-Site 'https://example.com/'; Test-That $s.Ok "example.com $($s.Sec) sn"
    Test-That (-not (& $discord)) 'discord.com yine eski (engelli) halinde'
    Add-Line '-- servis günlüğü'
    Get-Content "$env:ProgramFiles\MyDpi\service.log" -Encoding UTF8 | ForEach-Object { Add-Line "   $_" }
} catch { $script:ok = $false; Add-Line "HATA: $($_.Exception.Message)" }
finally {
    & $Exe uninstall; $code = $LASTEXITCODE
    $left = @(Get-Service MyDpi -ErrorAction SilentlyContinue).Count + [int](Test-Path "$env:ProgramFiles\MyDpi") + [int](Test-Driver)
    Test-That ($code -eq 0 -and $left -eq 0) 'kaldırma: servis, klasör ve sürücü kalmadı'
    Add-Line "SONUÇ: $(if ($script:ok) { 'BAŞARILI' } else { 'BAŞARISIZ' })"
}
