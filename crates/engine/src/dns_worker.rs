use crate::{
    doh::{Doh, Known},
    forged, pass, Action, Event, Shared, Worker, MAX_PACKET,
};
use mydpi_core::{
    dns,
    packet::{with_udp_payload, Packet},
};
use mydpi_divert::{connectivity, flush_dns_cache, Address, Connectivity};
use std::collections::HashSet;
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{sync_channel, Receiver, TrySendError};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

const WORKERS: usize = 8;
const QUEUE: usize = 128;
/// Yaygın yol MTU'larına parçalanmadan sığan en büyük DNS yanıtı.
const MAX_REPLY: usize = 1400;
const MAX_SERVERS: usize = 64;
/// Arama ağ varken de yanıtsız kalırsa denemeler arasındaki süreler.
const DISCOVER_WAITS: [u64; 6] = [5, 5, 10, 20, 40, 60];
const OFFLINE_WAIT: Duration = Duration::from_secs(5);

type Job = (Vec<u8>, Address);

/// Gelen DNS yanıtlarını izler. Sahte olmayanı hemen geri bırakır; sahtenin yerine
/// ayrı bir iş parçacığında DoH'tan alınan yanıtı koyar.
pub(crate) fn run(worker: &Arc<Worker>, shared: &Arc<Shared>) {
    let (jobs, queue) = sync_channel::<Job>(QUEUE);
    let queue = Arc::new(Mutex::new(queue));
    let doh = Arc::new(Doh::new());
    for _ in 0..WORKERS {
        // Tutamacı sahiplenmezler: motor kapanırken yanıt bekleyen sorgu,
        // tutamacın kapanmasını geciktirmesin.
        let (weak, shared) = (Arc::downgrade(worker), shared.clone());
        let (doh, queue) = (doh.clone(), queue.clone());
        std::thread::spawn(move || answer_loop(&weak, &shared, &doh, &queue));
    }
    let discovering = Arc::new(AtomicBool::new(false));
    let discover = || start_discovery(worker, shared, &doh, &discovering);
    discover();
    let mut servers: HashSet<IpAddr> = HashSet::new();
    let mut buf = vec![0u8; MAX_PACKET];
    while let Ok((len, addr)) = worker.recv(&mut buf) {
        let raw = &buf[..len];
        let packet = Packet::parse(raw).ok();
        if !packet.is_some_and(|p| is_forged(&p, shared)) {
            pass(&worker.handle, raw, &addr);
        } else if let Err(TrySendError::Full(_)) = jobs.try_send((raw.to_vec(), addr)) {
            // Kuyruk dolu: düşür, istemci birazdan yeniden sorar.
        }
        // Yeni bir DNS sunucusu çoğunlukla başka bir ağa geçildiğini gösterir.
        if packet.is_some_and(|p| servers.len() < MAX_SERVERS && servers.insert(p.src)) {
            discover();
        }
    }
}

fn start_discovery(
    worker: &Arc<Worker>,
    shared: &Arc<Shared>,
    doh: &Arc<Doh>,
    discovering: &Arc<AtomicBool>,
) {
    if discovering.swap(true, SeqCst) {
        return;
    }
    let (alive, shared) = (Arc::downgrade(worker), shared.clone());
    let (doh, discovering) = (doh.clone(), discovering.clone());
    std::thread::spawn(move || {
        let offline = || matches!(connectivity(), Some(Connectivity::None | Connectivity::Local));
        let search = || {
            let Some(found) = forged::discover(&doh) else { return false };
            if alive.strong_count() > 0 && shared.add_forged(&found) {
                flush_dns_cache();
            }
            true
        };
        let wait = |time| {
            std::thread::sleep(time);
            alive.strong_count() > 0
        };
        search_when_online(offline, search, wait);
        discovering.store(false, SeqCst);
    });
}

/// Bilgisayar açılırken motor Wi-Fi'dan önce çalışır: ağ yokken geçen süre deneme
/// sayılmaz. `wait`, motor bu arada kapandıysa `false` döner.
fn search_when_online(
    offline: impl Fn() -> bool,
    mut search: impl FnMut() -> bool,
    mut wait: impl FnMut(Duration) -> bool,
) {
    for seconds in DISCOVER_WAITS {
        while offline() {
            if !wait(OFFLINE_WAIT) {
                return;
            }
        }
        if search() || !wait(Duration::from_secs(seconds)) {
            return;
        }
    }
}

