//! DoH istemcisi (RFC 8484). Sunuculara IP adresiyle bağlanır; böylece kendi
//! adını çözmek için operatörün DNS'ine ihtiyaç duymaz. Sertifika bu IP için doğrulanır.
//!
//! Alınan yanıtlar bellekte tutulur. Bu motor yalnızca engelli siteler için DoH'a sorar;
//! uygulama o sırada bekler ve uzun sürerse "adres bulunamadı" der.
use mydpi_core::dns;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Cloudflare, Google ve AdGuard'ın süzmeyen sunucusu.
const SERVERS: [&str; 3] =
    ["https://1.1.1.1/dns-query", "https://8.8.8.8/dns-query", "https://94.140.14.140/dns-query"];
const TIMEOUT: Duration = Duration::from_millis(2500);
/// Bir sunucu bu sürede yanıtlamazsa sıradaki de denenir; ilk yanıt kazanır.
const NEXT_SERVER: Duration = Duration::from_millis(350);
/// Yeni bağlantı üç gidiş dönüş, açık olan bir gidiş dönüş sürer. Üç sunucu da boş
/// bağlantıyı en az 70 sn açık tutuyor (26 Aralık 2026'da ölçüldü).
const KEEP_CONNECTION: Duration = Duration::from_secs(60);

const MAX_KEPT: usize = 1024;
/// Süresi geçmiş yanıt bu kadar süre daha hemen verilir, arkada tazelenir (RFC 8767).
const KEEP: Duration = Duration::from_secs(24 * 3600);
/// Süresi geçmiş yanıtı alan uygulama bu kadar saniye sonra yeniden sorsun.
const STALE_TTL: u32 = 30;
/// Tazeleme sürerken ya da başarısız olunca aynı ad bu süre içinde yeniden sorulmaz.
const REFRESH_EVERY: Duration = Duration::from_secs(10);

struct Kept {
    reply: Vec<u8>,
    since: Instant,
    fresh_until: Instant,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Known {
    Fresh(Vec<u8>),
    /// Hemen verilebilir; çağıran arkada `resolve` ile tazelemeli.
    Stale(Vec<u8>),
}

pub struct Doh {
    agent: ureq::Agent,
    /// Son çalışan sunucu; sonraki sorgu ondan başlar.
    preferred: AtomicUsize,
    kept: Mutex<HashMap<(String, u16), Kept>>,
}

impl Doh {
    pub fn new() -> Self {
        // Sağlayıcı zaten kuruluysa dönen hata önemsiz.
        let _ = provider().as_ref().clone().install_default();
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .https_only(true)
            .proxy(None)
            .max_redirects(0)
            .max_idle_age(KEEP_CONNECTION)
            .build();
        Self { agent: config.into(), preferred: AtomicUsize::new(0), kept: Mutex::default() }
    }

    /// `query` ham DNS sorgusudur. Dönen yanıt aynı soruya ait ve aynı kimliktedir.
    pub fn resolve(&self, query: &[u8]) -> Option<Vec<u8>> {
        // RFC 8484 §4.1: önbellek dostu olsun diye kimlik 0 gönderilir.
        let mut body = query.to_vec();
        body.get_mut(..2)?.fill(0);
        let (agent, body) = (self.agent.clone(), Arc::new(body));
        let ask = move |n: usize| post(&agent, SERVERS[n], &body);
        let (winner, reply) =
            first_answer(self.preferred.load(Relaxed), ask, |r| usable(query, r))?;
        self.preferred.store(winner, Relaxed);
        self.keep(query, &reply, Instant::now());
        Some(reply)
    }

    fn keep(&self, query: &[u8], reply: &[u8], now: Instant) {
        let Some(q) = dns::parse_query(query).filter(|_| dns::rcode(reply) == Some(dns::NOERROR))
        else {
            return;
        };
        let ttl = dns::min_ttl(reply).unwrap_or(STALE_TTL).into();
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        if kept.len() >= MAX_KEPT {
            kept.clear();
        }
        let fresh_until = now + Duration::from_secs(ttl).min(KEEP);
        kept.insert((q.name, q.qtype), Kept { reply: reply.to_vec(), since: now, fresh_until });
    }

