//! Motor açıkken engelli sitelerin gerçekten açılıp açılmadığını denetler. Açılmıyorsa
//! bu hatta başka bir yöntem gerekir; kullanıcının bunu bilip aratması beklenmez.
use mydpi_core::hosts::HostList;
use mydpi_engine::tune::{check, Health};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Ağ geldikten sonra denetime kadar geçen süre.
const SETTLE: Duration = Duration::from_secs(5);
/// Bağlantısı sık kopan hatta her kopuştan sonra yeniden denetlenmez.
const EVERY: Duration = Duration::from_secs(10 * 60);
const BETWEEN_TRIES: Duration = Duration::from_secs(8);
const TRIES: usize = 4;

pub struct Checkup {
    hosts: Arc<HostList>,
    due: Option<Instant>,
    last: Option<Instant>,
    was_online: bool,
    blocked: Arc<AtomicBool>,
}

impl Checkup {
    pub fn new(hosts: HostList) -> Self {
        Self {
            hosts: Arc::new(hosts),
            due: None,
            last: None,
            was_online: false,
            blocked: Arc::default(),
        }
    }

    /// Her yoklamada çağrılır; ağa ayrı bir iş parçacığında bakılır. Engelli sitelerin
    /// açılmadığı kesinleşince bir kez `true` döner.
    pub fn look(&mut self, online: bool) -> bool {
        if self.is_due(online, Instant::now()) {
            let (hosts, blocked) = (Arc::clone(&self.hosts), Arc::clone(&self.blocked));
            std::thread::spawn(move || {
                if is_blocked(|| check(&hosts), std::thread::sleep) {
                    blocked.store(true, Relaxed);
                }
            });
        }
        self.blocked.swap(false, Relaxed)
    }

    fn is_due(&mut self, online: bool, now: Instant) -> bool {
        let came_back = online && !self.was_online;
        self.was_online = online;
        if came_back && self.last.is_none_or(|t| now.duration_since(t) >= EVERY) {
            self.due = Some(now + SETTLE);
        }
        if self.hosts.iter().next().is_none() || !online || self.due.is_none_or(|d| d > now) {
            return false;
        }
        self.due = None;
        self.last = Some(now);
        true
    }
}

/// Tek bir kötü an yetmez: iki denetim üst üste aynı sonucu vermeli.
fn is_blocked(mut check: impl FnMut() -> Health, wait: impl Fn(Duration)) -> bool {
    let mut blocked = 0;
    for _ in 0..TRIES {
        match check() {
            Health::Fine => return false,
            Health::Blocked => blocked += 1,
            Health::Unknown => blocked = 0,
        }
        if blocked == 2 {
            return true;
        }
        wait(BETWEEN_TRIES);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocked_only_after_two_in_a_row() {
        use Health::{Blocked, Fine, Unknown};
        for (seen, expected) in [
            (&[Fine][..], false),
            (&[Blocked, Fine], false),
            (&[Blocked, Blocked], true),
            (&[Unknown, Blocked, Blocked], true),
            (&[Blocked, Unknown, Blocked, Unknown], false),
            (&[Unknown; 4], false),
        ] {
            let mut left = seen.iter().copied();
            assert_eq!(is_blocked(|| left.next().unwrap(), |_| {}), expected, "{seen:?}");
            assert_eq!(left.next(), None, "{seen:?}: gereğinden az denendi");
        }
    }

    #[test]
    fn looks_once_per_network_and_not_after_every_drop() {
        let list = || HostList::parse("discord.com").unwrap();
        let (mut c, start) = (Checkup::new(list()), Instant::now());
        let at = |seconds| start + Duration::from_secs(seconds);
        assert!(!c.is_due(false, at(0)) && !c.is_due(true, at(100)) && !c.is_due(true, at(104)));
        assert!(c.is_due(true, at(105)));
        assert!(!c.is_due(true, at(5000)), "ağ değişmedi");
        assert!(!c.is_due(false, at(300)) && !c.is_due(true, at(301)) && !c.is_due(true, at(310)));
        assert!(!c.is_due(false, at(800)) && !c.is_due(true, at(801)) && c.is_due(true, at(806)));

        let mut c = Checkup::new(HostList::default());
        assert!(!c.is_due(true, at(0)) && !c.is_due(true, at(9)), "denetlenecek site yok");
    }
}
