//! Gerçek hatta aşama denetimleri. Hepsi tek yönetici onayıyla koşar.
use crate::probe::{self, Probe};
use mydpi_core::{apps::AppMatch, dns, hosts::HostList};
use mydpi_divert::{driver_state, remove_driver, DriverState};
use mydpi_engine::scope::Scope;
use mydpi_engine::tune::{method, tune, Verdict};
use mydpi_engine::{doh::Doh, forged, Action, Config, Cuts, Engine, Event, Strategy};
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::io;
use std::io::{Read, Write as _};
use std::net::{IpAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[path = "../../core/tests/common/mod.rs"]
mod common;

const HOSTS: &str = include_str!("../../../lists/discord.txt");
const NORMAL: [&str; 6] = [
    "https://example.com/",
    "https://www.wikipedia.org/",
    "https://github.com/",
    "https://www.google.com/",
    "https://www.cloudflare.com/",
    "https://learn.microsoft.com/en-us/",
];
pub const BLOCKED: [&str; 3] =
    ["https://discord.com/", "https://gateway.discord.gg/", "https://cdn.discordapp.com/"];

/// Geliştirme hattında çalışan yöntem.
pub const WORKING: Strategy = Strategy::new(Cuts::At(5));

pub fn windivert_dir() -> PathBuf {
    let beside = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
    match beside {
        Some(d) if d.join("WinDivert.dll").exists() => d,
        _ => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../vendor/windivert"),
    }
}

struct Report {
    text: String,
    ok: bool,
}

impl Report {
    fn line(&mut self, s: impl AsRef<str>) {
        let _ = writeln!(self.text, "{}", s.as_ref());
    }

    fn check(&mut self, ok: bool, what: impl AsRef<str>) {
        self.ok &= ok;
        self.line(format!("[{}] {}", if ok { "GEÇTİ" } else { "KALDI" }, what.as_ref()));
    }
}

type Log = Arc<Mutex<Vec<Event>>>;

fn discord() -> io::Result<HostList> {
    HostList::parse(HOSTS).map_err(|e| io::Error::other(format!("{e:?}")))
}

/// Varsayılan kapsam: tüm siteler, istisna yok.
fn config(strategy: Strategy) -> Config {
    Config {
        scope: Scope::AllExcept(HostList::default()),
        strategy,
        untouched: vec![],
        dns: true,
        reject_quic: true,
        loopback_test: false,
    }
}

pub fn start(config: Config) -> io::Result<(Engine, Log)> {
    let log = Log::default();
    let sink = log.clone();
    let observer = Arc::new(move |e| sink.lock().unwrap().push(e));
    Ok((Engine::start(&windivert_dir(), config, observer)?, log))
}

/// Bütün özellikler açık.
pub fn start_full(strategy: Strategy) -> io::Result<(Engine, Log)> {
    start(config(strategy))
}

fn count(log: &Log, f: impl Fn(&Event) -> bool) -> usize {
    log.lock().unwrap().iter().filter(|e| f(e)).count()
}

fn system_resolve(host: &str) -> BTreeSet<IpAddr> {
    (host, 443).to_socket_addrs().map(|a| a.map(|s| s.ip()).collect()).unwrap_or_default()
}

type Section = fn(&mut Report) -> io::Result<()>;
const SECTIONS: [(&str, Section); 10] = [
    ("kapali", baseline),
    ("gecis", passthrough),
    ("dns", names),
    ("bolme", splitting),
    ("buyuk", large_hello),
    ("quic", quic),
    ("yerel", loopback),
    ("kapsam", scopes),
    ("ayar", tuning),
    ("red", refusing),
];

/// `only`: virgülle ayrılmış bölüm adları ya da `hepsi`.
pub fn run(only: &str) -> io::Result<(String, bool)> {
    let mut r = Report { text: String::new(), ok: true };
    for (name, section) in SECTIONS {
        if only == "hepsi" || only.split(',').any(|o| o == name) {
            section(&mut r)?;
        }
    }
    let t = Instant::now();
    let left = remove_driver(&windivert_dir(), Duration::from_secs(5))?;
    r.check(left == DriverState::Absent, format!("sürücü kalktı ({:.0?})", t.elapsed()));
    let after = probe::get(NORMAL[0], &[]);
    r.check(after.ok(), format!("kapandıktan sonra example.com: {after}"));
    Ok((r.text, r.ok))
}

fn baseline(r: &mut Report) -> io::Result<()> {
    r.line("== Uygulama kapalı");
    let tries: Vec<&str> = BLOCKED.iter().copied().cycle().take(21).collect();
    let got = probe::parallel(&tries, |u| probe::get(u, &["--connect-timeout", "5"]));
    r.line(format!("engelli siteler, sistem DNS'i: {}", summary(&got)));
    Ok(())
}

fn passthrough(r: &mut Report) -> io::Result<()> {
    r.line("== 1.2 Geçiş modu");
    let t = Instant::now();
    let (engine, log) = start(Config { dns: false, reject_quic: false, ..config(Strategy::NONE) })?;
    r.line(format!("motor açılışı {:.0?}, sürücü {:?}", t.elapsed(), driver_state()?));
    let sites = probe::parallel(&NORMAL, |u| probe::get(u, &[]));
    for (url, p) in NORMAL.iter().zip(&sites) {
        r.check(p.ok(), format!("{url} {p}"));
    }
    let down = probe::get("https://speed.cloudflare.com/__down?bytes=25000000", &[]);
    let seen = count(&log, |e| e.local_port == down.local_port);
    r.check(down.ok() && seen == 1, format!("25 MB indirme, yakalanan paket {seen}: {down}"));
    let errors = count(&log, |e| e.action == Action::SendFailed);
    r.check(errors == 0, format!("gönderim hatası {errors}"));
    engine.stop();
    Ok(())
}

fn names(r: &mut Report) -> io::Result<()> {
    r.line("== 1.3 Sahte DNS yanıtının yerine DoH");
    let before = system_resolve("discord.com");
    let (engine, log) = start_full(Strategy::NONE)?;
    let doh = Doh::new();
    for host in ["discord.com", "gateway.discord.gg", "cdn.discordapp.com"] {
        let query = dns::build_query(1, host, dns::A).expect("geçerli ad");
        let truth: BTreeSet<_> =
            dns::addresses(&doh.resolve(&query).unwrap_or_default()).into_iter().collect();
        let t = Instant::now();
        let got = system_resolve(host);
        let ms = t.elapsed().as_millis();
        r.check(
            !got.is_empty() && got == truth,
            format!("{host} Windows üzerinden {got:?} {ms}ms"),
        );
    }
    let resolved = count(&log, |e| e.action == Action::Resolved);
    let other = system_resolve("example.com");
    let extra = count(&log, |e| e.remote_port == 53) - resolved;
    r.check(!other.is_empty() && extra == 0, format!("example.com yanıtına dokunulmadı {other:?}"));
    engine.stop();
    let after = system_resolve("discord.com");
    r.check(before == after, format!("kapanınca eski DNS yanıtı geri geldi {after:?}"));
    Ok(())
}

fn splitting(r: &mut Report) -> io::Result<()> {
    r.line("== 1.4 ClientHello bölme (DNS iki durumda da doğru)");
    let (engine, log) = start_full(Strategy::NONE)?;
    let mut results = [Vec::new(), Vec::new()];
    // Zamanla değişen hat koşulları iki tarafı da eşit etkilesin diye sırayla.
    for _ in 0..7 {
        for (i, strategy) in [Strategy::NONE, WORKING].into_iter().enumerate() {
            engine.set_strategy(strategy);
            results[i].extend(probe::parallel(&BLOCKED, |u| probe::get(u, &[])));
        }
    }
    r.line(format!("bölme kapalı: {}", summary(&results[0])));
    r.line(format!("bölme açık:   {}", summary(&results[1])));
    for (i, url) in BLOCKED.iter().enumerate() {
        let of =
            |k: usize| results[k].iter().skip(i).step_by(BLOCKED.len()).filter(|p| p.ok()).count();
        r.line(format!("  {url} kapalı {}/7, açık {}/7", of(0), of(1)));
    }
    let split = count(&log, |e| e.action == Action::Split);
    let good = results[1].iter().filter(|p| p.ok()).count();
    r.line(format!("bölünen ClientHello: {split}"));
    r.check(good == results[1].len(), format!("bölme açıkken {good}/{}", results[1].len()));
    engine.set_strategy(WORKING);
    let sites = probe::parallel(&NORMAL, |u| probe::get(u, &[]));
    r.check(sites.iter().all(Probe::ok), format!("normal siteler: {}", summary(&sites)));
    engine.stop();
    Ok(())
}

/// Kuantum sonrası anahtar taşıyan tarayıcılar gibi, alan adı ikinci TCP
/// paketinde kalan bir ClientHello. Anahtar sahte olduğundan sunucu hata
/// iletisi döndürür; herhangi bir yanıt, ClientHello'nun ulaştığını gösterir.
fn send_large_hello(ip: IpAddr) -> io::Result<u8> {
    let mut s = TcpStream::connect_timeout(&(ip, 443).into(), Duration::from_secs(5))?;
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    s.write_all(&common::hello(Some("discord.com"), 1700))?;
    let mut first = [0u8; 1];
    s.read_exact(&mut first)?;
    Ok(first[0])
}

fn large_hello(r: &mut Report) -> io::Result<()> {
    r.line("== 1.6a İki pakete yayılan ClientHello");
    let (engine, log) = start_full(Strategy::NONE)?;
    let Some(&ip) = system_resolve("discord.com").first() else {
        r.check(false, "discord.com çözülemedi");
        return Ok(());
    };
    for (strategy, label) in [(Strategy::NONE, "kapalı"), (WORKING, "açık")] {
        engine.set_strategy(strategy);
        let got = probe::parallel(&[(); 10], |()| send_large_hello(ip));
        let good = got.iter().filter(|g| g.is_ok()).count();
        let text = format!("bölme {label}: sunucu {good}/10 yanıtladı, ilk {:?}", got[0]);
        if strategy == WORKING {
            r.check(good == 10, text)
        } else {
            r.line(text)
        }
    }
    r.line(format!("bölünen: {}", count(&log, |e| e.action == Action::Split)));
    engine.stop();
    Ok(())
}

fn quic(r: &mut Report) -> io::Result<()> {
    r.line("== 1.6b QUIC");
    let (engine, log) = start_full(WORKING)?;
    // Tarayıcı gibi önce adı çözdür: site, sahte yanıttan tanınır.
    system_resolve("discord.com");
    let t = Instant::now();
    let listed = crate::quic::attempt("discord.com", "discord.com")?;
    r.check(
        listed.contains("version") && t.elapsed() < Duration::from_secs(3),
        format!("engelli sitede istemci hemen vazgeçti: {listed}"),
    );
    let rejected = count(&log, |e| e.action == Action::Rejected);
    let other = crate::quic::attempt("www.cloudflare.com", "www.cloudflare.com")?;
    let more = count(&log, |e| e.action == Action::Rejected) - rejected;
    r.check(
        other.starts_with("5/5") && more == 0,
        format!("engelsiz sitede QUIC sürüyor: {other}"),
    );
    engine.stop();
    Ok(())
}

/// Hatta IPv6 yok; bölünmüş IPv6 segmentlerini Windows'un kendi TCP katmanı birleştirsin.
fn loopback(r: &mut Report) -> io::Result<()> {
    r.line("== 1.6c IPv6 (yalnızca yerel, gerçek hat değil)");
    let base = config(WORKING);
    let (engine, log) =
        start(Config { dns: false, reject_quic: false, loopback_test: true, ..base })?;
    for address in ["127.0.0.1:443", "[::1]:443"] {
        let listener = match TcpListener::bind(address) {
            Ok(l) => l,
            Err(e) => {
                r.check(false, format!("{address} dinlenemedi: {e}"));
                continue;
            }
        };
        let sent = common::hello(Some("discord.com"), 60);
        let before = count(&log, |e| e.action == Action::Split);
        let mut client = TcpStream::connect(address)?;
        let (mut server, _) = listener.accept()?;
        server.set_read_timeout(Some(Duration::from_secs(5)))?;
        client.write_all(&sent)?;
        let mut got = vec![0u8; sent.len()];
        let read = server.read_exact(&mut got);
        std::thread::sleep(Duration::from_millis(200)); // olay, gönderimden sonra yazılır
        let split = count(&log, |e| e.action == Action::Split) - before;
        r.check(
            read.is_ok() && got == sent && split == 1,
            format!(
                "{address}: bölünen {split}, aynen birleşti {}, olaylar {:?}",
                got == sent,
                log.lock().unwrap()
            ),
        );
    }
    engine.stop();
    Ok(())
}

/// Discord listede değilken de açılmalı; istisna ve "yalnızca listem" uyulmalı.
fn scopes(r: &mut Report) -> io::Result<()> {
    r.line("== 2b Kapsam");
    let other = ["https://www.roblox.com/", "https://www.wattpad.com/", "https://pastebin.com/"];
    let sites: Vec<&str> = BLOCKED[..1].iter().chain(&other).copied().collect();
    let all = |names: &str| HostList::parse(names).map(Scope::AllExcept);
    let bad = |e| io::Error::other(format!("{e:?}"));
    let cases = [
        ("tüm siteler", all("").map_err(bad)?, [true; 4]),
        ("discord.com istisna", all("discord.com").map_err(bad)?, [false, true, true, true]),
        ("yalnızca discord", Scope::Only(discord()?), [true, false, false, false]),
    ];
    for (name, scope, wanted) in cases {
        let (engine, _log) = start(Config { scope, ..config(WORKING) })?;
        let tries: Vec<&str> = sites.iter().copied().cycle().take(sites.len() * 5).collect();
        let got = probe::parallel(&tries, |u| probe::get(u, &["--connect-timeout", "4"]));
        for (i, url) in sites.iter().enumerate() {
            let open = got.iter().skip(i).step_by(sites.len()).filter(|p| p.ok()).count();
            let want = if wanted[i] { 5 } else { 0 };
            r.check(open == want, format!("{name}: {url} {open}/5, beklenen {want}/5"));
        }
        engine.stop();
    }
    Ok(())
}

/// `port`a bağlanmayı dener: süresi ve hatası (bağlandıysa `None`).
fn knock(port: u16, limit: Duration) -> (Duration, Option<io::ErrorKind>) {
    let t = Instant::now();
    let got = TcpStream::connect_timeout(&(forged::KNOWN[0], port).into(), limit);
    (t.elapsed(), got.err().map(|e| e.kind()))
}

/// Sahte adrese bağlanan uygulama beklemeden reddedilmeli; sınırların dışında kimse.
fn refusing(r: &mut Report) -> io::Result<()> {
    r.line("== 2c Sahte adrese bağlantıyı reddetme");
    let refused = |log: &Log| count(log, |e| e.action == Action::Refused);
    let limit = Duration::from_secs(5);
    r.line(format!("MyDpi kapalı: {:?}", knock(443, limit)));

    // MyDpi açılmadan önce başlamış bir bağlantı; sunucu susuyorsa yeniden denemede reddedilir.
    let early = std::thread::spawn(|| knock(443, Duration::from_secs(25)));
    std::thread::sleep(Duration::from_millis(300));
    let (engine, log) = start_full(WORKING)?;
    let got = probe::parallel(&[(); 10], |()| knock(443, limit));
    let quick = got.iter().filter(|(t, e)| {
        *e == Some(io::ErrorKind::ConnectionRefused) && *t < Duration::from_secs(3)
    });
    let (quick, slowest) = (quick.count(), got.iter().map(|g| g.0).max().unwrap_or_default());
    r.check(quick == 10, format!("{quick}/10 hemen reddedildi, en uzunu {slowest:.1?}"));
    let signals = count(&log, |e| e.action == Action::Signalled);
    r.check(signals == 1, format!("reddedilen istek bildirimi engellemedi: {signals} bildirim"));
    // Arka plandaki bağlantı 443'te hâlâ reddediliyor olabilir; yalnızca 80'e bakılır.
    let http = knock(80, Duration::from_secs(2));
    let touched = count(&log, |e| e.remote_port == 80);
    r.check(touched == 0, format!("80 numaralı kapıya dokunulmadı: {http:?}"));
    let site = probe::get(BLOCKED[0], &[]);
    r.check(site.ok(), format!("discord.com açılıyor: {site}"));
    r.line(format!("motordan önce başlamış bağlantı: {:?}", early.join()));
    let failed = count(&log, |e| e.action == Action::SendFailed);
    r.check(failed == 0, format!("gönderim hatası {failed}"));
    engine.stop();

    let me = std::env::current_exe()?;
    let rule =
        AppMatch::parse(&me.to_string_lossy()).map_err(|e| io::Error::other(format!("{e:?}")))?;
    let (engine, log) = start(Config { untouched: vec![rule], ..config(WORKING) })?;
    let got = knock(443, limit);
    let seen = count(&log, |e| e.action == Action::Untouched && e.remote == forged::KNOWN[0]);
    r.check(
        refused(&log) == 0 && seen > 0,
        format!("\"dokunma\" kuralındaki uygulama reddedilmedi: {got:?}"),
    );
    engine.stop();

    let scope = Scope::AllExcept(
        HostList::parse("discord.com").map_err(|e| io::Error::other(format!("{e:?}")))?,
    );
    let (engine, log) = start(Config { scope, ..config(WORKING) })?;
    let given = system_resolve("discord.com");
    let got = knock(443, limit);
    r.check(
        given.contains(&forged::KNOWN[0]) && refused(&log) == 0,
        format!("istisna site sahte adres alınca kimse reddedilmedi: {got:?}"),
    );
    engine.stop();
    r.line(format!("MyDpi yeniden kapalı: {:?}", knock(443, limit)));
    Ok(())
}

fn tuning(r: &mut Report) -> io::Result<()> {
    r.line("== 1.7 Otomatik ayar");
    let t = Instant::now();
    let result = tune(&windivert_dir(), &discord()?, &|_, _| true)?;
    for s in &result.sites {
        r.line(format!("  {} sistem DNS'i: {:?}, düz: {:?}", s.host, s.dns, s.plain));
    }
    for s in &result.scores {
        r.line(format!(
            "  {} {}/{} {:.0?}",
            s.method,
            s.open,
            s.tried,
            s.median.unwrap_or_default()
        ));
    }
    let ok = matches!(result.verdict, Verdict::Found(m) if method(m) == Some(WORKING));
    r.check(ok, format!("sonuç {:?}, süre {:.0?}", result.verdict, t.elapsed()));
    Ok(())
}

pub fn summary(p: &[Probe]) -> String {
    let good: Vec<&Probe> = p.iter().filter(|x| x.ok()).collect();
    let mut tls: Vec<f64> = good.iter().map(|x| x.tls_ms).collect();
    tls.sort_by(f64::total_cmp);
    let mut errors: Vec<i32> = p.iter().filter(|x| !x.ok()).map(|x| x.exit).collect();
    errors.sort_unstable();
    errors.dedup();
    let median = tls.get(tls.len() / 2).map_or("-".into(), |m| format!("{m:.0}ms"));
    format!("{}/{} açıldı, ortanca TLS {median}, curl hataları {errors:?}", good.len(), p.len())
}
