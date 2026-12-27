//! Aynı siteler motor açık ve kapalıyken, her turda sırası değişerek. Engelsiz
//! sitelerde motorun bedelini, engellilerde işe yarayıp yaramadığını gösterir.
use crate::probe::{self, Probe};
use crate::selftest::{start_full, windivert_dir, WORKING};
use mydpi_divert::{flush_dns_cache, remove_driver};
use std::fmt::Write as _;
use std::io;
use std::time::Duration;

/// Değişik barındırıcılar, Türk siteleri, banka, devlet, oyun ve içerik sunucuları.
const FREE: [&str; 24] = [
    "https://example.com/",
    "https://www.wikipedia.org/",
    "https://github.com/",
    "https://www.google.com/",
    "https://www.youtube.com/",
    "https://www.cloudflare.com/",
    "https://learn.microsoft.com/en-us/",
    "https://store.steampowered.com/",
    "https://store.epicgames.com/",
    "https://www.trendyol.com/",
    "https://www.hepsiburada.com/",
    "https://www.turkiye.gov.tr/",
    "https://www.garantibbva.com.tr/",
    "https://www.ziraatbank.com.tr/",
    "https://www.sahibinden.com/",
    "https://www.hurriyet.com.tr/",
    "https://web.whatsapp.com/",
    "https://www.instagram.com/",
    "https://www.netflix.com/",
    "https://open.spotify.com/",
    "https://www.twitch.tv/",
    "https://www.reddit.com/",
    "https://x.com/",
    "https://www.apple.com/",
];
/// Bu hatta DNS'i ya da SNI'si engelli çıkan siteler. Roblox parça parça:
/// site, giriş, API, oyuna katılma, içerik, ayarlar, istemci indirme.
const BLOCKED: [&str; 13] = [
    "https://www.roblox.com/",
    "https://auth.roblox.com/v2/metadata",
    "https://apis.roblox.com/",
    "https://gamejoin.roblox.com/",
    "https://assetdelivery.roblox.com/",
    "https://clientsettingscdn.roblox.com/v2/client-version/WindowsPlayer",
    "https://setup.rbxcdn.com/version",
    "https://www.wattpad.com/",
    "https://pastebin.com/",
    "https://www.amerikaninsesi.com/",
    "https://protonvpn.com/",
    "https://nordvpn.com/",
    "https://discord.com/",
];
const ROUNDS: usize = 20;
const SETTLE: Duration = Duration::from_secs(1);

pub fn free() -> io::Result<(String, bool)> {
    let (text, opened) = run(&FREE, 8, "10")?;
    // Hattın kendi dalgalanması kadar pay: tek bir site motor açıkken belirgin kötüleşmemeli.
    let harmed = opened.iter().filter(|[off, on]| on + 2 < *off).count();
    Ok((format!("{text}motor açıkken belirgin kötüleşen site: {harmed}\n"), harmed == 0))
}

pub fn blocked() -> io::Result<(String, bool)> {
    let (text, opened) = run(&BLOCKED, BLOCKED.len(), "5")?;
    let fixed = opened.iter().filter(|[_, on]| *on == ROUNDS).count();
    let ok = fixed == BLOCKED.len();
    Ok((format!("{text}motor açıkken her turda açılan: {fixed}/{}\n", BLOCKED.len()), ok))
}

/// Metin ve her site için [kapalıyken, açıkken] açılma sayısı.
fn run(sites: &[&str], at_once: usize, limit: &str) -> io::Result<(String, Vec<[usize; 2]>)> {
    // [kapalı, açık][site] -> denemeler
    let mut got: [Vec<Vec<Probe>>; 2] = [vec![vec![]; sites.len()], vec![vec![]; sites.len()]];
    for round in 0..ROUNDS {
        for on in [round % 2 == 0, round % 2 != 0] {
            let engine = on.then(|| start_full(WORKING)).transpose()?;
            // İki durum da eşit başlasın: motorun açılış işi bitmiş, DNS önbelleği boş.
            std::thread::sleep(SETTLE);
            flush_dns_cache();
            for (chunk, part) in sites.chunks(at_once).enumerate() {
                let probes =
                    probe::parallel(part, |u| probe::get(u, &["-m", limit, "-r", "0-20000"]));
                for (i, p) in probes.into_iter().enumerate() {
                    got[usize::from(on)][chunk * at_once + i].push(p);
                }
            }
            if let Some((engine, _)) = engine {
                engine.stop();
                remove_driver(&windivert_dir(), Duration::from_secs(5))?;
            }
        }
    }
    let mut text = format!("== {} site, {ROUNDS} tur, motor kapalı/açık\n", sites.len());
    let opened = |on: usize, site: usize| got[on][site].iter().filter(|p| p.ok()).count();
    for (i, url) in sites.iter().enumerate() {
        let m = |on: usize| median(got[on][i].iter().filter(|p| p.ok()).map(handshake));
        let _ = writeln!(
            text,
            "{url:38} açıldı {:2}/{:2}, TLS {:4.0}/{:4.0} ms",
            opened(0, i),
            opened(1, i),
            m(0),
            m(1)
        );
    }
    for (name, value) in [
        ("DNS", (|p| p.dns_ms) as fn(&Probe) -> f64),
        ("TLS el sıkışması", handshake),
        ("ilk bağlantıdan sona toplam", |p| p.total_ms),
    ] {
        // Aynı turdaki, aynı sitenin iki ölçümü eşlenir; siteler arası fark karışmaz.
        let pairs: Vec<f64> = (0..sites.len())
            .flat_map(|i| got[0][i].iter().zip(&got[1][i]))
            .filter(|(off, on)| off.ok() && on.ok())
            .map(|(off, on)| value(on) - value(off))
            .collect();
        let all = |on: usize| median(got[on].iter().flatten().filter(|p| p.ok()).map(value));
        let (low, high) = interval(&pairs);
        let _ = writeln!(
            text,
            "{name}: ortanca {:.1}/{:.1} ms; eşli fark {:+.1} ms (%95 aralık {low:+.1} .. {high:+.1}, n={})",
            all(0),
            all(1),
            median(pairs.iter().copied()),
            pairs.len()
        );
    }
    let total = |on: usize| (0..sites.len()).map(|i| opened(on, i)).sum::<usize>();
    let tries = sites.len() * ROUNDS;
    let _ = writeln!(text, "toplam açılan: kapalı {}/{tries}, açık {}/{tries}", total(0), total(1));
    let opened = (0..sites.len()).map(|i| [opened(0, i), opened(1, i)]).collect();
    Ok((text, opened))
}

fn handshake(p: &Probe) -> f64 {
    p.tls_ms - p.tcp_ms
}

fn median(values: impl Iterator<Item = f64>) -> f64 {
    let mut v: Vec<f64> = values.collect();
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(f64::NAN)
}

/// Ortancanın dağılımdan bağımsız %95 güven aralığı (sıra istatistikleri).
fn interval(values: &[f64]) -> (f64, f64) {
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    let n = v.len() as f64;
    let half = 0.98 * n.sqrt();
    let at = |x: f64| v.get(x.max(0.0) as usize).or(v.last()).copied().unwrap_or(f64::NAN);
    (at(n / 2.0 - half), at(n / 2.0 + half))
}
