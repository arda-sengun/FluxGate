//! Paketleri alıp ne yapılacağına karar veren motor.
#![forbid(unsafe_code)]

mod distance_worker;
mod dns_worker;
pub mod doh;
pub mod forged;
pub mod probe;
mod quic_worker;
mod refuse_worker;
pub mod scope;
mod stale_worker;
mod tls_worker;
pub mod tune;
pub mod watch;

use mydpi_core::{apps::AppMatch, decoy::Fault, packet::Packet};
use mydpi_divert::{
    flush_dns_cache, image_path, tcp_owner, udp_owner, Address, Handle, Layer, Library,
    FLAG_RECV_ONLY, FLAG_SNIFF,
};
use scope::Scope;
use std::collections::{HashMap, HashSet};
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Yalnızca bir TLS ClientHello ile başlayan giden paketler. İndirme trafiği ve
/// aynı bağlantının sonraki paketleri bu koşula uymaz, sürücüden hiç çıkmaz.
const TLS_FILTER: &str = "outbound and !loopback and tcp.DstPort == 443 \
     and tcp.PayloadLength > 5 and tcp.Payload[0] == 0x16 and tcp.Payload[1] == 0x03 \
     and tcp.Payload[5] == 0x01";
/// QUIC Initial: uzun başlık, v1 (0xC0-0xCF) ya da v2 (0xD0-0xDF). Alt dört bit
/// şifreli olduğu için aralıkla sorulur. Kurulmuş bağlantının paketleri uymaz.
const QUIC_FILTER: &str = "outbound and !loopback and udp.DstPort == 443 \
     and udp.PayloadLength >= 1200 and udp.Payload[0] >= 0xC0 and udp.Payload[0] <= 0xDF";
/// Yalnızca gelen DNS yanıtları.
const DNS_FILTER: &str = "inbound and !loopback and udp.SrcPort == 53 \
     and udp.PayloadLength > 12 and udp.Payload[2] >= 0x80";
/// Yalnızca bağlantı isteğinin ilk paketi; kopyası alınır, bağlantı bekletilmez.
const CONNECT_FILTER: &str = "outbound and !loopback and tcp.Syn and !tcp.Ack";
/// Yalnızca HTTPS sunucularının bağlantı kabulü; kopyası alınır.
const ACCEPT_FILTER: &str = "inbound and !loopback and tcp.SrcPort == 443 and tcp.Syn and tcp.Ack";

/// Aynı paketi bekleyen filtrelerden önceliği yüksek olan önce görür.
const FIRST: i16 = 1;
/// Kapsam dışı bir siteye verilen sahte adresin uygulamada kalabileceği süre;
/// ölçülen en uzun ömür 15 dakikaydı.
const SPARE_FOR: Duration = Duration::from_secs(20 * 60);

const MAX_PACKET: usize = 40 + 0xffff;
const MAX_DISTANCES: usize = 4096;
/// Gidiş ve dönüş yolu aynı uzunlukta olmayabilir; bu kadar yönlendirici pay bırakılır.
const SHORT_OF_SERVER: u8 = 3;
/// Bundan kısa ömürlü paket evdeki modemi ancak geçer.
const MIN_TTL: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cuts {
    /// Hiçbir paketi değiştirme.
    None,
    /// Alan adının ortası.
    Name,
    /// Yükün başından sabit uzaklık.
    At(u16),
    /// Hem sabit uzaklık hem alan adının ortası: üç parça.
    AtAndName(u16),
    /// Alan adının sonuna kadar, her `n` baytta bir.
    Every(u16),
}

/// Gerçek istekten önce, içinde zararsız bir site adı olan bir yanıltma paketi gönderilir.
/// Sunucu onu üçünde de kabul etmez.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decoy {
    OldSequence,
    BadChecksum,
    /// Sunucuya varmadan yolda biter.
    ShortLife,
}

