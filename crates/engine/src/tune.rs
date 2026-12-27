//! Hattaki engelin türünü bulur ve çalışan yöntemi seçer. Sonuç yalnızca bu
//! bilgisayarda kalır.
use crate::doh::Doh;
use crate::probe::{handshake, parallel, Outcome};
use crate::scope::Scope;
use crate::{forged, Config, Cuts, Decoy, Engine, Strategy};
use mydpi_core::{dns, hosts::HostList};
use std::collections::BTreeSet;
use std::io;
use std::net::{IpAddr, ToSocketAddrs};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(4);
const CONTROLS: [&str; 3] = ["example.com", "www.wikipedia.org", "www.microsoft.com"];
const MAX_SITES: usize = 8;
const SCREEN_ROUNDS: usize = 2;
const CONFIRM_ROUNDS: usize = 4;
const FINALISTS: usize = 3;

/// Kalıcı adlarıyla bilinen yöntemler, basitten karmaşığa.
pub const METHODS: &[(&str, Strategy)] = &[
    ("kayit-basligi", Strategy::new(Cuts::At(5))),
    ("ad-ortasi", Strategy::new(Cuts::Name)),
    ("ilk-bayt", Strategy::new(Cuts::At(1))),
    ("ilk-bayt-ve-ad", Strategy::new(Cuts::AtAndName(1))),
    ("baslik-ve-ad", Strategy::new(Cuts::AtAndName(5))),
    ("ad-ortasi-ters", Strategy::new(Cuts::Name).reversed()),
    ("ilk-bayt-ters", Strategy::new(Cuts::At(1)).reversed()),
    ("ad-ortasi-bekle", Strategy::new(Cuts::Name).gap(50)),
    ("ilk-bayt-bekle", Strategy::new(Cuts::At(1)).gap(50)),
    ("yaniltma-eski-sira", Strategy::new(Cuts::AtAndName(5)).decoy(Decoy::OldSequence)),
    ("yaniltma-bozuk-toplam", Strategy::new(Cuts::AtAndName(5)).decoy(Decoy::BadChecksum)),
    // En sonda: sunucunun uzaklığına dayanır, ötekiler her sunucu için güvenlidir.
    (SHORT_LIFE, Strategy::new(Cuts::AtAndName(5)).decoy(Decoy::ShortLife)),
];
const SHORT_LIFE: &str = "yaniltma-kisa-omur";

pub fn method(name: &str) -> Option<Strategy> {
    METHODS.iter().find(|(n, _)| *n == name).map(|(_, s)| *s)
}

