//! Yönetici yetkisiyle çalışan tek parça.
//!
//! `service`: Windows servis yöneticisinin başlattığı gözetmen.
//! `engine`:  gözetmenin başlattığı, paketleri işleyen alt süreç.
//! `tune`:    çalışan yöntemi arayan, işi bitince kapanan alt süreç.
#![forbid(unsafe_code)]

mod checkup;
mod config;
mod control;
mod engine_process;
mod install;
mod journal;
mod log;
mod supervisor;
mod winservice;

pub use mydpi_ipc::SERVICE as NAME;

fn main() {
    let result = match std::env::args().nth(1).as_deref() {
        Some("engine") => engine_process::run().map_err(Into::into),
        Some("tune") => engine_process::tune().map_err(Into::into),
        Some("service") => winservice::dispatch(),
        Some("install") => install::install(),
        Some("stop") => install::stop(),
        Some("uninstall") => install::uninstall(),
        _ => Err("kullanım: mydpi-service install|stop|uninstall".into()),
    };
    if let Err(e) = result {
        eprintln!("HATA: {e}");
        // 1 değil: motoru dışarıdan kapatanlar çoğunlukla 1 kullanır (`supervisor::crashed`).
        std::process::exit(2);
    }
}
