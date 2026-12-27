//! Motoru ayrı süreçte çalıştırır, yoklar, ölünce ya da donunca temizleyip yeniden açar.
use crate::control::stopped;
use crate::engine_process::{
    BLOCKED, FOUND, HEALTHY, LOST, NOTHING, NOT_FOUND, OFFLINE, PING, READY, STEP, STOP,
};
use crate::log;
use mydpi_divert::{flush_dns_cache, image_path, remove_driver, running, terminate, DriverState};
use mydpi_engine::watch::Watcher;
use mydpi_ipc::{Config, Tune};
use std::io::{self, BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const START_LIMIT: Duration = Duration::from_secs(10);
const START_TICK: Duration = Duration::from_millis(50);
const PING_EVERY: Duration = Duration::from_millis(500);
const REPLY_LIMIT: Duration = Duration::from_millis(1500);
/// Bundan uzun süren kapanışta motor sonlandırılır.
const STOP_LIMIT: Duration = Duration::from_millis(1000);
/// Kural varken çalışan uygulamalara bakma sıklığı.
pub const WATCH_EVERY: Duration = Duration::from_millis(150);
/// Oyun kendini yeniden başlatırken sürücü açılıp kapanmasın.
const REOPEN_AFTER: Duration = Duration::from_secs(2);
/// Bu süre içinde bu kadar çöken motor bozuk sayılır; araya uzun bekleme girer.
const CRASH_WINDOW: Duration = Duration::from_secs(60);
const MAX_CRASHES: usize = 5;

/// Tek yöntemin ölçümü en kötü durumda (bütün denemeler zaman aşımı) 16 saniye sürer.
const TUNE_STEP_LIMIT: Duration = Duration::from_secs(40);

enum End {
    /// Durdurma isteği geldi.
    Requested,
    /// "Açılınca kapat" kuralındaki bir uygulama çalışıyor.
    AppOpened,
    /// Motor kendi çöktü ya da takıldı.
    Failed(String),
    /// Motoru ya da sürücüyü başka bir program kapattı.
    Taken(&'static str),
}

/// Dışarıya bildirilen durum.
pub enum Phase {
    Starting,
    On,
    /// Motor açık, ama engelli siteler seçili yöntemle açılmıyor.
    Blocked,
    /// Motor ve sürücü kapalı, bu uygulama çalışıyor.
    Paused(Option<String>),
    /// Art arda açılamadı ya da çöktü; bir süre sonra yeniden denenecek.
    Broken(String),
    /// Başka bir program kapattı; kullanıcı istemeden yeniden denenmez.
    Taken,
}

type Report<'a> = &'a dyn Fn(Phase);

/// Önceki çalışmadan kalanları temizler.
pub fn start_clean() {
    end_leftovers();
    clean_up();
}

/// `stop` bir ileti alana ya da kapanana kadar döner. Dönünce sürücü kaldırılmıştır.
pub fn run(config: &Config, apps: &mut Watcher, stop: &Receiver<()>, report: Report<'_>) {
    let mut crashes: Vec<Instant> = Vec::new();
    let mut app_was_open = false;
    while wait_for_apps(apps, app_was_open, stop, report) {
        report(Phase::Starting);
        let end = run_once(config, apps, stop, report);
        clean_up();
        app_was_open = matches!(end, End::AppOpened);
        match end {
            End::Requested => break,
            End::AppOpened => log::write("kural: uygulama açıldı, motor ve sürücü kapatıldı"),
            // Bunu çoğunlukla bir oyunun hile koruması yapar. Oyun açıkken sürücüyü yeniden
            // yüklemeye çalışmak hem boşunadır hem de hesabı riske atabilir.
            End::Taken(why) => {
                log::write(&format!("başka bir program kapattı, yeniden denenmeyecek: {why}"));
                report(Phase::Taken);
                let _ = stop.recv();
                break;
            }
            End::Failed(why) => {
                log::write(&format!("motor durdu: {why}"));
                crashes.retain(|t| t.elapsed() < CRASH_WINDOW);
                crashes.push(Instant::now());
                // Beklerken motor kapalı, internet uygulama hiç yokmuş gibi çalışır.
                let broken = crashes.len() >= MAX_CRASHES;
                report(if broken { Phase::Broken(why) } else { Phase::Starting });
                if stopped(stop, if broken { CRASH_WINDOW } else { Duration::from_secs(1) }) {
                    break;
                }
            }
        }
    }
}

/// Kuraldaki uygulamaların hepsi kapanıp bir süre kapalı kalana kadar bekler.
/// `was_open`: motor az önce bu yüzden kapandı; uygulama şimdi kapalı olsa da
/// bekleme atlanmaz. Durdurma isteği gelirse `false`.
fn wait_for_apps(
    apps: &mut Watcher,
    was_open: bool,
    stop: &Receiver<()>,
    report: Report<'_>,
) -> bool {
    if !apps.any_running() && !was_open {
        return true;
    }
    report(Phase::Paused(apps.seen().map(str::to_owned)));
    let mut last_seen = Instant::now();
    while last_seen.elapsed() < REOPEN_AFTER {
        if stopped(stop, WATCH_EVERY) {
            return false;
        }
        if apps.any_running() {
            last_seen = Instant::now();
        }
    }
    log::write("kural: uygulama kapandı, motor yeniden açılıyor");
    true
}

/// Önceki gözetmen zorla öldürüldüyse motoru normalde kendiliğinden kapanır.
/// O sırada donmuşsa kapanamaz ve paketleri tutmayı sürdürür; onu biz kapatırız.
fn end_leftovers() {
    let Ok(exe) = std::env::current_exe() else { return };
    let leftovers = || -> Vec<u32> {
        let name = exe.file_name().unwrap_or_default().to_string_lossy();
        let list = running().unwrap_or_default();
        list.into_iter()
            .filter(|(pid, n)| *pid != std::process::id() && n.eq_ignore_ascii_case(&name))
            .filter(|(pid, _)| image_path(*pid).is_some_and(|p| p == exe))
            .map(|(pid, _)| pid)
            .collect()
    };
    let started = Instant::now();
    while !leftovers().is_empty() && started.elapsed() < STOP_LIMIT {
        std::thread::sleep(Duration::from_millis(50));
    }
    for pid in leftovers() {
        let ended = terminate(pid, STOP_LIMIT);
        log::write(&format!("önceki motor kapanmamıştı, sonlandırıldı: {ended:?}"));
    }
}

fn clean_up() {
    // Öldürülen motor kendi DNS yanıtlarını temizleyememiştir.
    flush_dns_cache();
    let removed = crate::config::dir()
        .map_err(io::Error::other)
        .and_then(|dir| remove_driver(&dir, Duration::from_secs(5)));
    match removed {
        Ok(DriverState::Absent) => {}
        Ok(state) => log::write(&format!("sürücü kaldırılmadı: {state:?}")),
        Err(e) => log::write(&format!("sürücü kaldırılamadı: {e}")),
    }
}

#[cfg(not(test))]
fn program(mode: &str) -> io::Result<Command> {
    let mut command = Command::new(std::env::current_exe()?);
    command.arg(mode);
    Ok(command)
}

/// Sınamada motorun yerine geçer, sürücüye dokunmaz. Nasıl biteceğini ayarlardaki
/// yöntem adı söyler.
#[cfg(test)]
fn program(_mode: &str) -> io::Result<Command> {
    let mut command = Command::new("powershell.exe");
    command.args(["-NoProfile", "-NonInteractive", "-Command", tests::FAKE_ENGINE]);
    Ok(command)
}

struct EngineProcess {
    child: Child,
    input: ChildStdin,
    replies: Receiver<String>,
}

impl EngineProcess {
    /// `mode`: `engine` ya da `tune`.
    fn start(mode: &str, config: &Config) -> io::Result<Self> {
        let mut child = program(mode)?
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()?;
        let (input, output) = (child.stdin.take(), child.stdout.take());
        let (Some(input), Some(output)) = (input, output) else {
            return Err(io::Error::other("alt süreç boruları yok"));
        };
        let (tx, replies) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let mut this = Self { child, input, replies };
        this.tell(&serde_json::to_string(config)?)?;
        Ok(this)
    }

    fn tell(&mut self, line: &str) -> io::Result<()> {
        writeln!(self.input, "{line}")?;
        self.input.flush()
    }

    /// Motor çalışıyorsa `None`.
    fn check(&mut self, report: Report<'_>) -> Option<End> {
        if self.tell(PING).is_err() {
            return Some(self.ended());
        }
        match self.replies.recv_timeout(REPLY_LIMIT) {
            Ok(line) if line == HEALTHY => None,
            Ok(line) if line == BLOCKED => {
                report(Phase::Blocked);
                None
            }
            Ok(line) if line == LOST => Some(End::Taken("sürücü kapandı")),
            Ok(line) => Some(End::Failed(line)),
            Err(RecvTimeoutError::Timeout) => Some(End::Failed("yanıt vermiyor".into())),
            Err(RecvTimeoutError::Disconnected) => Some(self.ended()),
        }
    }

    /// Boruları kapanan motor kendi mi çöktü, dışarıdan mı kapatıldı?
    fn ended(&mut self) -> End {
        let deadline = Instant::now() + STOP_LIMIT;
        while Instant::now() < deadline {
            if let Ok(Some(status)) = self.child.try_wait() {
                return match status.code() {
                    Some(code) if !crashed(code) => End::Taken("motor süreci kapatıldı"),
                    code => End::Failed(format!("süreç çöktü ({:#x})", code.unwrap_or(0))),
                };
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        End::Failed("süreç kapandı".into())
    }

    fn stop(mut self) {
        let _ = self.tell(STOP);
        let deadline = Instant::now() + STOP_LIMIT;
        while Instant::now() < deadline {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        log::write("motor zamanında kapanmadı, sonlandırılıyor");
        // Kalan iş `Drop` içinde.
    }
}

/// Çöken süreci Windows bir hata durumuyla (0xCxxxxxxx) bitirir, `main` ise 2 ile.
/// Dışarıdan kapatan program genellikle 0, 1 ya da -1 verir.
fn crashed(code: i32) -> bool {
    code as u32 >> 28 == 0xC || code == 2
}

impl Drop for EngineProcess {
    fn drop(&mut self) {
        // Donmuş süreç de ölür; tutamaçları kapanınca filtreleri kalkar.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn run_once(config: &Config, apps: &mut Watcher, stop: &Receiver<()>, report: Report<'_>) -> End {
    let mut engine = match EngineProcess::start("engine", config) {
        Ok(e) => e,
        Err(e) => return End::Failed(format!("başlatılamadı: {e}")),
    };
    // Açılırken gelen istek not edilir ama motor yarıda öldürülmez: Windows'a filtre
    // eklerken ölmesi, düzgün açılıp kapanmasından daha risklidir ve az kazandırır.
    let started = Instant::now();
    let mut early = None;
    loop {
        match engine.replies.recv_timeout(START_TICK) {
            Ok(line) if line == READY => break,
            Ok(line) if line == LOST => {
                return early.unwrap_or(End::Taken("sürücünün açılmasına izin verilmedi"));
            }
            Ok(line) => return early.unwrap_or(End::Failed(format!("açılamadı: {line}"))),
            Err(RecvTimeoutError::Disconnected) => return early.unwrap_or_else(|| engine.ended()),
            Err(RecvTimeoutError::Timeout) => {}
        }
        if early.is_none() {
            if stopped(stop, Duration::ZERO) {
                early = Some(End::Requested);
            } else if apps.any_running() {
                early = Some(End::AppOpened);
            }
        }
        if started.elapsed() > START_LIMIT {
            return early.unwrap_or(End::Failed("zamanında açılamadı".into()));
        }
    }
    if let Some(end) = early {
        engine.stop();
        return end;
    }
    log::write("motor çalışıyor");
    report(Phase::On);
    let tick = if apps.is_idle() { PING_EVERY } else { WATCH_EVERY };
    let mut last_ping = Instant::now();
    loop {
        if stopped(stop, tick) {
            engine.stop();
            return End::Requested;
        }
        if apps.any_running() {
            engine.stop();
            return End::AppOpened;
        }
        if last_ping.elapsed() < PING_EVERY {
            continue;
        }
        last_ping = Instant::now();
        if let Some(end) = engine.check(report) {
            return end;
        }
    }
}

pub enum TuneEnd {
    Found(String),
    Other(Tune),
    Cancelled,
}

/// Çalışan yöntemi ayrı süreçte arar. Çağrılırken motor kapalı olmalı.
pub fn tune(config: &Config, stop: &Receiver<()>, progress: &dyn Fn(u32, u32)) -> TuneEnd {
    let end = match EngineProcess::start("tune", config) {
        Ok(process) => follow_tune(process, stop, progress),
        Err(e) => {
            log::write(&format!("yöntem araması başlatılamadı: {e}"));
            TuneEnd::Other(Tune::Failed)
        }
    };
    clean_up();
    end
}

fn follow_tune(
    process: EngineProcess,
    stop: &Receiver<()>,
    progress: &dyn Fn(u32, u32),
) -> TuneEnd {
    let mut last_news = Instant::now();
    loop {
        let line = match process.replies.recv_timeout(START_TICK) {
            Ok(line) => line,
            Err(RecvTimeoutError::Timeout) if last_news.elapsed() > TUNE_STEP_LIMIT => {
                log::write("yöntem araması yanıt vermiyor, sonlandırılıyor");
                return TuneEnd::Other(Tune::Failed);
            }
            Err(RecvTimeoutError::Timeout) if stopped(stop, Duration::ZERO) => {
                process.stop();
                return TuneEnd::Cancelled;
            }
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => "süreç kapandı".to_owned(),
        };
        last_news = Instant::now();
        let mut words = line.split(' ');
        let first = words.next().unwrap_or_default();
        let mut number = || words.next().and_then(|w| w.parse().ok()).unwrap_or(0);
        return match first {
            STEP => {
                progress(number(), number());
                continue;
            }
            FOUND => TuneEnd::Found(line[FOUND.len()..].trim().to_owned()),
            NOTHING => TuneEnd::Other(Tune::NothingToSplit),
            OFFLINE => TuneEnd::Other(Tune::NoInternet),
            NOT_FOUND => TuneEnd::Other(Tune::NotFound),
            _ => {
                log::write(&format!("yöntem araması durdu: {line}"));
                TuneEnd::Other(Tune::Failed)
            }
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::Sender;
    use std::sync::{Arc, Mutex};

    pub const FAKE_ENGINE: &str = r#"
        $how = ([Console]::In.ReadLine() | ConvertFrom-Json).method
        if ($how -eq 'acilmaz') { 'surucu-yok'; exit 2 }
        'hazir'
        while ($line = [Console]::In.ReadLine()) {
            if ($line -ne 'yokla') { exit 0 }
            switch ($how) {
                'alinir' { 'surucu-yok' }
                'kapatilir' { exit 1 }
                'coker' { [Environment]::Exit(-1073740791) }
                'donar' { Start-Sleep 60 }
                'acamaz' { 'engelli' }
                default { 'iyi' }
            }
        }
    "#;

    /// Motoru verilen biçimde biten bir gözetmen: gördüğü durumlar ve durdurma ucu.
    fn supervise(how: &str) -> (Arc<Mutex<Vec<&'static str>>>, Sender<()>, impl FnOnce()) {
        let config = Config { method: how.into(), ..crate::config::default() };
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (stop, stopped) = channel();
        let notes = Arc::clone(&seen);
        let thread = std::thread::spawn(move || {
            run(&config, &mut Watcher::new(vec![]), &stopped, &|phase| {
                notes.lock().unwrap().push(match phase {
                    Phase::Starting => "açılıyor",
                    Phase::On => "açık",
                    Phase::Blocked => "engelli",
                    Phase::Paused(_) => "duraklatıldı",
                    Phase::Broken(_) => "bozuk",
                    Phase::Taken => "kapatıldı",
                });
            });
        });
        (seen, stop, move || thread.join().unwrap())
    }

    fn wait_for(seen: &Mutex<Vec<&'static str>>, enough: impl Fn(&[&'static str]) -> bool) {
        let started = Instant::now();
        while !enough(&seen.lock().unwrap()) {
            assert!(started.elapsed() < Duration::from_secs(30), "{:?}", seen.lock().unwrap());
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Başka bir program kapatınca motor bir daha açılmaz; durdurma isteği yine işler.
    fn stays_closed(how: &str, expected: &[&str]) {
        let (seen, stop, join) = supervise(how);
        wait_for(&seen, |s| s.contains(&"kapatıldı"));
        // Kendi çökseydi bir saniye sonra yeniden açılırdı.
        std::thread::sleep(Duration::from_secs(3));
        assert_eq!(*seen.lock().unwrap(), expected);
        drop(stop);
        join();
    }

    #[test]
    fn does_not_reopen_when_the_driver_is_taken_away() {
        stays_closed("alinir", &["açılıyor", "açık", "kapatıldı"]);
    }

    #[test]
    fn does_not_reopen_when_killed_from_outside() {
        stays_closed("kapatilir", &["açılıyor", "açık", "kapatıldı"]);
    }

    #[test]
    fn does_not_insist_when_the_driver_may_not_open() {
        stays_closed("acilmaz", &["açılıyor", "kapatıldı"]);
    }

    #[test]
    fn reopens_after_its_own_crash() {
        reopens("coker");
    }

    #[test]
    fn reopens_after_a_freeze() {
        reopens("donar");
    }

    fn reopens(how: &str) {
        let (seen, stop, join) = supervise(how);
        wait_for(&seen, |s| s.iter().filter(|p| **p == "açık").count() >= 2);
        assert!(!seen.lock().unwrap().contains(&"kapatıldı"));
        drop(stop);
        join();
    }

    #[test]
    fn keeps_running_until_asked_to_stop() {
        let (seen, stop, join) = supervise("saglam");
        wait_for(&seen, |s| s.contains(&"açık"));
        std::thread::sleep(PING_EVERY * 4);
        drop(stop);
        join();
        assert_eq!(*seen.lock().unwrap(), ["açılıyor", "açık"]);
    }

    /// Siteler açılmıyor diye motor kapanmaz; ne yapılacağına `Control` karar verir.
    #[test]
    fn blocked_sites_are_reported_while_the_engine_keeps_running() {
        let (seen, stop, join) = supervise("acamaz");
        wait_for(&seen, |s| s.iter().filter(|p| **p == "engelli").count() >= 2);
        drop(stop);
        join();
        let seen = seen.lock().unwrap();
        assert_eq!(seen[..2], ["açılıyor", "açık"]);
        assert!(seen[2..].iter().all(|p| *p == "engelli"));
    }

    #[test]
    fn exit_codes_tell_a_crash_from_a_kill() {
        // abort, erişim ihlali, `main` hatası
        for code in [0xC000_0409_u32 as i32, 0xC000_0005_u32 as i32, 2] {
            assert!(crashed(code), "{code:#x}");
        }
        // Görev Yöneticisi ve taskkill, Stop-Process, hata ayıklayıcı
        for code in [0, 1, -1, 0x4001_0004] {
            assert!(!crashed(code), "{code:#x}");
        }
    }
}
