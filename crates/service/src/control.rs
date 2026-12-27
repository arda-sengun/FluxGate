//! Arayüzün istekleri ile gözetmenin buluştuğu yer. Ne isteniyorsa `Inner` içinde
//! durur; tek bir iş parçacığı (`run`) sırayla gerçeğe çevirir.
use crate::supervisor::{self, Phase, TuneEnd, WATCH_EVERY};
use crate::{config, install, log};
use mydpi_engine::watch::Watcher;
use mydpi_ipc::{Config, Connection, Listener, Mode, Power, Reply, Request, State, Tune, PIPE};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// `Wait` en geç bu kadar sonra yanıtlanır. Beklerken kapanan pencere ancak yanıt
/// yazılamayınca fark edilir; bu süre servisin kapanmasını o kadar geciktirir.
const WAIT_LIMIT: Duration =
    if cfg!(test) { Duration::from_millis(500) } else { Duration::from_secs(10) };
/// Motor kapalıyken ve arayüz bağlı değilken servis bu kadar sonra kendini kapatır:
/// kullanılmayan uygulamadan geriye yetkili bir süreç kalmasın.
const IDLE_LIMIT: Duration =
    if cfg!(test) { Duration::from_millis(500) } else { Duration::from_secs(20) };

/// Engelli siteler açılmayınca yöntem kendiliğinden aranır, ama bu süre içinde bir kez:
/// hiçbir yöntemin çalışmadığı hatta motor durmadan kapanıp açılmasın.
const AUTO_TUNE_EVERY: Duration = Duration::from_secs(6 * 3600);

struct Inner {
    state: State,
    /// Kullanıcı motorun açık olmasını istiyor.
    wanted: bool,
    restart: bool,
    tune: bool,
    cancel_tune: bool,
    auto_tuned: Option<Instant>,
    quit: bool,
    clients: usize,
}

enum Job {
    Engine(Config),
    Tune(Config),
    Quit,
}

pub struct Control {
    inner: Mutex<Inner>,
    /// `state` değişti.
    changed: Condvar,
    /// `state` dışındaki istekler değişti.
    work: Condvar,
}