/// Bir sitenin ClientHello paketine ne yapılacağı.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Strategy {
    pub cuts: Cuts,
    /// Son parçadan başlayarak gönder.
    pub reverse: bool,
    /// Parçalar arasındaki bekleme.
    pub gap_ms: u16,
    pub decoy: Option<Decoy>,
}

impl Strategy {
    pub const NONE: Self = Self::new(Cuts::None);

    pub const fn new(cuts: Cuts) -> Self {
        Self { cuts, reverse: false, gap_ms: 0, decoy: None }
    }

    pub const fn reversed(self) -> Self {
        Self { reverse: true, ..self }
    }

    pub const fn gap(self, gap_ms: u16) -> Self {
        Self { gap_ms, ..self }
    }

    pub const fn decoy(self, decoy: Decoy) -> Self {
        Self { decoy: Some(decoy), ..self }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Passed,
    Split,
    /// Sahte DNS yanıtının yerine DoH yanıtı kondu.
    Resolved,
    /// DoH'a ulaşılamadı; sahte yanıt yerine hata verildi.
    ResolveFailed,
    /// Engelli site için QUIC reddedildi.
    Rejected,
    /// Sahte adrese bağlantı isteği reddedildi.
    Refused,
    /// İşlenecekti, ama uygulama "dokunma" kuralında.
    Untouched,
    /// Bir uygulama eski sahte adrese gitti; uygulamalara ağ değişikliği bildirildi.
    Signalled,
    SendFailed,
}

/// Ölçüm içindir, hiçbir yere yazılmaz.
#[derive(Debug, Clone, Copy)]
pub struct Event {
    pub local_port: u16,
    pub remote: IpAddr,
    pub remote_port: u16,
    pub action: Action,
}

pub type Observer = Arc<dyn Fn(Event) + Send + Sync>;

pub struct Config {
    pub scope: Scope,
    /// Kısa ömürlü yanıltma paketi için sunucuların uzaklığı da izlenir. Bu yalnızca
    /// motor açılırken kararlaştırılır.
    pub strategy: Strategy,
    /// Hangi siteye bağlanırsa bağlansın paketlerine dokunulmayacak uygulamalar.
    pub untouched: Vec<AppMatch>,
    /// Sahte DNS yanıtlarını düzelt.
    pub dns: bool,
    /// Engelli sitelerde QUIC'i reddet.
    pub reject_quic: bool,
    /// Yalnızca test: yerel (loopback) TLS paketlerini işle.
    pub loopback_test: bool,
}

pub(crate) struct Shared {
    scope: Scope,
    untouched: Vec<AppMatch>,
    strategy: RwLock<Strategy>,
    observer: Observer,
    /// `scope` içinde adı geçen sitelerin DNS yanıtlarından öğrenilen adresleri.
    learned: Mutex<Recent<IpAddr>>,
    /// Sahte DNS yanıtı gelmiş adlar.
    blocked: Mutex<Recent<String>>,
    forged: RwLock<HashSet<IpAddr>>,
    /// Bilinen sahte adresler için bildirim gönderildi. Bildirim bütün uygulamalara
    /// gider; yinelemek istisnadaki siteye her girişte bağlantıları boşuna tazeletirdi.
    signalled: AtomicBool,
    signal_error: Mutex<Option<io::Error>>,
    /// Dokunulmayan bir siteye en son ne zaman sahte adres verildiği.
    spared: Mutex<Option<Instant>>,
    /// Sunucuların kaç yönlendirici ötede olduğu.
    distances: Mutex<HashMap<IpAddr, u8>>,
}

/// Boyutu ve ömrü sınırlı küme.
struct Recent<T>(HashMap<T, Instant>);

impl<T> Default for Recent<T> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

impl<T: Eq + std::hash::Hash> Recent<T> {
    const MAX: usize = 4096;
    const LIFE: Duration = Duration::from_secs(24 * 3600);

