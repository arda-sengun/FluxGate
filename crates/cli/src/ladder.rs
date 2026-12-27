//! Yöntemleri basitten karmaşığa, ayrı ayrı ölçer.
use crate::probe::{self, Probe};
use crate::selftest::{start_full, summary, windivert_dir, BLOCKED};
use mydpi_divert::remove_driver;
use mydpi_engine::{Cuts, Engine, Strategy};
use std::fmt::Write as _;
use std::io;
use std::time::Duration;

const fn s(cuts: Cuts) -> Strategy {
    Strategy::new(cuts)
}

const VARIANTS: &[(&str, Strategy)] = &[
    ("0  hiçbiri", Strategy::NONE),
    ("1  ad ortası", s(Cuts::Name)),
    ("2a ilk bayttan sonra", s(Cuts::At(1))),
    ("2b kayıt başlığından sonra", s(Cuts::At(5))),
    ("2c ilk bayt + ad ortası", s(Cuts::AtAndName(1))),
    ("2d her 16 bayt", s(Cuts::Every(16))),
    ("3a ad ortası, ters", s(Cuts::Name).reversed()),
    ("3b ilk bayt, ters", s(Cuts::At(1)).reversed()),
    ("3c ilk bayt + ad ortası, ters", s(Cuts::AtAndName(1)).reversed()),
    ("3d her 16 bayt, ters", s(Cuts::Every(16)).reversed()),
    ("4a ad ortası, 50 ms", s(Cuts::Name).gap(50)),
    ("4b ilk bayt, 50 ms", s(Cuts::At(1)).gap(50)),
    ("4c ad ortası, 300 ms", s(Cuts::Name).gap(300)),
    ("4d ad ortası, ters, 50 ms", s(Cuts::Name).reversed().gap(50)),
    ("4e ilk bayt, ters, 50 ms", s(Cuts::At(1)).reversed().gap(50)),
];

fn tries(engine: &Engine, strategy: Strategy, rounds: usize) -> Vec<Probe> {
    engine.set_strategy(strategy);
    (0..rounds).flat_map(|_| probe::parallel(&BLOCKED, |u| probe::get(u, &["-m", "6"]))).collect()
}

pub fn run() -> io::Result<(String, bool)> {
    let mut r = String::new();
    let (engine, _log) = start_full(Strategy::NONE)?;
    let mut good = Vec::new();
    let _ = writeln!(r, "== Eleme: {} site x 2", BLOCKED.len());
    for &(name, strategy) in VARIANTS {
        let got = tries(&engine, strategy, 2);
        let _ = writeln!(r, "{name}: {}", summary(&got));
        if got.iter().filter(|p| p.ok()).count() * 3 >= got.len() * 2 {
            good.push((name, strategy, Vec::new()));
        }
    }
    let _ = writeln!(
        r,
        "== Doğrulama: elemeyi geçenler ve kontrol, sırayla {} site x 7",
        BLOCKED.len()
    );
    good.truncate(4);
    good.insert(0, ("0  hiçbiri", Strategy::NONE, Vec::new()));
    if good.len() > 1 {
        for _ in 0..7 {
            for (_, strategy, got) in &mut good {
                got.extend(tries(&engine, *strategy, 1));
            }
        }
        for (name, _, got) in &good {
            let _ = writeln!(r, "{name}: {}", summary(got));
        }
    }
    engine.stop();
    let _ = writeln!(r, "sürücü: {:?}", remove_driver(&windivert_dir(), Duration::from_secs(5))?);
    Ok((r, good.len() > 1))
}