impl Control {
    pub fn new(config: Config, on: bool) -> Self {
        let state = State {
            seq: 1,
            power: if on { Power::Starting } else { Power::Off },
            since: None,
            app: None,
            error: None,
            tune: Tune::Never,
            config,
        };
        let inner = Inner {
            state,
            wanted: on,
            restart: false,
            tune: false,
            cancel_tune: false,
            auto_tuned: None,
            quit: false,
            clients: 0,
        };
        Self { inner: Mutex::new(inner), changed: Condvar::new(), work: Condvar::new() }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn update(&self, inner: &mut Inner, change: impl FnOnce(&mut State)) {
        change(&mut inner.state);
        inner.state.seq += 1;
        self.changed.notify_all();
    }

    fn set_power(&self, inner: &mut Inner, power: Power) {
        self.update(inner, |s| {
            s.power = power;
            s.app = None;
            s.error = None;
            s.since = None;
        });
    }

    pub fn quit(&self) {
        self.lock().quit = true;
        self.work.notify_all();
    }

    /// Kullanıcı oturumu kapattı ya da bilgisayarı kapatıyor. "Hızlı başlatma" açıkken
    /// Windows servisleri durdurmaz, uyutur; "Windows ile başlat" kapalıysa motor
    /// sonraki açılışta çalışır durumda uyanmasın.
    pub fn signed_out(&self) {
        if !self.lock().state.config.boot {
            let _ = self.handle(Request::Power { on: false });
        }
    }

    pub fn handle(&self, request: Request) -> Reply {
        let mut inner = self.lock();
        match request {
            Request::Wait { seen } => {
                let wait = self
                    .changed
                    .wait_timeout_while(inner, WAIT_LIMIT, |i| i.state.seq == seen && !i.quit);
                inner = wait.unwrap_or_else(PoisonError::into_inner).0;
            }
            Request::Power { on: true } => {
                let failed = matches!(inner.state.power, Power::Error | Power::Taken);
                let retry = inner.wanted && failed;
                if !inner.wanted || retry {
                    config::remember_wanted(true);
                    inner.wanted = true;
                    inner.restart = retry;
                    self.set_power(&mut inner, Power::Starting);
                }
            }
            Request::Power { on: false } => {
                inner.cancel_tune = true;
                if inner.wanted {
                    config::remember_wanted(false);
                    inner.wanted = false;
                    self.set_power(&mut inner, Power::Stopping);
                }
            }
            Request::Configure { config } => {
                config::resolve(&config)?;
                if config != inner.state.config {
                    let boot = inner.state.config.boot;
                    if config.boot != boot {
                        install::start_with_windows(config.boot).map_err(|e| e.to_string())?;
                    }
                    if let Err(e) = config::save(&config) {
                        if config.boot != boot {
                            let _ = install::start_with_windows(boot);
                        }
                        return Err(e);
                    }
                    inner.restart |= inner.wanted && affects_engine(&inner.state.config, &config);
                    self.update(&mut inner, |s| s.config = config);
                }
            }
            Request::Tune => self.ask_tune(&mut inner),
        }
        self.work.notify_all();
        Ok(inner.state.clone())
    }

    fn ask_tune(&self, inner: &mut Inner) {
        if !matches!(inner.state.tune, Tune::Running { .. }) {
            inner.tune = true;
            inner.cancel_tune = false;
            self.update(inner, |s| s.tune = Tune::Running { step: 0, total: 0 });
        }
    }

    /// Kapatma istenene ya da kimse kalmayana kadar döner. Dönünce sürücü kaldırılmıştır.
    pub fn run(&self) {
        supervisor::start_clean();
        loop {
            match self.next_job() {
                Job::Quit => break,
                Job::Engine(config) => self.run_engine(&config),
                Job::Tune(config) => self.run_tune(&config),
            }
        }
    }

    fn next_job(&self) -> Job {
        let mut inner = self.lock();
        let mut idle_since = Instant::now();
        loop {
            if inner.quit {
                return Job::Quit;
            }
            if std::mem::take(&mut inner.tune) {
                return Job::Tune(inner.state.config.clone());
            }
            if inner.wanted {
                inner.restart = false;
                return Job::Engine(inner.state.config.clone());
            }
            if inner.state.power != Power::Off {
                self.set_power(&mut inner, Power::Off);
            }
            if inner.clients > 0 {
                inner = self.work.wait(inner).unwrap_or_else(PoisonError::into_inner);
                idle_since = Instant::now();
                continue;
            }
            let Some(left) = IDLE_LIMIT.checked_sub(idle_since.elapsed()) else {
                return Job::Quit;
            };
            let wait = self.work.wait_timeout(inner, left);
            inner = wait.unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    fn run_engine(&self, config: &Config) {
        // Ayarlar kaydedilmeden önce denetlendi.
        let closers = config::resolve(config).map(|r| r.closers).unwrap_or_default();
        let (stop, stopped) = channel::<()>();
        std::thread::scope(|scope| {
            scope.spawn(move || {
                supervisor::run(config, &mut Watcher::new(closers), &stopped, &|p| self.report(p));
            });
            let asked = |i: &mut Inner| i.wanted && !i.restart && !i.tune && !i.quit;
            drop(self.work.wait_while(self.lock(), asked));
            drop(stop);
        });
    }

    fn report(&self, phase: Phase) {
        let mut inner = self.lock();
        // Kapanırken gelen gecikmiş haberler "kapanıyor"u ezmesin.
        if !inner.wanted || inner.quit {
            return;
        }
        match phase {
            Phase::Starting => self.set_power(&mut inner, Power::Starting),
            Phase::On => {
                self.set_power(&mut inner, Power::On);
                self.update(&mut inner, |s| s.since = Some(now_ms()));
            }
            Phase::Paused(app) => {
                self.set_power(&mut inner, Power::Paused);
                self.update(&mut inner, |s| s.app = app);
            }
            Phase::Broken(why) => {
                self.set_power(&mut inner, Power::Error);
                self.update(&mut inner, |s| s.error = Some(why));
            }
            Phase::Taken => self.set_power(&mut inner, Power::Taken),
            Phase::Blocked => {
                if inner.auto_tuned.is_none_or(|t| t.elapsed() >= AUTO_TUNE_EVERY) {
                    log::write("engelli siteler açılmıyor, çalışan yöntem aranıyor");
                    inner.auto_tuned = Some(Instant::now());
                    self.ask_tune(&mut inner);
                    self.work.notify_all();
                }
            }
        }
    }

    fn run_tune(&self, config: &Config) {
        let closers = config::resolve(config).map(|r| r.closers).unwrap_or_default();
        let mut apps = Watcher::new(closers);
        // Oyun açıkken sürücü yüklenmemeli: kural yöntem ararken de geçerli.
        let end = if apps.any_running() {
            TuneEnd::Cancelled
        } else {
            let (stop, stopped) = channel::<()>();
            std::thread::scope(|scope| {
                let tuning = scope.spawn(move || {
                    supervisor::tune(config, &stopped, &|step, total| {
                        self.update(&mut self.lock(), |s| s.tune = Tune::Running { step, total });
                    })
                });
                while !tuning.is_finished() {
                    let inner = self.lock();
                    let (inner, _) = self
                        .work
                        .wait_timeout(inner, WATCH_EVERY)
                        .unwrap_or_else(PoisonError::into_inner);
                    let cancelled = inner.cancel_tune || inner.quit;
                    drop(inner);
                    if cancelled || apps.any_running() {
                        break;
                    }
                }
                drop(stop);
                tuning.join().unwrap_or(TuneEnd::Cancelled)
            })
        };
        let mut inner = self.lock();
        let result = match end {
            TuneEnd::Found(method) => {
                let mut config = inner.state.config.clone();
                config.method = method;
                match config::resolve(&config).and_then(|_| config::save(&config)) {
                    Ok(()) => {
                        inner.state.config = config;
                        Tune::Found
                    }
                    Err(e) => {
                        log::write(&format!("bulunan yöntem kaydedilemedi: {e}"));
                        Tune::Failed
                    }
                }
            }
            TuneEnd::Other(result) => result,
            TuneEnd::Cancelled => Tune::Failed,
        };
        self.update(&mut inner, |s| s.tune = result);
    }

    fn count_client(&self, by: isize) {
        let mut inner = self.lock();
        inner.clients = inner.clients.saturating_add_signed(by);
        self.work.notify_all();
    }

    fn serve(&self, mut connection: Connection) {
        while let Ok(Some(request)) = connection.read::<Request>() {
            if connection.write(&self.handle(request)).is_err() {
                break;
            }
        }
    }
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Kullanılmayan listedeki değişiklik için motoru yeniden başlatmaya gerek yok.
fn affects_engine(old: &Config, new: &Config) -> bool {
    let list = |c: &Config| match c.mode {
        Mode::TumSiteler => c.exceptions.clone(),
        Mode::YalnizcaListem => c.hosts.clone(),
    };
    old.mode != new.mode
        || old.method != new.method
        || old.rules != new.rules
        || list(old) != list(new)
}

/// Kanalı açar ve bağlananlara ayrı iş parçacıklarında yanıt verir. Kanal
/// açılamazsa motor yine çalışır; arayüz bağlanana kadar yeniden denenir.
pub fn listen(control: Arc<Control>) {
    std::thread::spawn(move || {
        let mut told = false;
        let mut listener = loop {
            match Listener::new(PIPE) {
                Ok(l) => break l,
                Err(e) if !told => {
                    log::write(&format!("arayüz kanalı açılamadı: {e}"));
                    told = true;
                }
                Err(_) => std::thread::sleep(Duration::from_secs(1)),
            }
        };
        loop {
            let Ok(connection) = listener.accept() else {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            };
            let control = Arc::clone(&control);
            control.count_client(1);
            std::thread::spawn(move || {
                control.serve(connection);
                control.count_client(-1);
            });
        }
    });
}

/// `time` kadar bekler; bu sırada durdurma isteği gelirse `true`.
pub fn stopped(stop: &std::sync::mpsc::Receiver<()>, time: Duration) -> bool {
    !matches!(stop.recv_timeout(time), Err(RecvTimeoutError::Timeout))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn control(on: bool) -> Control {
        Control::new(config::default(), on)
    }

    #[test]
    fn late_news_does_not_undo_a_stop() {
        let c = control(true);
        c.report(Phase::On);
        assert_eq!(c.lock().state.power, Power::On);
        assert!(c.lock().state.since.is_some());
        c.lock().wanted = false;
        let mut inner = c.lock();
        c.set_power(&mut inner, Power::Stopping);
        drop(inner);
        c.report(Phase::On);
        assert_eq!(c.lock().state.power, Power::Stopping);
        assert!(c.lock().state.since.is_none());
    }

    #[test]
    fn wait_returns_at_once_when_behind_and_wakes_on_change() {
        let c = Arc::new(control(true));
        let first = c.handle(Request::Wait { seen: 0 }).unwrap();
        let waiting = {
            let c = Arc::clone(&c);
            std::thread::spawn(move || c.handle(Request::Wait { seen: first.seq }).unwrap())
        };
        std::thread::sleep(Duration::from_millis(50));
        c.report(Phase::Paused(Some("oyun.exe".into())));
        assert_eq!(waiting.join().unwrap().power, Power::Paused);
        let now = c.handle(Request::Wait { seen: 0 }).unwrap();
        assert_eq!(now.app.as_deref(), Some("oyun.exe"));
    }

    #[test]
    fn a_taken_driver_is_retried_only_on_request() {
        let c = control(true);
        c.report(Phase::Taken);
        assert_eq!(c.lock().state.power, Power::Taken);
        assert!(!c.lock().restart);
        assert_eq!(c.handle(Request::Power { on: true }).unwrap().power, Power::Starting);
        assert!(c.lock().restart);
    }

    #[test]
    fn blocked_sites_start_one_search_and_do_not_repeat_it() {
        let c = control(true);
        c.report(Phase::On);
        c.report(Phase::Blocked);
        assert!(matches!(c.next_job(), Job::Tune(_)));
        c.lock().state.tune = Tune::NotFound;
        c.report(Phase::Blocked);
        assert_eq!(c.lock().state.tune, Tune::NotFound);
        assert!(matches!(c.next_job(), Job::Engine(_)));
        // Kullanıcı istediğinde sınır yoktur.
        c.handle(Request::Tune).unwrap();
        assert!(matches!(c.next_job(), Job::Tune(_)));

        let c = control(true);
        c.handle(Request::Power { on: false }).unwrap();
        c.report(Phase::Blocked);
        assert_eq!(c.lock().state.tune, Tune::Never, "kapatılmışken aranmaz");
    }

    #[test]
    fn invalid_settings_are_refused_and_change_nothing() {
        let c = control(false);
        let mut bad = config::default();
        bad.exceptions = vec!["com".into()];
        assert!(c.handle(Request::Configure { config: bad }).is_err());
        assert_eq!(c.lock().state.config, config::default());
    }

    #[test]
    fn signing_out_stops_the_engine_only_without_start_with_windows() {
        let c = control(true);
        c.signed_out();
        assert!(c.lock().wanted);
        c.lock().state.config.boot = false;
        c.signed_out();
        assert!(!c.lock().wanted);
        assert_eq!(c.lock().state.power, Power::Stopping);
    }

    #[test]
    fn only_the_list_in_use_restarts_the_engine() {
        let old = config::default();
        let mut new = old.clone();
        new.hosts.push("ornek.com".into());
        new.boot = false;
        assert!(!affects_engine(&old, &new));
        new.exceptions.push("ornek.com".into());
        assert!(affects_engine(&old, &new));
    }

    #[test]
    fn idle_service_leaves_unless_someone_is_connected() {
        let c = Arc::new(control(false));
        c.count_client(1);
        let next = {
            let c = Arc::clone(&c);
            std::thread::spawn(move || matches!(c.next_job(), Job::Quit))
        };
        std::thread::sleep(Duration::from_millis(50));
        assert!(!next.is_finished());
        c.quit();
        assert!(next.join().unwrap());
    }

    /// Pencere haber beklerken kapanırsa servis bunu fark edip kendini kapatır.
    #[test]
    fn service_leaves_after_a_waiting_client_vanishes() {
        let name = format!(r"\\.\pipe\MyDpi-control-test-{}", std::process::id());
        let mut listener = Listener::new(&name).unwrap();
        let mut client = mydpi_ipc::connect(&name, Duration::from_secs(2)).unwrap();
        let connection = listener.accept().unwrap();
        let c = Arc::new(control(false));
        c.count_client(1);
        let server = Arc::clone(&c);
        std::thread::spawn(move || {
            server.serve(connection);
            server.count_client(-1);
        });
        client.write(&Request::Wait { seen: 0 }).unwrap();
        let seen = client.read::<Reply>().unwrap().unwrap().unwrap().seq;
        client.write(&Request::Wait { seen }).unwrap();
        drop(client);
        let started = Instant::now();
        assert!(matches!(c.next_job(), Job::Quit));
        let took = started.elapsed();
        assert!(took >= IDLE_LIMIT && took < WAIT_LIMIT + IDLE_LIMIT + Duration::from_secs(1));
    }
}
