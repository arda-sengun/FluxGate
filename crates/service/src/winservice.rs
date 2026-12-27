use crate::control::{listen, Control};
use crate::{config, log, NAME};
use mydpi_ipc::IDLE_ARG;
use std::ffi::OsString;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use windows_service::service::{
    ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus,
    ServiceType, SessionChangeReason,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::{define_windows_service, service_dispatcher};

define_windows_service!(ffi_main, service_main);

pub fn dispatch() -> Result<(), Box<dyn std::error::Error>> {
    Ok(service_dispatcher::start(NAME, ffi_main)?)
}

fn service_main(args: Vec<OsString>) {
    if let Err(e) = serve(args.iter().any(|a| a == IDLE_ARG)) {
        log::write(&format!("servis hatası: {e}"));
    }
}

fn status(state: ServiceState, exit: u32) -> ServiceStatus {
    let running = state == ServiceState::Running;
    ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: state,
        controls_accepted: if running {
            ServiceControlAccept::STOP
                | ServiceControlAccept::SHUTDOWN
                | ServiceControlAccept::SESSION_CHANGE
        } else {
            ServiceControlAccept::empty()
        },
        exit_code: ServiceExitCode::Win32(exit),
        checkpoint: 0,
        wait_hint: if running { Duration::ZERO } else { Duration::from_secs(10) },
        process_id: None,
    }
}

/// `idle`: arayüz başlattı; motor daha önce hiç açılmadıysa onun isteğini beklesin.
fn serve(idle: bool) -> windows_service::Result<()> {
    const ERROR_INVALID_DATA: u32 = 13;
    let control: Arc<OnceLock<Arc<Control>>> = Arc::default();
    let for_handler = Arc::clone(&control);
    let handler = move |control| match control {
        ServiceControl::Stop | ServiceControl::Shutdown => {
            if let Some(c) = for_handler.get() {
                c.quit();
            }
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::SessionChange(change) => {
            if change.reason == SessionChangeReason::SessionLogoff {
                if let Some(c) = for_handler.get() {
                    c.signed_out();
                }
            }
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    };
    let handle = service_control_handler::register(NAME, handler)?;
    let config = match config::load() {
        Ok(c) => c,
        Err(e) => {
            log::write(&format!("ayarlar okunamadı: {e}"));
            return handle.set_service_status(status(ServiceState::Stopped, ERROR_INVALID_DATA));
        }
    };
    handle.set_service_status(status(ServiceState::Running, 0))?;
    let on = config::last_wanted().unwrap_or(!idle);
    config::remember_wanted(on);
    let control = control.get_or_init(|| Arc::new(Control::new(config, on)));
    listen(Arc::clone(control));
    control.run();
    log::write("servis durdu");
    handle.set_service_status(status(ServiceState::Stopped, 0))
}
