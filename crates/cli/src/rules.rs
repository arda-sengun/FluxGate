//! 2. aşama denetimi: servis kurulur, kurallar gerçek süreçlerle sınanır, kaldırılır.
use crate::probe::{self, Probe};
use crate::selftest::{start_full, summary, WORKING};
use mydpi_core::apps::AppMatch;
use mydpi_divert::{device_exists, driver_state, tcp_owner, DriverState};
use mydpi_engine::watch::Watcher;
use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

const SITE: &str = "https://discord.com/";

pub fn hold(seconds: u64) -> io::Result<(String, bool)> {
    let (engine, _log) = start_full(WORKING)?;
    std::thread::sleep(Duration::from_secs(seconds));
    engine.stop();
    Ok((String::new(), true))
}

/// Kuralların boştaki bedeli, servisin izleme aralığıyla. Yönetici yetkisi istemez.
pub fn watch_cost() -> io::Result<(String, bool)> {
    let mut watcher = Watcher::new(vec![AppMatch::parse("olmayan.exe").expect("geçerli ad")]);
    let mut spent = Duration::ZERO;
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(10) {
        let t = Instant::now();
        watcher.any_running();
        spent += t.elapsed();
        std::thread::sleep(Duration::from_millis(150));
    }
    let share = spent.as_secs_f64() / started.elapsed().as_secs_f64() * 100.0;
    let t = Instant::now();
    let local = ([127, 0, 0, 1], 1).into();
    for _ in 0..200 {
        let _ = tcp_owner(local, local);
    }
    let owner = t.elapsed() / 200;
    Ok((format!("izleme: bir çekirdeğin %{share:.2}'i; bağlantı sahibi arama {owner:.0?}\n"), true))
}

struct Report(String, bool);

impl Report {
    fn check(&mut self, ok: bool, what: impl AsRef<str>) {
        self.1 &= ok;
        let _ = writeln!(self.0, "[{}] {}", if ok { "GEÇTİ" } else { "KALDI" }, what.as_ref());
    }
}

