<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/goruntu/kapak-koyu.svg">
  <img src="docs/goruntu/kapak-acik.svg" width="100%" alt="FluxGate">
</picture>

<h3>Tek düğme. Arkada sessizce çalışır.</h3>

Windows için açık kaynak, hafif bir ağ aracı.<br>
Derin paket incelemesinin (DPI) yeni bağlantılara etkisini azaltır.

<p>
  <img src="https://img.shields.io/badge/Lisans-GPL--3.0-0b6d78" alt="Lisans: GPL-3.0">
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-0b6d78" alt="Windows: 10 | 11">
  <img src="https://img.shields.io/badge/Altyap%C4%B1-Rust%20%2B%20Tauri-0b6d78" alt="Altyapı: Rust + Tauri">
  <img src="https://img.shields.io/badge/Telemetri-yok-f0553a" alt="Telemetri: yok">
</p>

<a href="../../releases"><img src="docs/goruntu/indir-tr.svg" height="48" alt="FluxGate'i indir"></a>

[Kurulum](#kurulum) · [Nasıl çalışır?](#nasıl-çalışır) · [İpuçları](#i̇puçları) · [Geliştirme](#geliştirme) · [English](README.en.md)

<img src="docs/goruntu/tr-acik.png" width="300" alt="FluxGate penceresi, açık tema: ortada büyük Kapat düğmesi, altında Siteler, Uygulamalar, Yöntem ve Ayarlar">
&nbsp;&nbsp;
<img src="docs/goruntu/tr-koyu.png" width="300" alt="Aynı pencere, koyu tema">

</div>

## Öne çıkanlar

<table>
<tr>
<td width="50%" valign="top">
<img src="docs/goruntu/simge-dugme.svg" width="32" alt=""><br>
<b>Tek düğme</b><br>
Aç'a bas, pencereyi kapat. İstersen Windows ile birlikte kendiliğinden başlar.
</td>
<td width="50%" valign="top">
<img src="docs/goruntu/simge-yontem.svg" width="32" alt=""><br>
<b>Hattına göre ayarlanır</b><br>
Bağlantı kurulamıyorsa hattında çalışan yöntemi kendisi arar.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<img src="docs/goruntu/simge-baslangic.svg" width="32" alt=""><br>
<b>İndirmelerine dokunmaz</b><br>
Yalnızca bağlantının başlangıcını işler. Trafiğin başka bir sunucudan geçmez.
</td>
<td width="50%" valign="top">
<img src="docs/goruntu/simge-kapsam.svg" width="32" alt=""><br>
<b>Kapsamı sen seçersin</b><br>
Bütün sitelerde ya da yalnızca kendi listende çalışır, istisna ekleyebilirsin.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<img src="docs/goruntu/simge-uygulama.svg" width="32" alt=""><br>
<b>Uygulamaları tanır</b><br>
Bir programı muaf tutar ya da o açılınca tamamen kapanıp sonra geri açılır.
</td>
<td width="50%" valign="top">
<img src="docs/goruntu/simge-gizlilik.svg" width="32" alt=""><br>
<b>Veri toplamaz</b><br>
Hesap, reklam ve telemetri yok. Windows'un DNS ayarını da değiştirmez.
</td>
</tr>
</table>

## Kurulum

1. [Sürümler](../../releases) sayfasından **`FluxGate-…-kurulum.exe`** dosyasını indir ve kur.
2. Açılan pencerede **Aç**'a bas. Bu kadar.

64 bit Windows 11 ya da Windows 10 (2004 ve sonrası) gerekir.

> [!NOTE]
> Kurulum programı kod imzalı olmadığı ve bir ağ sürücüsü içerdiği için Windows ya da antivirüsün uyarı gösterebilir.
> Dosya [GitHub'ın kendi makinesinde](.github/workflows/yayin.yml), buradaki kaynaktan derlenir. Buradan çıktığını
> doğrulamak için aşağıdaki değeri, aynı sayfadaki `SHA256SUMS` ile karşılaştır.

```powershell
Get-FileHash .\FluxGate-*-kurulum.exe
```

<details>
<summary><b>Kaynaktan derleyip kurmak istersen</b></summary>

<br>

1. **Code > Download ZIP** ile kodu indir ve klasöre çıkar.
2. `kaynaktan-kur.cmd` dosyasına çift tıkla. Derler, kurulum programını yapar ve açar.

Rust, Visual Studio C++ derleme araçları ve NSIS gerekir. Eksik olan varsa kurma komutunu gösterir.

</details>

**Kaldırmak için:** Ayarlar > Uygulamalar > FluxGate > Kaldır. Servis, sürücü ve ayarlar da silinir.

## Nasıl çalışır?

| | Ne yapar? |
|---|---|
| **TLS** | Bağlantının ilk paketini (ClientHello) parçalara bölerek gönderir. İçerik değişmez, karşı tarafta aynen birleşir. |
| **DNS** | Yanlış gelen yanıtın yerine, şifreli DNS'ten (DoH) aldığı doğru yanıtı koyar. |
| **QUIC** | DNS yanıtı düzeltilen sitelerde tarayıcıyı TCP'ye yönlendirir. |

Motor Rust ile yazıldı ve ayrı bir Windows servisinde çalışır. Arayüz yönetici yetkisi istemez. Paketler
[WinDivert](https://github.com/basil00/WinDivert) sürücüsüyle işlenir.

## İpuçları

> [!TIP]
> **Bir site açılmazsa** Yöntem bölümünden "Yeniden bul"u dene. Sonuç operatöre göre değişebilir.

> [!IMPORTANT]
> **Hile korumalı oyunlar:** Bazı korumalar WinDivert gibi ağ sürücülerine izin vermez. Hesabını riske atmamak için
> oyunun başlatıcısını Uygulamalar bölümüne ekleyip "Açıkken tamamen kapat"ı seç; oyun sırasında sürücü yüklü kalmaz.

> [!NOTE]
> **Benzer bir araç kuruluysa** (GoodbyeDPI gibi) önce onu kaldır, ikisi aynı sürücüyü kullanır.

<details>
<summary><b>Gizlilik: internete ne gönderir?</b></summary>

<br>

- FluxGate VPN değildir, IP adresini gizlemez.
- DNS yanıtı yanlış gelen sitenin adı şifreli olarak Cloudflare, Google ya da AdGuard'a sorulur.
- Motor açılırken ve yöntem aranırken birkaç bilinen siteye, bazen de listendekilere bağlanıp hattı dener.

</details>

## Geliştirme

```powershell
cargo test --workspace
```

```powershell
.\kaynaktan-kur.cmd -YalnizDerle
```

İlki testleri çalıştırır, ikincisi kurmadan derler. `scripts/` içindeki bazı denemeler yönetici yetkisi ister ve
interneti kısa süre kesebilir; önce başlarındaki açıklamayı oku.

**Sorun bildirirken** operatörünü, sürümünü ve `C:\Program Files\MyDpi\service.log` dosyasını ekle. Günlükte site adı ve
adres bulunmaz.

## Yasal uyarı

> [!IMPORTANT]
> FluxGate; kodlama eğitimi, araştırma ve bilgi paylaşımı amacıyla yazılmış ve kaynak kodu bu amaçla herkese açılmış,
> ücretsiz bir projedir. Kullanıp kullanmamak kullanıcının kendi seçimidir. Kullanımından doğan her türlü yasal sorumluluk
> kullanan kişiye aittir; bulunduğu yerin kurallarına uymak da buna dahildir. Yazılım olduğu gibi, garanti verilmeden
> sunulur. Adı geçen hiçbir şirket ya da projeyle bağlantısı yoktur.

## Lisans

[GPL-3.0](LICENSE). Copyright (C) 2026 Arda Şengün.

WinDivert değiştirilmeden, [kendi lisansıyla](vendor/windivert/KAYNAK.md) dağıtılır. Öteki paketler:
[THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).
