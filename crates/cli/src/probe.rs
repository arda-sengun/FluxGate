//! Windows ile gelen curl.exe üzerinden bağlantı denemeleri.
use std::fmt;
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, Default)]
pub struct Probe {
    pub exit: i32,
    pub http: u16,
    pub tcp_ms: f64,
    pub tls_ms: f64,
    pub bytes: u64,
    pub total_ms: f64,
    pub local_port: u16,
    pub dns_ms: f64,
}

impl Probe {
    /// TLS el sıkışması bitti ve sunucudan bir HTTP yanıtı geldi.
    pub fn ok(&self) -> bool {
        self.exit == 0 && self.http != 0
    }
}

impl fmt::Display for Probe {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} http={} curl={} tcp={:.0}ms tls={:.0}ms toplam={:.0}ms bayt={}",
            if self.ok() { "açıldı" } else { "AÇILMADI" },
            self.http,
            self.exit,
            self.tcp_ms,
            self.tls_ms,
            self.total_ms,
            self.bytes
        )
    }
}

pub fn get(url: &str, extra: &[&str]) -> Probe {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    get_with(format!("{root}\\System32\\curl.exe").as_ref(), url, extra)
}

/// `curl`: Windows'un curl.exe'si ya da onun başka adlı bir kopyası.
pub fn get_with(curl: &Path, url: &str, extra: &[&str]) -> Probe {
    let out = Command::new(curl)
        .args(["-s", "-o", "NUL", "--connect-timeout", "8", "-m", "40", "-w"])
        .arg("%{http_code} %{time_connect} %{time_appconnect} %{size_download} %{time_total} %{local_port} %{time_namelookup}")
        .args(extra)
        .arg(url)
        .output();
    let Ok(out) = out else { return Probe { exit: -1, ..Probe::default() } };
    let text = String::from_utf8_lossy(&out.stdout);
    let mut fields = text.split_whitespace();
    let mut next = || fields.next().and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
    Probe {
        exit: out.status.code().unwrap_or(-1),
        http: next() as u16,
        tcp_ms: next() * 1000.0,
        tls_ms: next() * 1000.0,
        bytes: next() as u64,
        total_ms: next() * 1000.0,
        local_port: next() as u16,
        dns_ms: next() * 1000.0,
    }
}

pub fn parallel<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    std::thread::scope(|s| {
        let jobs: Vec<_> = items.iter().map(|i| s.spawn(|| f(i))).collect();
        jobs.into_iter().map(|j| j.join().expect("deneme iş parçacığı")).collect()
    })
}