    /// Bu soruya daha önce alınmış yanıt, sorana uygun kimlikle.
    pub(crate) fn recall(&self, query: &[u8], now: Instant) -> Option<Known> {
        let q = dns::parse_query(query)?;
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        let entry = kept.get_mut(&(q.name, q.qtype))?;
        let left = entry.fresh_until.saturating_duration_since(now);
        if left.is_zero() && now.saturating_duration_since(entry.since) >= KEEP {
            return None;
        }
        let mut reply = dns::match_reply(query, entry.reply.clone())?;
        dns::cap_ttl(&mut reply, (left.as_secs() as u32).max(STALE_TTL));
        if left.is_zero() {
            entry.fresh_until = now + REFRESH_EVERY;
            return Some(Known::Stale(reply));
        }
        Some(Known::Fresh(reply))
    }
}

/// Yanıt bu soruya aitse ve kesin bir sonuç bildiriyorsa. Sunucunun kendi hatası
/// (SERVFAIL gibi) sonuç sayılmaz, başka sunucu denenir.
fn usable(query: &[u8], reply: Vec<u8>) -> Option<Vec<u8>> {
    const NXDOMAIN: u8 = 3;
    let reply = dns::match_reply(query, reply)?;
    matches!(dns::rcode(&reply), Some(dns::NOERROR | NXDOMAIN)).then_some(reply)
}

/// Sunucuları `first`ten başlayarak dener. Hata veren hemen, susan `NEXT_SERVER` sonra
/// sıradakine yol açar; geç kalanın yanıtı da kabul edilir.
fn first_answer(
    first: usize,
    ask: impl Fn(usize) -> Option<Vec<u8>> + Clone + Send + 'static,
    accept: impl Fn(Vec<u8>) -> Option<Vec<u8>>,
) -> Option<(usize, Vec<u8>)> {
    let (tx, answers) = channel();
    let mut waiting = 0;
    for i in 0..SERVERS.len() {
        let n = (first + i) % SERVERS.len();
        let (ask, tx) = (ask.clone(), tx.clone());
        std::thread::spawn(move || {
            let _ = tx.send((n, ask(n)));
        });
        waiting += 1;
        let last = i + 1 == SERVERS.len();
        let deadline = Instant::now() + if last { TIMEOUT } else { NEXT_SERVER };
        while waiting > 0 {
            let left = deadline.saturating_duration_since(Instant::now());
            let Ok((n, reply)) = answers.recv_timeout(left) else { break };
            waiting -= 1;
            if let Some(reply) = reply.and_then(&accept) {
                return Some((n, reply));
            }
        }
    }
    None
}

fn post(agent: &ureq::Agent, url: &str, body: &[u8]) -> Option<Vec<u8>> {
    let mut response = agent
        .post(url)
        .header("content-type", "application/dns-message")
        .header("accept", "application/dns-message")
        .send(body)
        .ok()?;
    response.body_mut().with_config().limit(65_535).read_to_vec().ok()
}

/// `ring` kuantum sonrası anahtar değişimini desteklemez. Alternatifi aws-lc,
/// derlemeyi ve programı çok büyütüyor; DNS sorguları ve kısa denemeler için
/// X25519 yeterli.
#[allow(deprecated)]
pub(crate) fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

impl Default for Doh {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(rcode: u8, ttl: u8) -> Vec<u8> {
        let mut r = dns::build_query(0, "discord.com", dns::A).unwrap();
        (r[2], r[3], r[7]) = (0x81, 0x80 | rcode, 1);
        r.extend_from_slice(&[0xc0, 12, 0, 1, 0, 1, 0, 0, 0, ttl, 0, 4, 162, 159, 128, 233]);
        r
    }

    #[test]
    fn a_slow_or_failing_server_does_not_hold_up_the_answer() {
        let race = |behave: fn(usize) -> Option<Vec<u8>>| {
            let started = Instant::now();
            (first_answer(0, behave, Some).map(|(n, _)| n), started.elapsed())
        };
        let (n, took) = race(|n| Some(vec![n as u8]));
        assert!(n == Some(0) && took < NEXT_SERVER, "ilk sunucu hızlıysa yalnızca o");
        let (n, took) = race(|n| (n != 0).then(Vec::new));
        assert!(n == Some(1) && took < NEXT_SERVER, "hata beklemeden geçilir: {took:?}");
        let (n, took) = race(|n| {
            std::thread::sleep(if n == 0 { TIMEOUT } else { Duration::ZERO });
            Some(vec![])
        });
        assert!(n == Some(1) && took >= NEXT_SERVER && took < NEXT_SERVER * 3, "{took:?}");
        // Geç kalan ilk sunucu, ötekiler başarısız olunca yine kazanır.
        let (n, took) = race(|n| {
            std::thread::sleep(if n == 0 { NEXT_SERVER * 2 } else { Duration::ZERO });
            (n == 0).then(Vec::new)
        });
        assert!(n == Some(0) && took < NEXT_SERVER * 4, "{took:?}");
        assert_eq!(race(|_| None).0, None);
    }

    #[test]
    fn a_server_error_is_not_an_answer() {
        let q = dns::build_query(7, "discord.com", dns::A).unwrap();
        assert!(usable(&q, reply(0, 60)).is_some() && usable(&q, reply(3, 60)).is_some());
        assert!(usable(&q, reply(2, 60)).is_none() && usable(&q, reply(5, 60)).is_none());
    }

    #[test]
    fn answers_are_remembered_and_refreshed_once() {
        let (doh, now) = (Doh::new(), Instant::now());
        let q = dns::build_query(7, "Discord.com", dns::A).unwrap();
        let after = |s| now + Duration::from_secs(s);
        let ttl = |k| match k {
            Some(Known::Fresh(r)) => ("taze", dns::min_ttl(&r), r[1]),
            Some(Known::Stale(r)) => ("eski", dns::min_ttl(&r), r[1]),
            None => ("yok", None, 0),
        };
        assert_eq!(ttl(doh.recall(&q, now)).0, "yok");
        doh.keep(&q, &reply(3, 200), now);
        assert_eq!(ttl(doh.recall(&q, now)).0, "yok", "olmayan ad hatırlanmaz");
        doh.keep(&q, &reply(0, 200), now);
        assert_eq!(ttl(doh.recall(&q, after(100))), ("taze", Some(100), 7));
        assert_eq!(ttl(doh.recall(&q, after(300))), ("eski", Some(30), 7));
        assert_eq!(ttl(doh.recall(&q, after(301))).0, "taze", "tazeleme sürerken yinelenmez");
        assert_eq!(ttl(doh.recall(&q, after(320))).0, "eski");
        assert_eq!(ttl(doh.recall(&q, after(25 * 3600))).0, "yok");
        let other = dns::build_query(7, "discord.com", dns::AAAA).unwrap();
        assert!(doh.recall(&other, now).is_none());
    }
}
