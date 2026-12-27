//! Bir siteye gerçekten ulaşılıp ulaşılmadığını ölçer: TCP bağlantısı ve
//! sertifikası doğrulanmış TLS el sıkışması. Sayfa indirilmez.
use rustls::pki_types::ServerName;
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, TcpStream};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Open(Duration),
    /// TCP kurulamadı: adres engelli, yanlış ya da sunucu kapalı.
    NoTcp,
    /// ClientHello'dan sonra bağlantı sıfırlandı.
    Reset,
    /// ClientHello'dan sonra yanıt gelmedi.
    Silent,
    /// Yanıt geldi ama güvenilir bir TLS oturumu değil.
    BadTls,
}

impl Outcome {
    pub fn is_open(self) -> bool {
        matches!(self, Self::Open(_))
    }
}

fn config() -> Arc<rustls::ClientConfig> {
    static CONFIG: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
            let config = rustls::ClientConfig::builder_with_provider(crate::doh::provider())
                .with_safe_default_protocol_versions()
                .expect("ring TLS 1.2 ve 1.3'ü destekler")
                .with_root_certificates(roots)
                .with_no_client_auth();
            Arc::new(config)
        })
        .clone()
}

pub fn handshake(ip: IpAddr, host: &str, timeout: Duration) -> Outcome {
    let started = Instant::now();
    let Ok(name) = ServerName::try_from(host.to_owned()) else { return Outcome::BadTls };
    let Ok(mut tcp) = TcpStream::connect_timeout(&(ip, 443).into(), timeout) else {
        return Outcome::NoTcp;
    };
    let _ = tcp.set_nodelay(true);
    let _ = tcp.set_read_timeout(Some(timeout));
    let Ok(mut tls) = rustls::ClientConnection::new(config(), name) else {
        return Outcome::BadTls;
    };
    while tls.is_handshaking() {
        if let Err(e) = tls.complete_io(&mut tcp) {
            return match e.kind() {
                ErrorKind::TimedOut | ErrorKind::WouldBlock => Outcome::Silent,
                ErrorKind::ConnectionReset
                | ErrorKind::ConnectionAborted
                | ErrorKind::UnexpectedEof => Outcome::Reset,
                _ => Outcome::BadTls,
            };
        }
        if started.elapsed() > timeout * 2 {
            return Outcome::Silent;
        }
    }
    let elapsed = started.elapsed();
    tls.send_close_notify();
    let _ = tls.write_tls(&mut tcp);
    let _ = tcp.flush();
    let _ = tcp.shutdown(std::net::Shutdown::Write);
    let _ = tcp.read(&mut [0; 1]);
    Outcome::Open(elapsed)
}

pub(crate) fn parallel<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    std::thread::scope(|s| {
        let jobs: Vec<_> = items.iter().map(|i| s.spawn(|| f(i))).collect();
        jobs.into_iter().filter_map(|j| j.join().ok()).collect()
    })
}
