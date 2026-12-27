# Kurulum programını gerçekten kurar, günceller ve kaldırır. Motoru ve sürücüyü HİÇ açmaz.
# Yönetici olarak: kurulum-test.ps1 <kurulum.exe> <çıktı klasörü>
param([string]$Setup, [string]$Dir)
$ErrorActionPreference = 'Stop'
$start = Get-Date
$inst = "$env:ProgramFiles\MyDpi"; $link = "$env:ProgramData\Microsoft\Windows\Start Menu\Programs\FluxGate.lnk"
$arp = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\MyDpi'; $run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$user = "$env:APPDATA\app.mydpi.desktop", "$env:LOCALAPPDATA\app.mydpi.desktop"
$lines = New-Object Collections.Generic.List[string]; $script:failed = 0
function Test-That($ok, $what, $detail = '') {
    if (-not $ok) { $script:failed++ }
    $lines.Add($(if ($ok) { "[GEÇTİ] $what" } else { "[KALDI] $what : $detail" }))
    [IO.File]::WriteAllLines("$Dir\kurulum.txt", $lines)
}
function Wait-For($seconds, $test) {
    $c = [Diagnostics.Stopwatch]::StartNew()
    while ($c.Elapsed.TotalSeconds -lt $seconds) { if (& $test) { return [math]::Max(0.1, [math]::Round($c.Elapsed.TotalSeconds, 1)) }; Start-Sleep -Milliseconds 200 }
    return $null
}
function Get-Info { Get-CimInstance Win32_Service -Filter "Name='MyDpi'" }
function Get-Engine { @(Get-CimInstance Win32_Process -Filter "Name='mydpi-service.exe'" | Where-Object { $_.CommandLine -match 'engine"?\s*$' }).Count + @(Get-CimInstance Win32_SystemDriver -Filter "Name='WinDivert'").Count }
function Send-Request($json) {
    $pipe = New-Object IO.Pipes.NamedPipeClientStream('.', 'MyDpi', [IO.Pipes.PipeDirection]::InOut)
    try {
        $pipe.Connect(3000); $bytes = [Text.Encoding]::UTF8.GetBytes("$json`n"); $pipe.Write($bytes, 0, $bytes.Length)
        (New-Object IO.StreamReader($pipe, [Text.Encoding]::UTF8)).ReadLine() | ConvertFrom-Json
    } finally { $pipe.Dispose() }
}
function Test-Window { [int64](Get-Process mydpi-app -ErrorAction SilentlyContinue | Select-Object -First 1).MainWindowHandle -gt 0 }
function Install { $p = Start-Process $Setup '/S' -PassThru -Wait; $p.ExitCode }
Add-Type -Namespace T -Name N -MemberDefinition @'
[DllImport("kernel32.dll")] public static extern IntPtr OpenProcess(uint a, bool i, int p);
[DllImport("kernel32.dll")] public static extern bool CloseHandle(IntPtr h);
[DllImport("advapi32.dll")] public static extern bool OpenProcessToken(IntPtr p, uint a, out IntPtr t);
[DllImport("advapi32.dll")] public static extern bool GetTokenInformation(IntPtr t, int c, out int v, int n, out int r);
public static int Elevated(int pid) { IntPtr p = OpenProcess(0x1000, false, pid), t; int v = -1, r; if (OpenProcessToken(p, 8, out t)) { GetTokenInformation(t, 20, out v, 4, out r); CloseHandle(t); } CloseHandle(p); return v; }
'@