fn wait(limit: Duration, done: impl Fn() -> bool) -> Option<Duration> {
    let t = Instant::now();
    while t.elapsed() < limit {
        if done() {
            return Some(t.elapsed());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    None
}

fn driver_is(state: DriverState) -> impl Fn() -> bool {
    move || driver_state().is_ok_and(|s| s == state)
}

fn sc(verb: &str) -> bool {
    Command::new("sc.exe").args([verb, "MyDpi"]).output().is_ok_and(|o| o.status.success())
}

fn service_exists() -> bool {
    sc("query")
}

pub fn run(service: &str) -> io::Result<(String, bool)> {
    let mut r = Report(String::new(), true);
    let work = std::env::temp_dir().join("mydpi-kural");
    std::fs::create_dir_all(&work)?;
    let result = steps(&mut r, service, &work);
    if let Err(e) = result {
        r.check(false, format!("hata: {e}"));
    }
    let log = std::env::var("ProgramFiles").unwrap_or_default() + "\\MyDpi\\service.log";
    let log = std::fs::read_to_string(log).unwrap_or_default();
    for odd in log.lines().filter(|l| !l.contains("kural:") && !l.contains("motor çalışıyor")) {
        let _ = writeln!(r.0, "   günlük: {odd}");
    }
    let out = Command::new(service).arg("uninstall").output()?;
    let _ = write!(r.0, "{}", String::from_utf8_lossy(&out.stderr));
    let removed = out.status.success();
    let folder = PathBuf::from(std::env::var("ProgramFiles").unwrap_or_default()).join("MyDpi");
    let clean = !service_exists() && !folder.exists() && driver_is(DriverState::Absent)();
    let clean = clean && !device_exists();
    r.check(removed && clean, "kaldırma: servis, klasör ve sürücü kalmadı");
    std::fs::remove_dir_all(&work)?;
    Ok((r.0, r.1))
}

fn steps(r: &mut Report, service: &str, work: &Path) -> io::Result<()> {
    let system = PathBuf::from(std::env::var("SystemRoot").unwrap_or_default()).join("System32");
    let me = std::env::current_exe()?;
    let copy = |from: &Path, name: &str| -> io::Result<PathBuf> {
        let to = work.join(name);
        std::fs::copy(from, &to)?;
        Ok(to)
    };
    let untouched_name = copy(&system.join("curl.exe"), "deneme-dokunma-ad.exe")?;
    let untouched_path = copy(&system.join("curl.exe"), "deneme-dokunma-yol.exe")?;
    let game_name = copy(&me, "deneme-oyun-ad.exe")?;
    let game_path = copy(&me, "deneme-oyun-yol.exe")?;

    if !Command::new(service).arg("install").status()?.success() {
        return Err(io::Error::other("kurulum başarısız"));
    }
    let config = serde_json::json!({
        "hosts": ["discord.com"],
        "method": "kayit-basligi",
        "rules": [
            { "app": "deneme-dokunma-ad.exe", "action": "dokunma" },
            { "app": untouched_path, "action": "dokunma" },
            { "app": "Deneme-Oyun-Ad.EXE", "action": "kapat" },
            { "app": game_path, "action": "kapat" },
        ]
    });
    let folder = PathBuf::from(std::env::var("ProgramFiles").unwrap_or_default()).join("MyDpi");
    std::fs::write(folder.join("config.json"), config.to_string())?;
    sc("start");
    let up = wait(Duration::from_secs(10), || probe::get(SITE, &["-m", "4"]).ok());
    r.check(up.is_some(), "servis kurallarla açıldı, discord.com açılıyor");
    r.check(device_exists(), "motor açıkken sürücü aygıtı görünüyor (denetimin kendisi çalışıyor)");

    // Üçü aynı anda, 20 tur: DNS üçünde de doğru, tek fark paketlere dokunulması.
    let programs = [system.join("curl.exe"), untouched_name, untouched_path];
    let mut got: [Vec<Probe>; 3] = Default::default();
    for _ in 0..20 {
        let round = probe::parallel(&programs, |p| probe::get_with(p, SITE, &["-m", "6"]));
        for (all, one) in got.iter_mut().zip(round) {
            all.push(one);
        }
    }
    let open = |k: usize| got[k].iter().filter(|p| p.ok()).count();
    r.check(open(0) == 20, format!("kuralsız program: {}", summary(&got[0])));
    r.check(open(1) == 0, format!("\"dokunma\", dosya adıyla: {}", summary(&got[1])));
    r.check(open(2) == 0, format!("\"dokunma\", tam yolla: {}", summary(&got[2])));

    let start =
        |exe: &Path| -> io::Result<Child> { Command::new(exe).args(["bekle", "30"]).spawn() };
    let (mut closing, mut opening) = (Vec::new(), Vec::new());
    for i in 0..20 {
        let mut game = start(if i % 2 == 0 { &game_name } else { &game_path })?;
        let gone = || driver_is(DriverState::Absent)() && !device_exists();
        closing.extend(wait(Duration::from_secs(5), gone));
        // Yarısında oyun hemen, yarısında bir süre sonra kapanır.
        std::thread::sleep(Duration::from_millis(if i % 4 < 2 { 0 } else { 400 }));
        game.kill()?;
        game.wait()?;
        opening.extend(wait(Duration::from_secs(8), driver_is(DriverState::Loaded)));
        // Sürücü, motor dinlemeye hazır olmadan hemen önce yüklenir.
        std::thread::sleep(Duration::from_millis(150));
    }
    let quick = closing.iter().all(|t| *t < Duration::from_millis(1500));
    r.check(
        closing.len() == 20 && quick,
        format!("\"kapat\": sürücü kalktı {}", spread(&mut closing)),
    );
    let patient = opening.iter().all(|t| *t > Duration::from_millis(1800));
    r.check(
        opening.len() == 20 && patient,
        format!("kapanınca geri açıldı {}", spread(&mut opening)),
    );
    let back = probe::get(SITE, &[]);
    r.check(back.ok(), format!("20 turdan sonra discord.com: {back}"));

    let (mut one, mut two) = (start(&game_name)?, start(&game_name)?);
    wait(Duration::from_secs(5), driver_is(DriverState::Absent));
    one.kill()?;
    one.wait()?;
    let early = wait(Duration::from_secs(4), driver_is(DriverState::Loaded));
    r.check(early.is_none(), "iki kopyadan biri kapanınca motor kapalı kaldı");
    two.kill()?;
    two.wait()?;
    let late = wait(Duration::from_secs(8), driver_is(DriverState::Loaded));
    r.check(late.is_some(), "son kopya kapanınca geri açıldı");

    let mut other = Command::new(&me).args(["tut", "8"]).spawn()?;
    std::thread::sleep(Duration::from_secs(1));
    sc("stop");
    std::thread::sleep(Duration::from_secs(2));
    let kept = driver_is(DriverState::Loaded)();
    let works = probe::get(SITE, &["-m", "4"]);
    r.check(kept && works.ok(), format!("başka programın kullandığı sürücü bırakıldı: {works}"));
    other.wait()?;
    Ok(())
}

fn spread(times: &mut [Duration]) -> String {
    times.sort_unstable();
    match &*times {
        [] => "hiç".into(),
        [first, .., last] => {
            format!(
                "{}/20, ortanca {:.0?}, en az {first:.0?}, en çok {last:.0?}",
                times.len(),
                times[times.len() / 2]
            )
        }
        [one] => format!("1/20, {one:.0?}"),
    }
}