fn is_forged(packet: &Packet<'_>, shared: &Shared) -> bool {
    let reply = packet.payload();
    let Some(q) = dns::parse_reply(reply) else { return false };
    let addresses = dns::addresses(reply);
    if shared.is_forged(&addresses) {
        // İstisnadaki ya da listede olmayan siteye hiç dokunulmaz.
        let ours = shared.scope.includes(&q.name);
        if !ours {
            shared.spare_forged();
        }
        return ours;
    }
    if shared.scope.names_contain(&q.name) {
        shared.learn(addresses);
    }
    false
}

fn answer_loop(
    worker: &Weak<Worker>,
    shared: &Shared,
    doh: &Arc<Doh>,
    queue: &Mutex<Receiver<Job>>,
) {
    loop {
        let job = queue.lock().unwrap_or_else(|e| e.into_inner()).recv();
        let Ok((raw, addr)) = job else { return };
        let Ok(packet) = Packet::parse(&raw) else { continue };
        let (reply, mut action) = answer(packet.payload(), doh, shared);
        let Some(worker) = worker.upgrade() else { return };
        let sent = reply
            .and_then(|r| with_udp_payload(&packet, &r))
            .is_some_and(|r| worker.handle.send(&r, &addr.recomputed()).is_ok());
        if !sent {
            action = Action::SendFailed;
        }
        (shared.observer)(Event {
            local_port: packet.dst_port,
            remote: packet.src,
            remote_port: packet.src_port,
            action,
        });
    }
}

/// Daha önce sorulmuş adın yanıtı hemen verilir; süresi geçmişse arkada tazelenir.
fn look_up(doh: &Arc<Doh>, query: Vec<u8>) -> Option<Vec<u8>> {
    match doh.recall(&query, Instant::now()) {
        Some(Known::Fresh(reply)) => Some(reply),
        Some(Known::Stale(reply)) => {
            let doh = Arc::clone(doh);
            std::thread::spawn(move || doh.resolve(&query));
            Some(reply)
        }
        None => doh.resolve(&query),
    }
}

/// `forged` yanıtının yerine geçecek yanıt.
fn answer(forged: &[u8], doh: &Arc<Doh>, shared: &Shared) -> (Option<Vec<u8>>, Action) {
    let Some(q) = dns::parse_reply(forged) else { return (None, Action::ResolveFailed) };
    let real = dns::build_query(0, &q.name, q.qtype)
        .and_then(|query| look_up(doh, query))
        .and_then(|r| dns::answer_like(forged, r))
        .filter(|r| r.len() <= MAX_REPLY);
    let Some(real) = real else {
        // Sahte adresi vermek yerine hata: uygulama birazdan yeniden sorar.
        return (dns::failed_like(forged), Action::ResolveFailed);
    };
    let addresses = dns::addresses(&real);
    if !shared.is_forged(&addresses) {
        shared.mark_blocked(&q.name);
    }
    if shared.scope.names_contain(&q.name) {
        shared.learn(addresses);
    }
    (Some(real), Action::Resolved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn being_offline_does_not_use_up_the_tries() {
        let (waits, searches) = (Cell::new(0), Cell::new(0));
        let search = || {
            searches.set(searches.get() + 1);
            searches.get() == 2
        };
        let wait = |_| {
            waits.set(waits.get() + 1);
            true
        };
        search_when_online(|| waits.get() < 500, search, wait);
        assert_eq!((waits.get(), searches.get()), (501, 2));
    }

    #[test]
    fn gives_up_when_the_engine_stops_or_nothing_answers() {
        let searches = Cell::new(0);
        let search = || {
            searches.set(searches.get() + 1);
            false
        };
        search_when_online(|| true, search, |_| false);
        assert_eq!(searches.get(), 0);
        search_when_online(|| false, search, |_| true);
        assert_eq!(searches.get(), DISCOVER_WAITS.len());
    }
}
