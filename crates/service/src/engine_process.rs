//! Paketleri işleyen alt süreç. Gözetmenle satır satır konuşur:
//! ilk satır ayarlar, sonra `yokla` ve `dur`. Gözetmen nasıl ölürse ölsün girdi
//! kapanır; motor o zaman da filtrelerini düzgünce kaldırıp çıkar.
use crate::{checkup::Checkup, config, journal::Journal, log};
use mydpi_core::hosts::HostList;
use mydpi_engine::tune::{self, Verdict};
use mydpi_engine::Engine;
use mydpi_ipc::Config;
use std::io::{self, BufRead, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub const READY: &str = "hazir";
pub const HEALTHY: &str = "iyi";
/// Motor sağlam, ama engelli siteler bu yöntemle açılmıyor.
pub const BLOCKED: &str = "engelli";
/// Sürücüyü başka bir program kapattı ya da açtırmadı.
pub const LOST: &str = "surucu-yok";
pub const PING: &str = "yokla";
pub const STOP: &str = "dur";
/// Yöntem aramanın satırları: `adim 3 12`, sonunda aşağıdakilerden biri.
pub const STEP: &str = "adim";
pub const FOUND: &str = "bulundu";
pub const NOTHING: &str = "gereksiz";
pub const OFFLINE: &str = "internetsiz";
pub const NOT_FOUND: &str = "bulunamadi";
/// Bir paket bundan uzun süre elde kalırsa motor takılmış sayılır.
const STUCK_AFTER: Duration = Duration::from_millis(1500);
const EXIT_LIMIT: Duration = Duration::from_millis(700);

fn say(line: &str) -> io::Result<()> {
    let mut out = io::stdout().lock();
    writeln!(out, "{line}")?;
    out.flush()
}

pub fn run() -> io::Result<()> {
    let mut lines = io::stdin().lock().lines();
    let first = lines.next().ok_or(io::ErrorKind::UnexpectedEof)??;
    let config: Config = serde_json::from_str(&first)?;
    let resolved = config::resolve(&config).map_err(io::Error::other)?;
    let dir = config::dir().map_err(io::Error::other)?;
    let mut checkup = Checkup::new(tuning_hosts(&config, |h| resolved.scope.includes(h))?);
    let settings = mydpi_engine::Config {
        scope: resolved.scope,
        strategy: resolved.strategy,
        untouched: resolved.untouched,
        dns: true,
        reject_quic: true,
        loopback_test: false,
    };
    // Gözetmen günlüğe yazabilsin.
    let mut journal = Journal::new();
    let engine = Engine::start(&dir, settings, journal.observer()).inspect_err(|e| {
        let taken = e.kind() == mydpi_divert::DRIVER_TAKEN;
        let _ = say(&if taken { LOST.to_owned() } else { format!("hata: {e}") });
    })?;
    say(READY)?;
    for line in lines {
        journal.look(&engine);
        match line?.as_str() {
            PING if engine.lost_driver() => say(LOST)?,
            PING if engine.is_healthy(STUCK_AFTER) => {
                say(if checkup.look(journal.is_online()) { BLOCKED } else { HEALTHY })?;
            }
            PING => say("takildi")?,
            _ => break,
        }
    }
    // Takılan bir iş parçacığı kapanışı engellerse süreç yine de bitsin.
    std::thread::spawn(|| {
        std::thread::sleep(EXIT_LIMIT);
        std::process::exit(1);
    });
    engine.stop();
    journal.finish();
    Ok(())
}

/// Yöntemin üzerinde denendiği siteler.
fn tuning_hosts(config: &Config, include: impl Fn(&str) -> bool) -> io::Result<HostList> {
    let mut names = config::discord();
    names.extend(config.hosts.iter().cloned());
    names.retain(|h| include(h));
    HostList::parse(&names.join("\n")).map_err(|e| io::Error::other(e.0))
}

/// İlk satırda ayarları alır. Girdiden başka bir satır gelirse ya da girdi kapanırsa
/// ilk fırsatta bırakır.
pub fn tune() -> io::Result<()> {
    let mut first = String::new();
    io::stdin().read_line(&mut first)?;
    let config: Config = serde_json::from_str(&first)?;
    let cancelled = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&cancelled);
    std::thread::spawn(move || {
        let _ = io::stdin().read_line(&mut String::new());
        flag.store(true, Ordering::Relaxed);
    });
    let hosts = tuning_hosts(&config, |_| true)?;
    let dir = config::dir().map_err(io::Error::other)?;
    let result = tune::tune(&dir, &hosts, &|step, total| {
        say(&format!("{STEP} {step} {total}")).is_ok() && !cancelled.load(Ordering::Relaxed)
    });
    if let Ok(tuning) = &result {
        tuning.report().iter().for_each(|line| log::write(line));
    }
    match result {
        Ok(tuning) => match tuning.verdict {
            Verdict::Found(method) => say(&format!("{FOUND} {method}")),
            Verdict::NothingToSplit => say(NOTHING),
            Verdict::NoInternet => say(OFFLINE),
            Verdict::NotFound => say(NOT_FOUND),
        },
        Err(e) => say(&format!("hata: {e}")),
    }
}
