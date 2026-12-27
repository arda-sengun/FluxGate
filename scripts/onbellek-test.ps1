# MyDpi açılmadan önce sahte adresi öğrenmiş Chrome (ve varsa açık Discord) kurtuluyor mu,
# gerekmediğinde uygulamaların bağlantıları rahat bırakılıyor mu?
# Node 22+ ve Chrome ister. Yönetici yetkisini kendisi ister; sonunda her şeyi kaldırır.
param([string]$Exe = "$(Split-Path $PSScriptRoot)\target\debug\mydpi-service.exe", [string]$Events)
function Note($what) { [IO.File]::AppendAllText($Events, "$((Get-Date).ToString('o')) $what`r`n") }
if (-not $Events) {
    $Events = "$env:TEMP\mydpi-onbellek-$PID.txt"
    $p = Start-Process powershell.exe -Verb RunAs -WindowStyle Hidden -PassThru -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass',
        '-File', "`"$PSCommandPath`"", '-Exe', "`"$Exe`"", '-Events', "`"$Events`""
    while (-not (Test-Path $Events) -and -not $p.HasExited) { Start-Sleep -Milliseconds 100 }
    $key = 'SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\chrome.exe'
    $chrome = 'HKLM:', 'HKCU:' | ForEach-Object { (Get-ItemProperty "$_\$key" -ErrorAction SilentlyContinue).'(default)' } |
        Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
    [Console]::OutputEncoding = [Text.Encoding]::UTF8
    node "$PSScriptRoot\onbellek-test.mjs" $chrome $Events
    $code = $LASTEXITCODE
    $bad = Get-Content $Events -Encoding UTF8 | Select-String 'HATA'
    Get-Content $Events -Encoding UTF8 | Select-String 'bildirim,'
    Remove-Item $Events
    if ($bad) { $bad; $code = 1 }
    exit $code
}
# Windows'un "adres değişti" bildirimlerini, Chrome'un da kullandığı çağrıyla sayar.
# .NET'in NetworkAddressChanged olayı yerel arayüzdeki değişikliği görmüyor.
Add-Type -Namespace MyDpi -Name Signals -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("iphlpapi.dll")] static extern int NotifyAddrChange(System.IntPtr h, System.IntPtr o);
static int count;
public static void Start() {
    var t = new System.Threading.Thread(() => { while (NotifyAddrChange(System.IntPtr.Zero, System.IntPtr.Zero) == 0) System.Threading.Interlocked.Increment(ref count); });
    t.IsBackground = true; t.Start();
}
public static int Take() { return System.Threading.Interlocked.Exchange(ref count, 0); }
'@
$installed = $false
try {
    [MyDpi.Signals]::Start()
    Note 'hazırlık'; Start-Sleep -Seconds 14
    Note 'boşta'; Start-Sleep -Seconds 3
    $installed = $true
    & $Exe install
    if ($LASTEXITCODE -ne 0) { throw 'Kurulum başarısız.' }
    [void]([MyDpi.Signals]::Take())
    # Kimse sahte adrese gitmezken açılış uygulamalara dokunmamalı. Hazırlıktan kalan bir istek
    # hâlâ sürüyor olabilir; bu yüzden kimin gittiği bildirimden bağımsız, Windows'tan okunur.
    Start-Service MyDpi -ErrorAction Stop
    $t = Get-Date; $who = @{}
    while (((Get-Date) - $t).TotalSeconds -lt 7) {
        Get-NetTCPConnection -RemoteAddress '195.175.254.2' -RemotePort 443 -State SynSent -ErrorAction SilentlyContinue |
            ForEach-Object { $who["$((Get-Process -Id $_.OwningProcess -ErrorAction SilentlyContinue).Name):$($_.LocalPort)"] = 1 }
        Start-Sleep -Milliseconds 100
    }
    $n = [MyDpi.Signals]::Take(); Note "bildirim, ilk açılış: $n; sahte adrese giden: $(if ($who.Count) { $who.Keys -join ' ' } else { 'yok' })"
    if ($n -and -not $who.Count) { Note 'HATA: gereksiz bildirim' }
    $sent = [bool]$n
    # Eski adresi hatırlayan Chrome siteye girince bildirim gitmeli ve site açılmalı.
    Note 'MyDpi açık'; Start-Sleep -Seconds 16
    $n = [MyDpi.Signals]::Take(); Note "bildirim, Chrome sahte adrese gidince: $n"
    if (-not $n -and -not $sent) { Note 'HATA: bildirim gitmedi' }
    # Uygulamalar gerçek adresi biliyorken aç-kapat onları etkilememeli.
    Note 'boşta'; Restart-Service MyDpi -ErrorAction Stop
    Note 'yeniden açılış'; Start-Sleep -Seconds 12
    $n = [MyDpi.Signals]::Take(); Note "bildirim, yeniden açılış: $n"
    if ($n) { Note 'HATA: gereksiz bildirim' }
    if (Select-String -Path "$env:ProgramFiles\MyDpi\service.log" -Pattern 'bildirilemedi' -ErrorAction SilentlyContinue) { Note 'HATA: motor bildirimi gönderemedi' }
    if (Get-NetIPAddress -IPAddress '127.83.17.5' -ErrorAction SilentlyContinue) { Note 'HATA: geçici adres silinmemiş' }
} catch { Note "HATA: $($_.Exception.Message)" }
finally { if ($installed) { & $Exe uninstall }; Note 'bitti' }
