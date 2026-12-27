//! Motorun başına gelenleri günlüğe yazar: ağın gidip gelmesi, uyku, uygulamalara
//! gönderilen bildirim ve hatalar. Site adı ve uzak adres yazılmaz.
use crate::log;
use mydpi_divert::{connectivity, Connectivity};
use mydpi_engine::{Action, Engine, Event, Observer};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

/// Gözetmen yarım saniyede bir yoklar; bundan uzun ara uyku ya da donmadır.
const LONG_PAUSE: Duration = Duration::from_secs(5);
const SUMMARY_EVERY: Duration = Duration::from_secs(60);

/// Paket iş parçacıklarından artırılır; bu yüzden yalnızca sayaç.
#[derive(Default)]
struct Counts {
    /// Bildirimi tetikleyen bağlantının yerel portu; 0 ise bildirim yok.
    signal_port: AtomicU32,
    split: AtomicU32,
    resolved: AtomicU32,
    resolve_failed: AtomicU32,
    refused: AtomicU32,
    send_failed: AtomicU32,
}

impl Counts {
    fn add(&self, event: Event) {
        let counter = match event.action {
            Action::Signalled => return self.signal_port.store(event.local_port.into(), Relaxed),
            Action::Split => &self.split,
            Action::Resolved => &self.resolved,
            Action::ResolveFailed => &self.resolve_failed,
            Action::Refused => &self.refused,
            Action::SendFailed => &self.send_failed,
            _ => return,
        };
        counter.fetch_add(1, Relaxed);
    }

    /// Son özetten beri olanlar; hata yoksa ve `always` değilse `None`.
    fn summary(&self, always: bool) -> Option<String> {
        let failed = self.resolve_failed.load(Relaxed) + self.send_failed.load(Relaxed);
        if failed == 0 && !always {
            return None;
        }
        let take = |c: &AtomicU32| c.swap(0, Relaxed);
        Some(format!(
            "özet: bölünen {}, düzeltilen DNS {}, düzeltilemeyen DNS {}, reddedilen istek {}, gönderim hatası {}",
            take(&self.split),
            take(&self.resolved),
            take(&self.resolve_failed),
            take(&self.refused),
            take(&self.send_failed),
        ))
    }
}

pub struct Journal {
    counts: Arc<Counts>,
    network: Option<Connectivity>,
    last_look: SystemTime,
    last_summary: Instant,
}

impl Journal {
    pub fn new() -> Self {
        let network = connectivity();
        // Beklenen durum internetin olması; yalnızca başkaysa yazılır.
        if let Some(line) = network_change(Some(Connectivity::Internet), network) {
            log::write(line);
        }
        Self {
            counts: Arc::default(),
            network,
            last_look: SystemTime::now(),
            last_summary: Instant::now(),
        }
    }

    pub fn observer(&self) -> Observer {
        let counts = self.counts.clone();
        Arc::new(move |event| counts.add(event))
    }

    /// Her yoklamada çağrılır.
    pub fn look(&mut self, engine: &Engine) {
        // Uykuda geçen süre de sayılsın diye duvar saati; geri alınırsa fark yok sayılır.
        let pause = self.last_look.elapsed().unwrap_or_default();
        self.last_look = SystemTime::now();
        if pause > LONG_PAUSE {
            log::write(&format!("{} sn uyku ya da duraksama", pause.as_secs()));
        }
        let now = connectivity();
        if let Some(line) = network_change(self.network, now) {
            log::write(line);
        }
        self.network = now.or(self.network);
        if let Some(e) = engine.take_signal_error() {
            log::write(&format!("ağ değişikliği uygulamalara bildirilemedi: {e}"));
        }
        match self.counts.signal_port.swap(0, Relaxed) {
            0 => {}
            port => log::write(&format!(
                "bir uygulama eski sahte adrese gitti (yerel port {port}), ağ değişikliği bildirildi"
            )),
        }
        if self.last_summary.elapsed() >= SUMMARY_EVERY {
            self.last_summary = Instant::now();
            self.summarise(false);
        }
    }

    pub fn is_online(&self) -> bool {
        self.network == Some(Connectivity::Internet)
    }

    pub fn finish(&self) {
        self.summarise(true);
    }

    fn summarise(&self, always: bool) {
        if let Some(line) = self.counts.summary(always) {
            log::write(&line);
        }
    }
}

/// Windows'un kanısı değiştiyse günlük satırı. Sorulamadığında önceki bilgi geçerli kalır.
fn network_change(before: Option<Connectivity>, now: Option<Connectivity>) -> Option<&'static str> {
    if before == now {
        return None;
    }
    now.map(|n| match n {
        Connectivity::None => "ağ bağlantısı yok",
        Connectivity::Local => "yalnızca yerel ağ var, internet yok",
        Connectivity::Internet => "internet var",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(action: Action) -> Event {
        Event { local_port: 50123, remote: [192, 0, 2, 1].into(), remote_port: 443, action }
    }

    #[test]
    fn only_real_network_changes_are_written() {
        use Connectivity::{Internet, Local, None as Off};
        assert_eq!(network_change(Some(Internet), Some(Internet)), None);
        assert_eq!(network_change(Some(Internet), None), None, "sorulamadı, değişti denemez");
        assert_eq!(network_change(Some(Internet), Some(Off)), Some("ağ bağlantısı yok"));
        assert!(network_change(Some(Internet), Some(Local)).unwrap().contains("yerel"));
        assert_eq!(network_change(Some(Off), Some(Internet)), Some("internet var"));
    }

    #[test]
    fn summary_is_quiet_until_something_fails() {
        let c = Counts::default();
        c.add(event(Action::Split));
        c.add(event(Action::Passed));
        assert_eq!(c.summary(false), None);
        c.add(event(Action::ResolveFailed));
        let line = c.summary(false).unwrap();
        assert!(line.contains("bölünen 1,") && line.contains("düzeltilemeyen DNS 1,"));
        assert_eq!(c.summary(false), None, "sayaçlar sıfırlanmalı");
        c.add(event(Action::Signalled));
        assert_eq!(c.signal_port.load(Relaxed), 50123);
    }
}
