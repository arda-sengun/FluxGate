<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/goruntu/kapak-koyu.svg">
  <img src="docs/goruntu/kapak-acik.svg" width="100%" alt="FluxGate">
</picture>

<h3>One button. Runs quietly in the background.</h3>

A lightweight, open-source network tool for Windows.<br>
It reduces the effect of deep packet inspection (DPI) on new connections.

<p>
  <img src="https://img.shields.io/badge/Licence-GPL--3.0-0b6d78" alt="Licence: GPL-3.0">
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-0b6d78" alt="Windows: 10 | 11">
  <img src="https://img.shields.io/badge/Built%20with-Rust%20%2B%20Tauri-0b6d78" alt="Built with: Rust + Tauri">
  <img src="https://img.shields.io/badge/Telemetry-none-f0553a" alt="Telemetry: none">
</p>

<a href="../../releases"><img src="docs/goruntu/indir-en.svg" height="48" alt="Download FluxGate"></a>

[Install](#install) · [How it works](#how-it-works) · [Tips](#tips) · [Development](#development) · [Türkçe](README.md)

<img src="docs/goruntu/en-acik.png" width="300" alt="The FluxGate window, light theme: a large Turn off button, with Sites, Apps, Method and Settings below it">
&nbsp;&nbsp;
<img src="docs/goruntu/en-koyu.png" width="300" alt="The same window, dark theme">

</div>

## Highlights

<table>
<tr>
<td width="50%" valign="top">
<img src="docs/goruntu/simge-dugme.svg" width="32" alt=""><br>
<b>One button</b><br>
Press Turn on and close the window. It can also start by itself with Windows.
</td>
<td width="50%" valign="top">
<img src="docs/goruntu/simge-yontem.svg" width="32" alt=""><br>
<b>Adapts to your connection</b><br>
If connections fail, it searches for a method that works on your line.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<img src="docs/goruntu/simge-baslangic.svg" width="32" alt=""><br>
<b>Leaves downloads alone</b><br>
It only handles the start of a connection. Your traffic does not go through another server.
</td>
<td width="50%" valign="top">
<img src="docs/goruntu/simge-kapsam.svg" width="32" alt=""><br>
<b>You choose the scope</b><br>
It works on all sites or only on your own list, and you can add exceptions.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<img src="docs/goruntu/simge-uygulama.svg" width="32" alt=""><br>
<b>Knows your apps</b><br>
It can leave a program alone, or turn off completely while that program is open and come back after.
</td>
<td width="50%" valign="top">
<img src="docs/goruntu/simge-gizlilik.svg" width="32" alt=""><br>
<b>Collects no data</b><br>
No account, ads or telemetry. Your Windows DNS settings stay as they are, too.
</td>
</tr>
</table>

## Install

1. Download **`FluxGate-…-kurulum.exe`** (the installer) from [Releases](../../releases) and install it.
2. Press **Turn on** in the window. That's it.

You need 64-bit Windows 11, or Windows 10 (2004 or later).

> [!NOTE]
> Windows or your antivirus may show a warning, because the installer is not code-signed and contains a network driver.
> The file is built [on GitHub's own machines](.github/workflows/yayin.yml) from the source you see here. To check that it
> came from here, compare the value below with `SHA256SUMS` on the same page.

```powershell
Get-FileHash .\FluxGate-*-kurulum.exe
```

<details>
<summary><b>If you want to build it from source</b></summary>

<br>

1. Download the code with **Code > Download ZIP** and extract it.
2. Double-click `kaynaktan-kur.cmd`. It builds the code, makes the installer and opens it.

You need Rust, the Visual Studio C++ build tools and NSIS. If one is missing, it shows the command to install it.

</details>

**To uninstall:** Settings > Apps > FluxGate > Uninstall. This also removes the service, driver and settings.

## How it works

| | What it does |
|---|---|
| **TLS** | Sends the first packet of a connection (the ClientHello) in pieces. The content does not change and is put back together at the other end. |
| **DNS** | Replaces a wrong answer with the right one from encrypted DNS (DoH). |
| **QUIC** | Moves the browser to TCP on sites whose DNS answer was corrected. |

The engine is written in Rust and runs in its own Windows service. The window needs no administrator rights. Packets are
handled with the [WinDivert](https://github.com/basil00/WinDivert) driver.

## Tips

> [!TIP]
> **If a site doesn't open,** try "Find again" in the Method section. Results can differ between providers.

> [!IMPORTANT]
> **Games with anti-cheat:** some anti-cheats do not allow network drivers such as WinDivert. To avoid putting your
> account at risk, add the game's launcher in the Apps section and choose "Turn off completely while open"; the driver
> does not stay loaded while you play.

> [!NOTE]
> **If you have a similar tool installed** (such as GoodbyeDPI), remove it first. Both use the same driver.

<details>
<summary><b>Privacy: what does it send to the internet?</b></summary>

<br>

- FluxGate is not a VPN and does not hide your IP address.
- The name of a site that got a wrong DNS answer is looked up, encrypted, at Cloudflare, Google or AdGuard.
- When it starts and while it searches for a method, it tests the line by connecting to a few known sites, and sometimes
  to those on your list.

</details>

## Development

```powershell
cargo test --workspace
```

```powershell
.\kaynaktan-kur.cmd -YalnizDerle
```

The first runs the tests, the second builds without installing. Some of the tests in `scripts/` need administrator rights
and can cut your internet for a moment; read the note at the top of each one first.

**When you report a problem,** include your provider, your version and `C:\Program Files\MyDpi\service.log`. The log
contains no site names or addresses.

## Legal notice

> [!IMPORTANT]
> FluxGate is a free project written for coding education, research and sharing knowledge, and its source code is open to
> everyone for that purpose. Whether to use it is the user's own choice. All legal responsibility arising from its use
> belongs to the person using it, including following the rules where they live. The software is provided as is, without
> warranty. It is not affiliated with any company or project named here.

## Licence

[GPL-3.0](LICENSE). Copyright (C) 2026 Arda Şengün.

WinDivert is distributed unmodified under [its own licence](vendor/windivert/KAYNAK.md). Other packages:
[THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).