    fn insert(&mut self, item: T) {
        if self.0.len() >= Self::MAX {
            self.0.retain(|_, since| since.elapsed() < Self::LIFE);
        }
        if self.0.len() < Self::MAX {
            self.0.insert(item, Instant::now());
        }
    }

    fn contains<Q: Eq + std::hash::Hash + ?Sized>(&self, item: &Q) -> bool
    where
        T: std::borrow::Borrow<Q>,
    {
        self.0.get(item).is_some_and(|since| since.elapsed() < Self::LIFE)
    }
}

impl Shared {
    fn learn(&self, addresses: Vec<IpAddr>) {
        let mut known = self.learned.lock().unwrap_or_else(|e| e.into_inner());
        addresses.into_iter().for_each(|ip| known.insert(ip));
    }

    fn mark_blocked(&self, host: &str) {
        self.blocked.lock().unwrap_or_else(|e| e.into_inner()).insert(host.to_owned());
    }

    fn is_forged(&self, addresses: &[IpAddr]) -> bool {
        let known = self.forged.read().unwrap_or_else(|e| e.into_inner());
        addresses.iter().any(|ip| known.contains(ip))
    }

    /// En az biri yeniyse `true`.
    fn add_forged(&self, found: &[IpAddr]) -> bool {
        let mut known = self.forged.write().unwrap_or_else(|e| e.into_inner());
        let new = found.iter().filter(|ip| known.insert(**ip)).count() > 0;
        if new {
            self.signalled.store(false, Relaxed);
        }
        new
    }

    /// İstisnadaki ya da listede olmayan bir site sahte adres aldı. Bağlantı isteğinde
    /// site adı görünmediği için bir süre kimse reddedilmez.
    fn spare_forged(&self) {
        *self.spared.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    }

    fn refuses(&self, destination: IpAddr, port: u16) -> bool {
        let spared = *self.spared.lock().unwrap_or_else(|e| e.into_inner());
        port == 443
            && forged::KNOWN.contains(&destination)
            && spared.is_none_or(|since| since.elapsed() >= SPARE_FOR)
    }

    fn needs_signal(&self, destination: IpAddr) -> bool {
        !self.signalled.load(Relaxed) && self.is_forged(&[destination])
    }

    fn signal_sent(&self) {
        self.signalled.store(true, Relaxed);
    }

    /// QUIC de aynı ada göre engellendiği için yalnızca engelli olduğu bilinen
    /// sitelerde reddedilir; diğerlerinin hızı etkilenmez.
    fn rejects_quic(&self, host: &str) -> bool {
        let host = host.to_ascii_lowercase();
        let blocked = || self.blocked.lock().unwrap_or_else(|e| e.into_inner()).contains(&*host);
        self.scope.includes(&host) && (matches!(self.scope, Scope::Only(_)) || blocked())
    }

    /// Yalnızca işlenecek paketler için sorulur.
    fn is_untouched(&self, packet: &Packet<'_>) -> bool {
        !self.untouched.is_empty() && self.owner(packet).is_some_and(|p| self.lists(&p))
    }

    /// Sahibi bulunan ve "dokunma" kuralında olmayan bir uygulamanın paketi.
    fn may_interfere(&self, packet: &Packet<'_>) -> bool {
        self.owner(packet).is_some_and(|p| !self.lists(&p))
    }

    fn owner(&self, packet: &Packet<'_>) -> Option<PathBuf> {
        let local = SocketAddr::new(packet.src, packet.src_port);
        let owner = match packet.tcp {
            Some(_) => tcp_owner(local, SocketAddr::new(packet.dst, packet.dst_port)),
            None => udp_owner(local),
        };
        owner.and_then(image_path)
    }

    fn lists(&self, program: &Path) -> bool {
        let name = program.file_name().unwrap_or_default().to_string_lossy();
        self.untouched.iter().any(|a| a.accepts(&name, || Some(program)))
    }

    fn set_distance(&self, ip: IpAddr, hops: u8) {
        let mut known = self.distances.lock().unwrap_or_else(|e| e.into_inner());
        if known.len() >= MAX_DISTANCES {
            known.clear();
        }
        known.insert(ip, hops);
    }