/// Sistemin DNS'inin bir siteye verdiği yanıt, DoH'unkine göre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Answer {
    Same,
    /// Başka bir adres. Büyük siteler sorana göre farklı adres verdiği için tek başına
    /// sahte demek değildir.
    Different,
    /// Bilinen bir sahte adres.
    Forged,
    /// 0.0.0.0, 127.0.0.1 ya da yerel ağdan bir adres.
    Local,
    /// Adres yok ya da yanıt gelmedi.
    Nothing,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Site {
    pub host: String,
    pub dns: Answer,
    /// Doğru adrese, hiçbir şey değiştirmeden bağlanınca.
    pub plain: Outcome,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Score {
    pub method: &'static str,
    pub open: usize,
    pub tried: usize,
    pub median: Option<Duration>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    /// Kontrol siteleri de açılmıyor; hiçbir ayar değiştirilmemeli.
    NoInternet,
    /// Doğru DNS ile listedeki siteler zaten açılıyor.
    NothingToSplit,
    Found(&'static str),
    /// Denenen hiçbir yöntem yeterli değil.
    NotFound,
}

#[derive(Debug, Clone)]
pub struct Tuning {
    pub verdict: Verdict,
    pub sites: Vec<Site>,
    pub scores: Vec<Score>,
}

struct Target {
    host: String,
    ip: IpAddr,
}

/// Çağrılırken motor kapalı olmalı. `progress(adım, toplam)` her ölçümden önce çağrılır;
/// `false` dönerse motor düzgünce kapatılıp `Interrupted` hatası verilir.
pub fn tune(
    windivert_dir: &Path,
    hosts: &HostList,
    progress: &dyn Fn(usize, usize) -> bool,
) -> io::Result<Tuning> {
    let doh = Doh::new();
    let look_up = |host: &str| -> Vec<IpAddr> {
        let query = dns::build_query(0, host, dns::A);
        let reply = query.and_then(|q| doh.resolve(&q)).unwrap_or_default();
        dns::addresses(&reply)
    };
    let controls = parallel(&CONTROLS, |host| {
        look_up(host).first().is_some_and(|ip| handshake(*ip, host, TIMEOUT).is_open())
    });
    let mut result = Tuning { verdict: Verdict::NoInternet, sites: vec![], scores: vec![] };
    if !controls.contains(&true) {
        return Ok(result);
    }

    let mut names: Vec<&str> = hosts.iter().collect();
    names.sort_unstable();
    names.truncate(MAX_SITES);
    let found = parallel(&names, |host| {
        let real = look_up(host);
        let ip = *real.first()?;
        let plain = handshake(ip, host, TIMEOUT);
        let system: BTreeSet<IpAddr> =
            (*host, 443).to_socket_addrs().map(|a| a.map(|s| s.ip()).collect()).unwrap_or_default();
        let dns = compare(&system, &real);
        let site = Site { host: (*host).to_owned(), dns, plain };
        Some((site, Target { host: (*host).to_owned(), ip }))
    });
    let mut targets = Vec::new();
    for (site, target) in found.into_iter().flatten() {
        // TCP bile kurulamayan sitede bölmenin etkisi ölçülemez.
        if matches!(site.plain, Outcome::Reset | Outcome::Silent | Outcome::BadTls) {
            targets.push(target);
        }
        result.sites.push(site);
    }
    if targets.is_empty() {
        let reachable = result.sites.iter().any(|s| s.plain.is_open());
        result.verdict = if reachable { Verdict::NothingToSplit } else { Verdict::NotFound };
        return Ok(result);
    }

    let engine = Engine::start(
        windivert_dir,
        Config {
            scope: Scope::Only(hosts.clone()),
            // Uzaklık filtresi de açılsın; asıl yöntemi `measure` seçer.
            strategy: method(SHORT_LIFE).expect("tablodan geldi"),
            untouched: vec![],
            dns: false,
            reject_quic: false,
            loopback_test: false,
        },
        Arc::new(|_| {}),
    )?;
    let total = METHODS.len() + FINALISTS;
    let go_on = |step| match progress(step, total) {
        true => Ok(()),
        false => Err(io::Error::from(io::ErrorKind::Interrupted)),
    };
    let mut screen = Vec::new();
    for (i, &(name, strategy)) in METHODS.iter().enumerate() {
        go_on(i)?;
        screen.push(measure(&engine, name, strategy, &targets, SCREEN_ROUNDS));
    }
    let mut finalists: Vec<Score> = screen.iter().filter(|s| s.open > 0).cloned().collect();
    // Kararlı sıralama: eşitlikte basit yöntem önde kalır.
    finalists.sort_by_key(|s| std::cmp::Reverse(s.open));
    finalists.truncate(FINALISTS);
    for (i, f) in finalists.iter_mut().enumerate() {
        go_on(METHODS.len() + i)?;
        let strategy = method(f.method).expect("tablodan geldi");
        *f = measure(&engine, f.method, strategy, &targets, CONFIRM_ROUNDS);
    }
    engine.stop();
    result.verdict = choose(&finalists).map_or(Verdict::NotFound, Verdict::Found);
    result.scores = screen;
    result.scores.extend(finalists);
    Ok(result)
}

fn measure(
    engine: &Engine,
    method: &'static str,
    strategy: Strategy,
    targets: &[Target],
    rounds: usize,
) -> Score {
    engine.set_strategy(strategy);
    let mut times = Vec::new();
    let mut tried = 0;
    // İlk turda hiçbir siteyi açamayan yöntem, zaman aşımlarıyla ikinci kez beklenmez.
    while tried == 0 || (tried < rounds * targets.len() && !times.is_empty()) {
        tried += targets.len();
        times.extend(
            parallel(targets, |t| handshake(t.ip, &t.host, TIMEOUT)).into_iter().filter_map(|o| {
                match o {
                    Outcome::Open(t) => Some(t),
                    _ => None,
                }
            }),
        );
    }
    times.sort_unstable();
    Score { method, open: times.len(), tried, median: times.get(times.len() / 2).copied() }
}

fn compare(system: &BTreeSet<IpAddr>, real: &[IpAddr]) -> Answer {
    match system {
        s if real.iter().any(|ip| s.contains(ip)) => Answer::Same,
        s if s.is_empty() => Answer::Nothing,
        s if s.iter().any(|ip| forged::KNOWN.contains(ip)) => Answer::Forged,
        s if s.iter().any(|ip| !forged::is_public(*ip)) => Answer::Local,
        _ => Answer::Different,
    }
}

impl Tuning {
    /// Hattın neden aşılamadığını uzaktan anlamak için günlüğe yazılacak satırlar.
    /// Site adı ve adres içermez.
    pub fn report(&self) -> Vec<String> {
        let dns = |a| self.sites.iter().filter(|s| s.dns == a).count();
        let plain = |f: fn(&Outcome) -> bool| self.sites.iter().filter(|s| f(&s.plain)).count();
        let mut lines = vec![
            format!(
                "hat: {} site, DNS doğru {}, farklı {}, sahte {}, yerel {}, yanıtsız {}",
                self.sites.len(),
                dns(Answer::Same),
                dns(Answer::Different),
                dns(Answer::Forged),
                dns(Answer::Local),
                dns(Answer::Nothing),
            ),
            format!(
                "hat: yöntemsiz açılan {}, bağlantı kurulamayan {}, sıfırlanan {}, susan {}, bozuk yanıt {}",
                plain(|o| o.is_open()),
                plain(|o| *o == Outcome::NoTcp),
                plain(|o| *o == Outcome::Reset),
                plain(|o| *o == Outcome::Silent),
                plain(|o| *o == Outcome::BadTls),
            ),
        ];
        lines.extend(self.scores.iter().map(|s| {
            let ms = s.median.map_or(String::new(), |m| format!(", {} ms", m.as_millis()));
            format!("yöntem {}: {}/{}{ms}", s.method, s.open, s.tried)
        }));
        lines
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Health {
    /// Engelli sitelerin çoğu açılıyor.
    Fine,
    /// İnternet var, ama engelli sitelerin çoğu bağlantı başlarken kesiliyor.
    Blocked,
    /// İnternet yok ya da karar verecek kadar site denenemedi.
    Unknown,
}

/// Motor açıkken engelli sitelerin gerçekten açılıp açılmadığına bakar.
pub fn check(hosts: &HostList) -> Health {
    let doh = Doh::new();
    let visit = |host: &&str| {
        let reply = dns::build_query(0, host, dns::A).and_then(|q| doh.resolve(&q));
        let ip = *dns::addresses(&reply.unwrap_or_default()).first()?;
        Some(handshake(ip, host, TIMEOUT))
    };
    let mut names: Vec<&str> = hosts.iter().collect();
    names.sort_unstable();
    names.truncate(MAX_SITES);
    // Önce kontrol siteleri: internet yokken sekiz siteye boşuna bağlanılmasın.
    let controls = parallel(&CONTROLS, visit);
    let working = controls.iter().filter(|o| o.is_some_and(Outcome::is_open)).count();
    if working * 2 <= CONTROLS.len() {
        return Health::Unknown;
    }
    judge(&parallel(&names, visit))
}

fn judge(sites: &[Option<Outcome>]) -> Health {
    let count = |f: fn(Outcome) -> bool| sites.iter().flatten().filter(|o| f(**o)).count();
    let open = count(Outcome::is_open);
    // Bağlantı hiç kurulamıyorsa engel adrestedir; yöntem değiştirmek çözmez.
    let cut = count(|o| matches!(o, Outcome::Reset | Outcome::Silent | Outcome::BadTls));
    match open + cut {
        0 => Health::Unknown,
        _ if cut > open => Health::Blocked,
        _ => Health::Fine,
    }
}

/// En yüksek başarı; başarı eşitse belirgin biçimde (%20) hızlı olan. En az %90 gerekir.
fn choose(finalists: &[Score]) -> Option<&'static str> {
    let mut best: Option<&Score> = None;
    for s in finalists.iter().filter(|s| s.open * 10 >= s.tried * 9) {
        let better = best.is_none_or(|b| {
            let (new, old) = (s.open * b.tried, b.open * s.tried);
            let faster = matches!((s.median, b.median), (Some(n), Some(o)) if n * 5 < o * 4);
            new > old || (new == old && faster)
        });
        if better {
            best = Some(s);
        }
    }
    best.map(|s| s.method)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn score(method: &'static str, open: usize, ms: u64) -> Score {
        Score { method, open, tried: 20, median: Some(Duration::from_millis(ms)) }
    }

    #[test]
    fn success_first_then_clear_speed_difference() {
        assert_eq!(choose(&[]), None);
        assert_eq!(choose(&[score("a", 17, 10)]), None, "%85 yetmez");
        assert_eq!(choose(&[score("a", 19, 10), score("b", 20, 900)]), Some("b"));
        assert_eq!(choose(&[score("a", 20, 200), score("b", 20, 190)]), Some("a"));
        assert_eq!(choose(&[score("a", 20, 200), score("b", 20, 100)]), Some("b"));
    }

    #[test]
    fn answers_are_told_apart() {
        let set = |l: &[&str]| l.iter().map(|a| a.parse().unwrap()).collect::<BTreeSet<IpAddr>>();
        let real = ["162.159.128.233".parse().unwrap()];
        for (system, expected) in [
            (&["162.159.128.233", "162.159.137.232"][..], Answer::Same),
            (&["162.159.137.232"], Answer::Different),
            (&["195.175.254.2"], Answer::Forged),
            (&["127.0.0.1"], Answer::Local),
            (&["0.0.0.0"], Answer::Local),
            (&[], Answer::Nothing),
        ] {
            assert_eq!(compare(&set(system), &real), expected, "{system:?}");
        }
    }

    #[test]
    fn report_names_no_site_and_no_address() {
        let site = |host: &str, dns, plain| Site { host: host.into(), dns, plain };
        let tuning = Tuning {
            verdict: Verdict::NotFound,
            sites: vec![
                site("discord.com", Answer::Forged, Outcome::Reset),
                site("discord.gg", Answer::Nothing, Outcome::Silent),
            ],
            scores: vec![
                score("kayit-basligi", 3, 40),
                Score { median: None, ..score("ad-ortasi", 0, 0) },
            ],
        };
        let lines = tuning.report();
        assert!(
            lines[0].contains("2 site")
                && lines[0].contains("sahte 1")
                && lines[0].contains("yanıtsız 1")
        );
        assert!(lines[1].contains("sıfırlanan 1, susan 1"));
        assert_eq!(lines[2..], ["yöntem kayit-basligi: 3/20, 40 ms", "yöntem ad-ortasi: 0/20"]);
        assert!(!lines.concat().contains("discord") && !lines.concat().contains('.'));
    }

    #[test]
    fn only_cut_connections_call_for_another_method() {
        let open = Some(Outcome::Open(Duration::ZERO));
        let (cut, unreachable) = (Some(Outcome::Reset), Some(Outcome::NoTcp));
        assert_eq!(judge(&[open, open, cut]), Health::Fine);
        assert_eq!(judge(&[open, cut, Some(Outcome::Silent)]), Health::Blocked);
        assert_eq!(judge(&[open, cut]), Health::Fine, "yarı yarıya: kararsızsa dokunma");
        assert_eq!(judge(&[unreachable, unreachable, None]), Health::Unknown);
    }

    #[test]
    fn method_names_are_unique() {
        let names: BTreeSet<_> = METHODS.iter().map(|m| m.0).collect();
        assert_eq!(names.len(), METHODS.len());
        assert!(method("yok").is_none());
    }
}
