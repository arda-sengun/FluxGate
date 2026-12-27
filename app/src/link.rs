//! Servisle konuşma. Arayüz yetkisizdir; servisi yalnızca başlatabilir.
use mydpi_ipc::{connect, Connection, Reply, Request, State, IDLE_ARG, PIPE, SERVICE};
use std::time::{Duration, Instant};
use windows_service::service::{Service, ServiceAccess};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};

const CONNECT_LIMIT: Duration = Duration::from_secs(2);
const START_LIMIT: Duration = Duration::from_secs(8);
const RETRY: Duration = Duration::from_secs(1);
const RETRY_NOT_INSTALLED: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Problem {
    /// İlk bağlantı kuruluyor.
    Connecting,
    NotInstalled,
    Unreachable,
}

fn service() -> Result<Service, Problem> {
    const ERROR_SERVICE_DOES_NOT_EXIST: i32 = 1060;
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
        .map_err(|_| Problem::Unreachable)?;
    let access = ServiceAccess::QUERY_STATUS | ServiceAccess::START;
    manager.open_service(SERVICE, access).map_err(|e| match e {
        windows_service::Error::Winapi(e)
            if e.raw_os_error() == Some(ERROR_SERVICE_DOES_NOT_EXIST) =>
        {
            Problem::NotInstalled
        }
        _ => Problem::Unreachable,
    })
}

/// Kanalın öbür ucunda gerçekten servis varsa bağlantıyı verir: aynı adı önceden
/// kapmış başka bir programla konuşulmaz.
fn connect_to(service: &Service) -> Option<Connection> {
    let connection = connect(PIPE, CONNECT_LIMIT).ok()?;
    let pid = service.query_status().ok()?.process_id?;
    (connection.server_pid().ok()? == pid).then_some(connection)
}

/// Servis kapalıysa beklemede başlatır.
fn open() -> Result<Connection, Problem> {
    let service = service()?;
    let started = Instant::now();
    loop {
        if let Some(c) = connect_to(&service) {
            return Ok(c);
        }
        if started.elapsed() > START_LIMIT {
            return Err(Problem::Unreachable);
        }
        // Zaten çalışıyorsa ya da kapanmaktaysa hata verir; birazdan yeniden bakılır.
        let _ = service.start(&[IDLE_ARG]);
        std::thread::sleep(Duration::from_millis(150));
    }
}

fn exchange(connection: &mut Connection, request: &Request) -> Option<Reply> {
    connection.write(request).ok()?;
    connection.read().ok()?
}

pub fn ask(request: &Request) -> Reply {
    let mut connection = open().map_err(|_| "servise ulaşılamıyor".to_owned())?;
    exchange(&mut connection, request).unwrap_or_else(|| Err("servis yanıt vermedi".into()))
}

/// Çıkarken: servis çalışmıyorsa kapatılacak bir şey de yoktur, başlatılmaz.
pub fn turn_off_if_running() {
    if let Some(mut c) = service().ok().and_then(|s| connect_to(&s)) {
        let _ = exchange(&mut c, &Request::Power { on: false });
    }
}

/// Her değişiklikte `news` çağrılır. Hiç dönmez.
pub fn follow(news: impl Fn(Result<State, Problem>)) {
    loop {
        let mut wait = RETRY;
        match open() {
            Ok(mut connection) => {
                let mut seen = 0;
                while let Some(Ok(state)) = exchange(&mut connection, &Request::Wait { seen }) {
                    if state.seq != seen {
                        seen = state.seq;
                        news(Ok(state));
                    }
                }
                // Servis kapandı ya da çöktü: hemen yeniden bağlan.
                wait = Duration::from_millis(100);
            }
            Err(problem) => {
                if problem == Problem::NotInstalled {
                    wait = RETRY_NOT_INSTALLED;
                }
                news(Err(problem));
            }
        }
        std::thread::sleep(wait);
    }
}