    fn distance(&self, ip: IpAddr) -> Option<u8> {
        self.distances.lock().unwrap_or_else(|e| e.into_inner()).get(&ip).copied()
    }

    /// Yanıltma paketine konacak kusur. Sunucunun uzaklığı bilinmiyorsa ya da sunucu çok
    /// yakınsa kısa ömürlü paket gönderilmez: sunucuya ulaşırsa bağlantıyı bozardı.
    fn fault(&self, decoy: Decoy, server: IpAddr) -> Option<Fault> {
        match decoy {
            Decoy::OldSequence => Some(Fault::OldSequence),
            Decoy::BadChecksum => Some(Fault::BadChecksum),
            Decoy::ShortLife => {
                let ttl = self.distance(server)?.checked_sub(SHORT_OF_SERVER)?;
                (ttl >= MIN_TTL).then_some(Fault::Ttl(ttl))
            }
        }
    }

    fn is_learned(&self, ip: IpAddr) -> bool {
        self.learned.lock().unwrap_or_else(|e| e.into_inner()).contains(&ip)
    }

    fn strategy(&self) -> Strategy {
        *self.strategy.read().unwrap_or_else(|e| e.into_inner())
    }
}

/// Bir tutamaç ve üzerinde çalışılan paketin ne zamandır elde tutulduğu.
pub(crate) struct Worker {
    handle: Handle,
    started: Instant,
    /// `started`tan beri geçen ms + 1; 0 ise paket bekleniyor.
    busy_since: AtomicU64,
}

impl Worker {
    fn now(&self) -> u64 {
        self.started.elapsed().as_millis() as u64 + 1
    }

    fn recv(&self, buf: &mut [u8]) -> io::Result<(usize, Address)> {
        self.busy_since.store(0, Relaxed);
        let got = self.handle.recv(buf);
        self.busy_since.store(self.now(), Relaxed);
        got
    }

    fn busy_for(&self) -> Duration {
        match self.busy_since.load(Relaxed) {
            0 => Duration::ZERO,
            since => Duration::from_millis(self.now().saturating_sub(since)),
        }
    }
}

pub struct Engine {
    shared: Arc<Shared>,
    workers: Vec<Arc<Worker>>,
    threads: Vec<JoinHandle<()>>,
    dns: bool,
}

impl Engine {
    pub fn start(windivert_dir: &Path, config: Config, observer: Observer) -> io::Result<Self> {
        let lib = Library::load(windivert_dir)?;
        let shared = Arc::new(Shared {
            scope: config.scope,
            untouched: config.untouched,
            strategy: RwLock::new(config.strategy),
            observer,
            learned: Mutex::default(),
            blocked: Mutex::default(),
            forged: RwLock::new(forged::KNOWN.into()),
            signalled: AtomicBool::new(false),
            signal_error: Mutex::default(),
            spared: Mutex::default(),
            distances: Mutex::default(),
        });
        let mut engine = Self { shared, workers: vec![], threads: vec![], dns: config.dns };
        let tls_filter = match config.loopback_test {
            true => TLS_FILTER.replace("!loopback", "loopback"),
            false => TLS_FILTER.into(),
        };
        engine.spawn(lib, "tls", &tls_filter, |w, s| tls_worker::run(w, s))?;
        if config.strategy.decoy == Some(Decoy::ShortLife) {
            let copy = FLAG_SNIFF | FLAG_RECV_ONLY;
            engine.spawn_with(lib, "uzaklık", ACCEPT_FILTER, 0, copy, |w, s| {
                distance_worker::run(w, s)
            })?;
        }
        if config.reject_quic {
            engine.spawn(lib, "quic", QUIC_FILTER, |w, s| quic_worker::run(w, s))?;
        }
        if config.dns {
            engine.spawn(lib, "dns", DNS_FILTER, dns_worker::run)?;
            flush_dns_cache();
            let copy = FLAG_SNIFF | FLAG_RECV_ONLY;
            // Reddedilen istek bu filtreye ulaşmazdı; bildirim için önce o görmeli.
            engine.spawn_with(lib, "bağlantı", CONNECT_FILTER, FIRST, copy, |w, s| {
                stale_worker::run(w, s)
            })?;
            engine.spawn(lib, "sahte adres", &refuse_worker::filter(), |w, s| {
                refuse_worker::run(w, s)
            })?;
        }
        Ok(engine)
    }

