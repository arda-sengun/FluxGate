# Kurulum programının "başka bir araç aynı sürücüyü kullanıyor" denetimini sınar. Yönetici yetkisi
# istemez, hiçbir şey kurmaz: sahte servis kayıtlarını kullanıcının kendi kayıt anahtarına yazar, bitince siler.
# Kullanım: catisma-test.ps1 <makensis.exe>
param([string]$MakeNsis)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot; $key = 'HKCU:\Software\FluxGate-deneme'
$dir = Join-Path ([IO.Path]::GetTempPath()) "fluxgate-catisma-$PID"; [void](New-Item -ItemType Directory $dir)
$script:ok = $true
function Test-That($cond, $what) { if (-not $cond) { $script:ok = $false }; "[{0}] {1}" -f $(if ($cond) { 'GEÇTİ' } else { 'KALDI' }), $what }
function New-Setup($name, $services) {
    $nsi = @"
Unicode true
RequestExecutionLevel user
!include LogicLib.nsh
!define NAME "FluxGate"
$services
Name "FluxGate catisma denemesi"
OutFile "$dir\$name.exe"
InstallDir "`$PROGRAMFILES64\MyDpi"
Page instfiles
LoadLanguageFile "`${NSISDIR}\Contrib\Language files\Turkish.nlf"
LoadLanguageFile "`${NSISDIR}\Contrib\Language files\English.nlf"
!include "$root\kurulum\catisma.nsh"
Function .onInit
  Call CheckConflicts
FunctionEnd
Section
  SetAutoClose true
SectionEnd
"@
    [IO.File]::WriteAllText("$dir\$name.nsi", $nsi, (New-Object Text.UTF8Encoding $true))
    & $MakeNsis /V2 /WX "$dir\$name.nsi" | Out-Host
    if ($LASTEXITCODE) { throw "$name derlenemedi" }
    "$dir\$name.exe"
}
function Set-Services($table) {
    if (Test-Path $key) { Remove-Item $key -Recurse }
    foreach ($n in $table.Keys) { [void](New-Item "$key\$n" -Force); Set-ItemProperty "$key\$n" ImagePath $table[$n] }
}
function Get-Code($exe) { (Start-Process $exe '/S' -Wait -PassThru).ExitCode }
$ours = "\??\$env:ProgramFiles\MyDpi\WinDivert64.sys"; $other = '\??\C:\Araclar\goodbyedpi\x86_64\WinDivert64.sys'; $gdpi = '"C:\Araclar\goodbyedpi\x86_64\goodbyedpi.exe" -5'
try {
    $exe = New-Setup 'sahte' "!define SERVICES 'HKCU `"Software\FluxGate-deneme'"
    $cases = @(
        @('hiçbir araç yok', @{}, 0), @('yalnızca kendi sürücümüz (güncelleme)', @{ WinDivert = $ours }, 0),
        @('kendi sürücümüz, büyük harfle', @{ WinDivert = $ours.ToUpperInvariant() }, 0),
        @('GoodbyeDPI hizmeti', @{ GoodbyeDPI = $gdpi }, 1), @('GoodbyeDPI hizmeti ve sürücüsü', @{ GoodbyeDPI = $gdpi; WinDivert = $other }, 1),
        @('pencereyle açılmış araç', @{ WinDivert = $other }, 1), @('eski sürücü', @{ 'WinDivert1.4' = $other }, 1),
        @('kendi sürücümüz ve eski sürücü', @{ WinDivert = $ours; 'WinDivert1.4' = $other }, 1),
        @('kendi sürücümüz ve GoodbyeDPI hizmeti', @{ WinDivert = $ours; GoodbyeDPI = $gdpi }, 1))
    foreach ($c in $cases) { Set-Services $c[1]; $code = Get-Code $exe; Test-That ($code -eq $c[2]) "$($c[0]): $(if ($c[2]) { 'kurmaz' } else { 'kurar' }) (kod $code)" }

    Add-Type -Namespace T -Name Win -MemberDefinition @'
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr GetDlgItem(IntPtr h, int id);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, System.Text.StringBuilder s, int n);
[DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
'@
    function Wait-Box($p) { foreach ($i in 1..100) { $p.Refresh(); if ($p.HasExited) { return }; $h = $p.MainWindowHandle; if ($h -ne 0 -and [T.Win]::GetDlgItem($h, 4) -ne 0) { return $h }; Start-Sleep -Milliseconds 50 } }
    function Get-Text($h) { $b = New-Object Text.StringBuilder 2000; [void][T.Win]::GetWindowText([T.Win]::GetDlgItem($h, 0xFFFF), $b, 2000); $b.ToString() }
    foreach ($c in @(, @('GoodbyeDPI', @{ GoodbyeDPI = $gdpi }, 'service_remove.cmd')) + @(, @('sürücü', @{ WinDivert = $other }, 'C:\Araclar\goodbyedpi\x86_64\WinDivert64.sys'))) {
        Set-Services $c[1]; $p = Start-Process $exe -PassThru; [void]$p.Handle
        $h = Wait-Box $p; $text = if ($h) { Get-Text $h }
        Test-That ($text -and $text.Contains($c[2]) -and -not $text.Contains('\??\')) "$($c[0]) uyarısı ne yapılacağını söylüyor"
        "    " + ($text -replace '\s+', ' ')
        # Araç kaldırılmadan yeniden denenirse aynı uyarı, kaldırıldıktan sonra kurulum.
        [void][T.Win]::PostMessage($h, 0x111, [IntPtr]4, [IntPtr]::Zero); Start-Sleep -Milliseconds 400
        $again = Wait-Box $p; Test-That ($null -ne $again) 'kaldırılmadan yeniden denenince yine uyarır'
        Set-Services @{}; if ($again) { [void][T.Win]::PostMessage($again, 0x111, [IntPtr]4, [IntPtr]::Zero) }
        $done = $p.WaitForExit(8000); Test-That ($done -and $p.ExitCode -eq 0) 'kaldırılınca yeniden dene ile devam eder'
        if (-not $done) { $p.Kill() }
    }
    # Gerçek servis kayıtlarıyla: yalnızca okur.
    $code = Get-Code (New-Setup 'gercek' '')
    "[BİLGİ] bu bilgisayarın gerçek kayıtlarıyla: $(if ($code) { 'kurmaz' } else { 'kurar' })"
} finally {
    if (Test-Path $key) { Remove-Item $key -Recurse }
    Remove-Item $dir -Recurse -Force -ErrorAction SilentlyContinue
}
"SONUÇ: $(if ($script:ok) { 'BAŞARILI' } else { 'BAŞARISIZ' })"
