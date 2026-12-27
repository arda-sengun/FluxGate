//! WinDivert sürücü servisinin durumu ve kaldırılması.
use crate::ffi::{other_users, Library};
use crate::wfp::windivert_filters;
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};
use windows_sys::core::w;
use windows_sys::Win32::Foundation::{
    ERROR_SERVICE_DOES_NOT_EXIST, ERROR_SERVICE_MARKED_FOR_DELETE, ERROR_SERVICE_NOT_ACTIVE,
};
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, ControlService, DeleteService, OpenSCManagerW, OpenServiceW,
    QueryServiceStatus, SC_HANDLE, SC_MANAGER_CONNECT, SERVICE_CONTROL_STOP, SERVICE_QUERY_STATUS,
    SERVICE_STATUS, SERVICE_STOP, SERVICE_STOPPED,
};

const DELETE: u32 = 0x0001_0000;
const FILTERS_LIMIT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriverState {
    Absent,
    Stopped,
    Loaded,
    /// Başka bir program kullanıyor, bu yüzden dokunulmadı.
    InUse,
}

struct Service(SC_HANDLE);

impl Drop for Service {
    fn drop(&mut self) {
        // SAFETY: tutamaç yalnızca burada kapatılır.
        unsafe { CloseServiceHandle(self.0) };
    }
}

fn checked(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn is(err: &io::Error, code: u32) -> bool {
    err.raw_os_error() == Some(code as i32)
}

fn open(access: u32) -> io::Result<Option<Service>> {
    // SAFETY: adlar sıfırla biten sabitler; dönen tutamaçlar denetleniyor.
    unsafe {
        let scm = OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT);
        if scm.is_null() {
            return Err(io::Error::last_os_error());
        }
        let scm = Service(scm);
        let svc = OpenServiceW(scm.0, w!("WinDivert"), access);
        if !svc.is_null() {
            return Ok(Some(Service(svc)));
        }
        let err = io::Error::last_os_error();
        if is(&err, ERROR_SERVICE_DOES_NOT_EXIST) {
            Ok(None)
        } else {
            Err(err)
        }
    }
}

fn state(svc: &Service) -> io::Result<DriverState> {
    // SAFETY: SERVICE_STATUS düz veridir, sıfırlanmış hali geçerlidir.
    let mut status: SERVICE_STATUS = unsafe { std::mem::zeroed() };
    checked(unsafe { QueryServiceStatus(svc.0, &mut status) })?;
    Ok(if status.dwCurrentState == SERVICE_STOPPED {
        DriverState::Stopped
    } else {
        DriverState::Loaded
    })
}

pub fn driver_state() -> io::Result<DriverState> {
    match open(SERVICE_QUERY_STATUS)? {
        Some(svc) => state(&svc),
        None => Ok(DriverState::Absent),
    }
}

/// Sürücüyü durdurup kaydını siler ve gerçekten kalkmasını bekler. Çağırmadan
/// önce bizim bütün WinDivert tutamaçlarımız kapatılmış olmalı. Sürücüyü başka
/// bir program kullanıyorsa onun bağlantısını bozmamak için bırakır.
pub fn remove_driver(windivert_dir: &Path, timeout: Duration) -> io::Result<DriverState> {
    let deadline = Instant::now() + timeout;
    if driver_state()? == DriverState::Loaded {
        let users = other_users(Library::load(windivert_dir)?);
        // Sorgu hatası "kullanan yok" demektir: sürücü bu arada kapanmış olabilir.
        if users.is_ok_and(|u| !u.is_empty()) {
            return Ok(DriverState::InUse);
        }
        wait_for_filters(FILTERS_LIMIT.min(timeout));
    }
    // Motor tam açılırken öldürüldüyse sürücü hâlâ yükleniyor olabilir; Windows o
    // sırada durdurmayı reddeder. Bu yüzden süre dolana kadar yeniden denenir.
    loop {
        let attempt = stop_and_delete();
        let now = driver_state()?;
        if now == DriverState::Absent {
            return Ok(now);
        }
        if Instant::now() >= deadline {
            return attempt.map(|()| now);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Zorla ölen bir sürecin filtrelerini Windows kendisi ve biraz sonra kaldırır.
/// Onlar dururken sürücüyü sökmemek için bekler.
fn wait_for_filters(limit: Duration) {
    let started = Instant::now();
    while windivert_filters().is_ok_and(|n| n > 0) && started.elapsed() < limit {
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn stop_and_delete() -> io::Result<()> {
    let Some(svc) = open(SERVICE_QUERY_STATUS | SERVICE_STOP | DELETE)? else { return Ok(()) };
    // SAFETY: SERVICE_STATUS düz veridir; tutamacın gerekli hakları var.
    let mut status: SERVICE_STATUS = unsafe { std::mem::zeroed() };
    let stopped = checked(unsafe { ControlService(svc.0, SERVICE_CONTROL_STOP, &mut status) });
    let deleted = checked(unsafe { DeleteService(svc.0) });
    stopped.or_else(|e| if is(&e, ERROR_SERVICE_NOT_ACTIVE) { Ok(()) } else { Err(e) })?;
    deleted.or_else(|e| if is(&e, ERROR_SERVICE_MARKED_FOR_DELETE) { Ok(()) } else { Err(e) })
}

/// Sürücünün aygıtı çekirdekte duruyor mu? Servis kaydından bağımsız, kesin denetim.
pub fn device_exists() -> bool {
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};
    match std::fs::File::open(r"\\.\WinDivert") {
        Ok(_) => true,
        Err(e) => !is(&e, ERROR_FILE_NOT_FOUND) && !is(&e, ERROR_PATH_NOT_FOUND),
    }
}