    /// Ağ değişikliği bildirilemediyse nedeni: açık uygulamalar sahte adresi süresi
    /// dolana kadar hatırlar, motor yine çalışır. Her hata bir kez döner.
    pub fn take_signal_error(&self) -> Option<io::Error> {
        self.shared.signal_error.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    fn spawn(
        &mut self,
        lib: &'static Library,
        name: &str,
        filter: &str,
        run: impl FnOnce(&Arc<Worker>, &Arc<Shared>) + Send + 'static,
    ) -> io::Result<()> {
        self.spawn_with(lib, name, filter, 0, 0, run)
    }

    fn spawn_with(
        &mut self,
        lib: &'static Library,
        name: &str,
        filter: &str,
        priority: i16,
        flags: u64,
        run: impl FnOnce(&Arc<Worker>, &Arc<Shared>) + Send + 'static,
    ) -> io::Result<()> {
        let handle = Handle::open(lib, filter, Layer::Network, priority, flags)
            .map_err(|e| io::Error::new(e.kind(), format!("{name} filtresi açılamadı: {e}")))?;
        let worker =
            Arc::new(Worker { handle, started: Instant::now(), busy_since: AtomicU64::new(0) });
        self.workers.push(worker.clone());
        let shared = self.shared.clone();
        let builder = std::thread::Builder::new().name(name.into());
        self.threads.push(builder.spawn(move || run(&worker, &shared))?);
        Ok(())
    }

    /// Yeni bağlantılardan itibaren geçerli olur. `Decoy::ShortLife`, ancak motor onunla
    /// açıldıysa iş görür.
    pub fn set_strategy(&self, strategy: Strategy) {
        *self.shared.strategy.write().unwrap_or_else(|e| e.into_inner()) = strategy;
    }

    /// Bir iş parçacığı yalnızca sürücü paket vermeyi kesince biter: motor durdurulmadıysa
    /// sürücüyü başka biri kapatmıştır.
    pub fn lost_driver(&self) -> bool {
        self.threads.iter().any(std::thread::JoinHandle::is_finished)
    }

    /// Hiçbir iş parçacığı bir pakete takılmamış.
    pub fn is_healthy(&self, limit: Duration) -> bool {
        self.workers.iter().all(|w| w.busy_for() < limit)
    }

    /// Kuyruktaki paketleri de bırakıp tutamaçları kapatır.
    pub fn stop(self) {}
}

impl Drop for Engine {
    fn drop(&mut self) {
        for w in &self.workers {
            w.handle.shutdown_recv();
        }
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
        self.workers.clear();
        if self.dns {
            flush_dns_cache();
        }
    }
}

/// Paketi olduğu gibi geri bırakır.
fn pass(handle: &Handle, packet: &[u8], addr: &Address) -> Action {
    match handle.send(packet, addr) {
        Ok(()) => Action::Passed,
        Err(_) => Action::SendFailed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shared() -> Shared {
        Shared {
            scope: Scope::Only(Default::default()),
            untouched: vec![],
            strategy: RwLock::new(Strategy::NONE),
            observer: Arc::new(|_| {}),
            learned: Mutex::default(),
            blocked: Mutex::default(),
            forged: RwLock::new(forged::KNOWN.into()),
            signalled: AtomicBool::new(false),
            signal_error: Mutex::default(),
            spared: Mutex::default(),
            distances: Mutex::default(),
        }
    }

    #[test]
    fn short_lived_decoy_never_reaches_the_server() {
        let (s, ip) = (shared(), "192.0.2.7".parse().unwrap());
        assert_eq!(s.fault(Decoy::ShortLife, ip), None, "uzaklık bilinmiyor");
        for (hops, expected) in [(0, None), (4, None), (5, Some(2)), (12, Some(9))] {
            s.set_distance(ip, hops);
            assert_eq!(s.fault(Decoy::ShortLife, ip), expected.map(Fault::Ttl), "{hops}");
        }
        assert_eq!(s.fault(Decoy::OldSequence, ip), Some(Fault::OldSequence));
        for i in 0..=MAX_DISTANCES as u32 {
            s.set_distance(IpAddr::V4(i.into()), 9);
        }
        assert!(s.distances.lock().unwrap().len() <= MAX_DISTANCES);
    }

    #[test]
    fn only_a_forged_destination_needs_a_signal() {
        let s = shared();
        assert!(!s.needs_signal("1.1.1.1".parse().unwrap()));
        assert!(forged::KNOWN.into_iter().all(|ip| s.needs_signal(ip)));
    }

    #[test]
    fn refuses_only_measured_addresses_on_https() {
        let (s, found) = (shared(), "192.0.2.7".parse().unwrap());
        assert!(forged::KNOWN.into_iter().all(|ip| s.refuses(ip, 443) && !s.refuses(ip, 80)));
        assert!(s.add_forged(&[found]) && !s.refuses(found, 443), "yeni bulunan reddedilmez");
        assert!(!s.refuses("1.1.1.1".parse().unwrap(), 443));
    }

    #[test]
    fn refuses_nobody_while_an_untouched_site_may_hold_the_address() {
        let s = shared();
        s.spare_forged();
        assert!(!s.refuses(forged::KNOWN[0], 443));
        *s.spared.lock().unwrap() = Instant::now().checked_sub(SPARE_FOR);
        assert!(s.refuses(forged::KNOWN[0], 443));
    }

    #[test]
    fn interferes_only_with_a_known_program_outside_the_rules() {
        use std::net::{TcpListener, TcpStream};
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(server.local_addr().unwrap()).unwrap();
        let (from, to) = (client.local_addr().unwrap(), client.peer_addr().unwrap());
        let syn = |src_port: u16| {
            let mut p = vec![0x45, 0, 0, 40, 0, 0, 0, 0, 64, 6, 0, 0, 127, 0, 0, 1, 127, 0, 0, 1];
            p.extend(src_port.to_be_bytes());
            p.extend(to.port().to_be_bytes());
            p.extend([0, 0, 0, 1, 0, 0, 0, 0, 0x50, 2, 0, 0, 0, 0, 0, 0]);
            p
        };
        let (ours, nobody) = (syn(from.port()), syn(1));
        let (ours, nobody) = (Packet::parse(&ours).unwrap(), Packet::parse(&nobody).unwrap());
        let mut s = shared();
        assert!(s.may_interfere(&ours) && !s.is_untouched(&ours));
        assert!(!s.may_interfere(&nobody), "sahibi bilinmeyene karışılmaz");
        let me = std::env::current_exe().unwrap();
        s.untouched = vec![AppMatch::parse(&me.to_string_lossy()).unwrap()];
        assert!(!s.may_interfere(&ours) && s.is_untouched(&ours));
    }

    #[test]
    fn one_signal_until_a_new_forged_address_is_found() {
        let (s, new) = (shared(), "192.0.2.7".parse().unwrap());
        s.signal_sent();
        assert!(!s.needs_signal(forged::KNOWN[0]));
        assert!(!s.add_forged(&[forged::KNOWN[0]]) && !s.needs_signal(forged::KNOWN[0]));
        assert!(!s.needs_signal(new));
        assert!(s.add_forged(&[new]) && s.needs_signal(new));
    }
}