$clean = -not ((Get-Info) -or (Test-Path $inst) -or (Test-Path $arp) -or (Test-Path $link))
Test-That $clean 'başlangıçta kurulu değil'
if (-not $clean) { [IO.File]::WriteAllText("$Dir\bitti", 'zaten kurulu, dokunulmadı'); exit 1 }
try {
    # ---- kurma
    $code = Install; Test-That ($code -eq 0) 'sessiz kurulum' $code
    $s = Get-Info
    Test-That ($s.StartMode -eq 'Auto' -and $s.State -eq 'Stopped') 'servis Windows ile başlayacak, şu an çalışmıyor' "$($s.StartMode) $($s.State)"
    Test-That ($s.PathName -eq "`"$inst\mydpi-service.exe`" service") 'servis yolu tırnaklı' $s.PathName
    Test-That ((Get-Content "$inst\istenen") -eq 'kapali') 'motor kapalı gelir'
    Test-That (Test-Path $link) 'Başlat menüsü kısayolu'
    Test-That ((Get-ItemProperty $arp).DisplayName -eq 'FluxGate') 'Ayarlar > Uygulamalar kaydı'
    $weak = foreach ($f in @($inst) + (Get-ChildItem $inst).FullName) { (Get-Acl $f).Access | Where-Object { $_.AccessControlType -eq 'Allow' -and $_.IdentityReference -notmatch 'SYSTEM|TrustedInstaller|Administrators|Yöneticiler|CREATOR OWNER' -and ([int]$_.FileSystemRights -band 0x000D0156) } }
    Test-That (-not $weak) 'dosyaları normal kullanıcı değiştiremez' "$($weak.IdentityReference)"

    # ---- bilgisayar açılışı gibi, sonra pencere
    Start-Service MyDpi; Start-Sleep 2
    Test-That ((Get-Service MyDpi).Status -eq 'Running' -and -not (Get-Engine)) 'açılıştaki gibi başlayınca motor kapalı kaldı'
    Start-Process "$env:windir\explorer.exe" "`"$inst\mydpi-app.exe`""
    $found = Wait-For 15 { Test-Window }
    Test-That $found "pencere açıldı ($found sn)"
    $app = Get-Process mydpi-app -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($app) { Test-That ([T.N]::Elevated($app.Id) -eq 0) 'kurulumdan açılan pencere yönetici değil' ([T.N]::Elevated($app.Id)) }

    # ---- ayarlar ve güncelleme
    $config = (Send-Request '{"cmd":"wait","seen":0}').Ok.config
    Test-That $config.boot '"Windows ile başlat" baştan açık'
    $config.exceptions = @('ornek.com'); $config.boot = $false
    $reply = Send-Request ('{"cmd":"configure","config":' + ($config | ConvertTo-Json -Compress -Depth 6) + '}')
    Test-That ($reply.Ok -and (Get-Info).StartMode -eq 'Manual') '"Windows ile başlat" kapatılınca servis başlamayacak' "$($reply.Err) $((Get-Info).StartMode)"
    $code = Install; Test-That ($code -eq 0) 'açıkken üstüne kurulum' $code
    Test-That ((Get-Info).StartMode -eq 'Manual') 'güncelleme seçimi korudu' (Get-Info).StartMode
    Test-That (-not (Get-Process mydpi-app -ErrorAction SilentlyContinue)) 'güncelleme eski pencereyi kapattı'
    Test-That (Wait-For 5 { (Get-Service MyDpi).Status -eq 'Running' }) 'güncelleme servisi yeniden başlattı'
    $config = (Send-Request '{"cmd":"wait","seen":0}').Ok.config
    Test-That ($config.exceptions -contains 'ornek.com') 'güncelleme ayarları korudu'
    $config.boot = $true; [void](Send-Request ('{"cmd":"configure","config":' + ($config | ConvertTo-Json -Compress -Depth 6) + '}'))
    Test-That ((Get-Info).StartMode -eq 'Auto') 'yeniden açılınca başlayacak' (Get-Info).StartMode

    # ---- pencere kapanınca servis kendini kapatır
    Start-Process "$env:windir\explorer.exe" "`"$inst\mydpi-app.exe`""
    [void](Wait-For 15 { Test-Window }); Start-Sleep 3
    [void](Get-Process mydpi-app).CloseMainWindow()
    $t = Wait-For 34 { (Get-Service MyDpi).Status -eq 'Stopped' }
    Test-That $t "pencere kapandıktan sonra servis kendini kapattı ($t sn)"

    # Kaldırma, pencere açıkken denensin.
    Start-Process "$env:windir\explorer.exe" "`"$inst\mydpi-app.exe`""
    [void](Wait-For 15 { Test-Window })
} catch { Test-That $false 'beklenmeyen hata' "$($_.Exception.Message) satır $($_.InvocationInfo.ScriptLineNumber)" }
finally {
    # ---- kaldırma
    $gone = $null
    if (Test-Path "$inst\kaldir.exe") {
        New-ItemProperty $run -Name MyDpi -Value 'kurulum-test' -Force | Out-Null
        Start-Process "$inst\kaldir.exe" '/S' -Wait
        $gone = Wait-For 40 { -not (Test-Path $arp) -and -not (Test-Path $inst) }
        # Kaldırıcının geçici kopyası kullanıcı klasörlerini en son siler.
        [void](Wait-For 20 { -not ($user | Where-Object { Test-Path $_ }) })
    }
    Test-That $gone "sessiz kaldırma ($gone sn)"
    Start-Sleep 1
    Test-That (-not (Get-Info)) 'servis kalmadı'
    Test-That (-not (Test-Path $link)) 'kısayol kalmadı'
    Test-That (-not (Get-ItemProperty $run -Name MyDpi -ErrorAction SilentlyContinue)) 'oturum açılışı kaydı kalmadı'
    Test-That (-not ($user | Where-Object { Test-Path $_ })) 'kullanıcı klasörleri kalmadı' "$($user | Where-Object { Test-Path $_ })"
    Test-That (-not (Get-Process mydpi* -ErrorAction SilentlyContinue)) 'süreç kalmadı'
    $loads = @(Get-WinEvent -FilterHashtable @{ LogName = 'System'; Id = 7045; StartTime = $start } -ErrorAction SilentlyContinue | Where-Object { $_.Message -match 'WinDivert' }).Count
    Test-That ($loads -eq 0 -and -not (Get-Engine)) 'sürücü hiç yüklenmedi' $loads
    $lines.Add("SONUÇ: $(if ($script:failed) { "$($script:failed) KALDI" } else { 'BAŞARILI' }), $([int]((Get-Date) - $start).TotalSeconds) sn")
    [IO.File]::WriteAllLines("$Dir\kurulum.txt", $lines); [IO.File]::WriteAllText("$Dir\bitti", '')
}
