//! Kurma, durdurma ve kaldırma. Kurulum programı da (`kurulum/`) bunları çağırır.
use crate::{config, NAME};
use mydpi_divert::{image_path, remove_driver, running, terminate, DriverState};
use std::error::Error;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows_service::service::{
    Service, ServiceAccess, ServiceAction, ServiceActionType, ServiceDependency,
    ServiceErrorControl, ServiceFailureActions, ServiceFailureResetPeriod, ServiceInfo,
    ServiceStartType, ServiceState, ServiceType,
};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const EXE: &str = "mydpi-service.exe";
/// Normal yetkiyle çalışan arayüz.
const APP: &str = "mydpi-app.exe";
const WINDIVERT: [&str; 2] = ["WinDivert.dll", "WinDivert64.sys"];

fn target() -> Result<PathBuf> {
    let root = std::env::var_os("ProgramFiles").ok_or("ProgramFiles bulunamadı")?;
    Ok(PathBuf::from(root).join(NAME))
}

/// Programın yanındaki dosya. Kaynak ağacından çalışırken (`target/<profil>`) depodaki.
fn windivert_file(name: &str) -> Result<PathBuf> {
    let dir = config::dir()?;
    let target = dir.parent().filter(|p| p.file_name().is_some_and(|n| n == "target"));
    let in_tree = target.and_then(Path::parent).map(|r| r.join("vendor/windivert").join(name));
    let mut places = [Some(dir.join(name)), in_tree].into_iter().flatten();
    places.find(|p| p.exists()).ok_or_else(|| format!("{name} yok").into())
}

fn service_info(dir: &Path, with_windows: bool) -> ServiceInfo {
    ServiceInfo {
        name: OsString::from(NAME),
        display_name: OsString::from("FluxGate"),
        service_type: ServiceType::OWN_PROCESS,
        start_type: if with_windows {
            ServiceStartType::AutoStart
        } else {
            ServiceStartType::OnDemand
        },
        error_control: ServiceErrorControl::Normal,
        executable_path: dir.join(EXE),
        launch_arguments: vec![OsString::from("service")],
        // WinDivert, Windows'un filtre motoru (BFE) olmadan açılamaz.
        dependencies: vec![ServiceDependency::Service(OsString::from("BFE"))],
        account_name: None,
        account_password: None,
    }
}

/// Çalışan servisin kendi başlangıç türünü değiştirir.
pub fn start_with_windows(on: bool) -> Result<()> {
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?;
    let service = manager.open_service(NAME, ServiceAccess::CHANGE_CONFIG)?;
    Ok(service.change_config(&service_info(&config::dir()?, on))?)
}

/// Dosyaları yerine koyar, servisi kaydeder; başlatmaz. Eski sürümün üstüne de kurulur,
/// ayarlar kalır.
pub fn install() -> Result<()> {
    let dir = target()?;
    // Kurulum programı dosyaları zaten yerine koymuştur.
    if !config::dir()?.as_os_str().eq_ignore_ascii_case(&dir) {
        halt(&dir)?;
        std::fs::create_dir_all(&dir)?;
        std::fs::copy(std::env::current_exe()?, dir.join(EXE))?;
        for name in WINDIVERT {
            std::fs::copy(windivert_file(name)?, dir.join(name))?;
        }
        let app = config::dir()?.join(APP);
        if app.exists() {
            std::fs::copy(app, dir.join(APP))?;
        }
    }
    let access = ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE;
    let manager = ServiceManager::local_computer(None::<&str>, access)?;
    let info = service_info(&dir, config::starts_with_windows(&dir));
    let access = ServiceAccess::CHANGE_CONFIG | ServiceAccess::START | ServiceAccess::WRITE_DAC;
    let service = match manager.open_service(NAME, access) {
        Ok(service) => {
            service.change_config(&info)?;
            service
        }
        Err(_) => manager.create_service(&info, access)?,
    };
    mydpi_ipc::let_users_start(&service)?;
    let restart =
        ServiceAction { action_type: ServiceActionType::Restart, delay: Duration::from_secs(1) };
    service.update_failure_actions(ServiceFailureActions {
        reset_period: ServiceFailureResetPeriod::After(Duration::from_secs(3600)),
        reboot_msg: None,
        command: None,
        actions: Some(vec![restart; 3]),
    })?;
    Ok(())
}

/// Güncellemeden önce: arayüzü, servisi ve sürücüyü kapatır, hiçbir şeyi silmez.
pub fn stop() -> Result<()> {
    halt(&target()?).map(drop)
}

/// Kurulu olan her şeyi durdurur, sürücüyü kaldırır. Servis varsa açık tutamacı döner.
fn halt(dir: &Path) -> Result<Option<Service>> {
    // Önce arayüz: servis kapanırken onu yeniden başlatmaya çalışmasın.
    close_app(&dir.join(APP));
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?;
    let access = ServiceAccess::QUERY_STATUS | ServiceAccess::STOP | ServiceAccess::DELETE;
    let service = manager.open_service(NAME, access).ok();
    if let Some(service) = &service {
        if service.query_status()?.current_state != ServiceState::Stopped {
            let _ = service.stop();
        }
        let deadline = Instant::now() + Duration::from_secs(15);
        while service.query_status()?.current_state != ServiceState::Stopped {
            if Instant::now() > deadline {
                return Err("servis durmadı".into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    let dll = windivert_file(WINDIVERT[0])?;
    let dll_dir = dll.parent().ok_or("WinDivert klasörü yok")?;
    match remove_driver(dll_dir, Duration::from_secs(5))? {
        DriverState::Absent => {}
        DriverState::InUse => {
            eprintln!("WinDivert'i başka bir program kullanıyor, sürücü bırakıldı.")
        }
        _ => return Err("sürücü kaldırılamadı".into()),
    }
    Ok(service)
}

pub fn uninstall() -> Result<()> {
    let dir = target()?;
    if let Some(service) = halt(&dir)? {
        service.delete()?;
    }
    // Yalnızca kendi koyduğumuz dosyalar; klasörde yabancı dosya varsa klasör kalır.
    let settings = [config::FILE, config::NEW_FILE, config::WANTED, "service.log"];
    for name in [EXE, APP].into_iter().chain(WINDIVERT).chain(settings) {
        remove_file(&dir.join(name))?;
    }
    let _ = std::fs::remove_dir(&dir);
    Ok(())
}

fn close_app(path: &Path) {
    for (pid, name) in running().unwrap_or_default() {
        if name.eq_ignore_ascii_case(APP) && image_path(pid).is_some_and(|p| p == path) {
            let _ = terminate(pid, Duration::from_secs(3));
        }
    }
}

/// Windows, kaldırılan sürücünün ve kapanan servisin dosyasını kısa süre kilitli tutabilir.
fn remove_file(path: &Path) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match std::fs::remove_file(path) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) if Instant::now() > deadline => {
                return Err(format!("{} silinemedi: {e}", path.display()).into());
            }
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}
