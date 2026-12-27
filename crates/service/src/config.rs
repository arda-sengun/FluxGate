//! Ayarlar, normal kullanıcının yazamadığı kurulum klasöründe durur.
use mydpi_core::apps::{AppMatch, InvalidApp};
use mydpi_core::hosts::HostList;
use mydpi_engine::{scope::Scope, tune, Strategy};
use mydpi_ipc::{Config, Mode, RuleAction};
use std::path::{Path, PathBuf};

/// Bundan uzun liste kabul edilmez.
const MAX_ENTRIES: usize = 5000;
pub const FILE: &str = "config.json";
pub const NEW_FILE: &str = "config.yeni";
pub const WANTED: &str = "istenen";

/// Denetlenmiş, kullanıma hazır ayarlar.
pub struct Resolved {
    pub scope: Scope,
    pub strategy: Strategy,
    pub untouched: Vec<AppMatch>,
    pub closers: Vec<AppMatch>,
}

pub fn default() -> Config {
    Config {
        mode: Mode::default(),
        hosts: discord(),
        exceptions: vec![],
        method: tune::METHODS[0].0.to_owned(),
        rules: vec![],
        boot: true,
    }
}

/// Yöntem ararken de kullanılır: bu hatta engelli olduğu bilinen siteler.
pub fn discord() -> Vec<String> {
    let list = HostList::parse(include_str!("../../../lists/discord.txt"));
    let mut hosts: Vec<String> =
        list.expect("gömülü liste geçerli").iter().map(str::to_owned).collect();
    hosts.sort_unstable();
    hosts
}

/// `Ok(None)`: henüz kaydedilmiş ayar yok.
fn read(path: PathBuf) -> Result<Option<Config>, String> {
    match std::fs::read_to_string(path) {
        Ok(t) => serde_json::from_str(&t).map(Some).map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

pub fn load() -> Result<Config, String> {
    let config = read(dir()?.join(FILE))?.unwrap_or_else(default);
    resolve(&config).map(|_| config)
}

/// Önce yanına yazılır, sonra yerine geçirilir: yarıda kalan yazma ayarları bozmaz.
pub fn save(config: &Config) -> Result<(), String> {
    let dir = dir()?;
    let text = serde_json::to_string_pretty(config).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(NEW_FILE), text).map_err(|e| e.to_string())?;
    std::fs::rename(dir.join(NEW_FILE), dir.join(FILE)).map_err(|e| e.to_string())
}

pub fn resolve(config: &Config) -> Result<Resolved, String> {
    if [config.hosts.len(), config.exceptions.len(), config.rules.len()]
        .iter()
        .any(|n| *n > MAX_ENTRIES)
    {
        return Err("liste çok uzun".into());
    }
    let list = |names: &[String]| {
        HostList::parse(&names.join("\n")).map_err(|e| format!("geçersiz site: {}", e.0))
    };
    // Kullanılmayan liste de denetlenir: mod değişince sürpriz çıkmasın.
    let (hosts, exceptions) = (list(&config.hosts)?, list(&config.exceptions)?);
    let scope = match config.mode {
        Mode::TumSiteler => Scope::AllExcept(exceptions),
        Mode::YalnizcaListem => Scope::Only(hosts),
    };
    let strategy = tune::method(&config.method)
        .ok_or_else(|| format!("bilinmeyen yöntem: {}", config.method))?;
    let apps = |action| {
        let of_kind = config.rules.iter().filter(move |r| r.action == action);
        of_kind.map(|r| AppMatch::parse(&r.app)).collect::<Result<Vec<_>, _>>()
    };
    let invalid = |e: InvalidApp| format!("geçersiz uygulama: {}", e.0);
    let untouched = apps(RuleAction::Dokunma).map_err(invalid)?;
    let closers = apps(RuleAction::Kapat).map_err(invalid)?;
    Ok(Resolved { scope, strategy, untouched, closers })
}

/// `dir` klasöründeki kurulumda "Windows ile başlat" açık mı; ayar yoksa açıktır.
pub fn starts_with_windows(dir: &Path) -> bool {
    !matches!(read(dir.join(FILE)), Ok(Some(Config { boot: false, .. })))
}

/// Kullanıcının son isteği. Bilgisayar yeniden açılınca ya da servis çökünce motor
/// aynı durumda açılır: açık bırakıldıysa açık, kapatıldıysa kapalı.
pub fn remember_wanted(on: bool) {
    let text = if on { "acik" } else { "kapali" };
    let written =
        dir().and_then(|d| std::fs::write(d.join(WANTED), text).map_err(|e| e.to_string()));
    if let Err(e) = written {
        crate::log::write(&format!("istenen durum yazılamadı: {e}"));
    }
}

pub fn last_wanted() -> Option<bool> {
    let text = std::fs::read_to_string(dir().ok()?.join(WANTED)).ok()?;
    Some(text == "acik")
}

/// Çalışan programın klasörü.
pub fn dir() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    exe.parent().map(PathBuf::from).ok_or_else(|| "program klasörü bulunamadı".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_valid_and_round_trips() {
        let c = default();
        assert!(resolve(&c).is_ok());
        let text = serde_json::to_string(&c).unwrap();
        assert_eq!(serde_json::from_str::<Config>(&text).unwrap(), c);
        assert!(serde_json::from_str::<Config>(r#"{"hosts":[],"method":"x","y":1}"#).is_err());
        assert!(serde_json::from_str::<Config>(r#"{"hosts":[],"method":"x"}"#).unwrap().boot);
    }

    #[test]
    fn mode_selects_the_list() {
        let mut c = Config { exceptions: vec!["banka.com".into()], ..default() };
        let includes = |c: &Config, h: &str| resolve(c).unwrap().scope.includes(h);
        assert!(includes(&c, "roblox.com") && !includes(&c, "www.banka.com"));
        c.mode = Mode::YalnizcaListem;
        assert!(includes(&c, "discord.com") && !includes(&c, "roblox.com"));
        c.exceptions = vec!["com".into()];
        assert!(resolve(&c).is_err());
    }

    #[test]
    fn rules_are_split_by_action() {
        let text = r#"{"hosts":["discord.com"],"method":"ad-ortasi","rules":[
            {"app":"a.exe","action":"dokunma"},{"app":"b.exe","action":"kapat"}]}"#;
        let r = resolve(&serde_json::from_str(text).unwrap()).unwrap();
        assert_eq!(r.untouched, [AppMatch::parse("a.exe").unwrap()]);
        assert_eq!(r.closers, [AppMatch::parse("b.exe").unwrap()]);
        let bad = text.replace("b.exe", "b.txt");
        assert!(resolve(&serde_json::from_str(&bad).unwrap()).is_err());
    }

    #[test]
    fn unknown_method_and_bad_host_are_errors() {
        let mut c = Config { method: "yok".into(), ..default() };
        assert!(resolve(&c).is_err());
        c = Config { hosts: vec!["com".into()], ..default() };
        assert!(resolve(&c).is_err());
    }
}
