//! Kullanıcının görünüm tercihleri. Motorun ayarları burada değil, serviste durur.
use serde::{Deserialize, Serialize};
use std::io;
use std::path::Path;
use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE};
use winreg::RegKey;

/// Oturum açılınca bu seçenekle başlar: pencere açmadan yalnızca saatin yanındaki
/// simgeyi gösterir. Motoru servis kendisi başlatır, arayüz gerekmez.
pub const AT_LOGON: &str = "--acilista";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_NAME: &str = "MyDpi";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Prefs {
    pub theme: Theme,
    pub lang: Lang,
    /// Saatin yanında simge göster, oturum açılınca da. Kapalıysa pencere kapanınca arayüzden geriye süreç
    /// kalmaz; motor her iki durumda da çalışmayı sürdürür.
    pub tray: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    System,
    Tr,
    En,
}

impl Default for Prefs {
    fn default() -> Self {
        Self { theme: Theme::System, lang: Lang::System, tray: false }
    }
}

impl Prefs {
    /// Okunamayan dosya yerine varsayılanlar: görünüm için uygulama açılmamazlık etmesin.
    pub fn load(path: &Path) -> Self {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        serde_json::from_str(&text).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, serde_json::to_string(self)?)
    }

    pub fn is_turkish(&self) -> bool {
        match self.lang {
            Lang::Tr => true,
            Lang::En => false,
            Lang::System => RegKey::predef(HKEY_CURRENT_USER)
                .open_subkey(r"Control Panel\International")
                .and_then(|k| k.get_value::<String, _>("LocaleName"))
                .is_ok_and(|name| name.starts_with("tr")),
        }
    }
}

pub fn show_at_logon(on: bool) -> io::Result<()> {
    let (key, _) =
        RegKey::predef(HKEY_CURRENT_USER).create_subkey_with_flags(RUN, KEY_SET_VALUE)?;
    if on {
        let exe = std::env::current_exe()?;
        return key.set_value(RUN_NAME, &format!("\"{}\" {AT_LOGON}", exe.display()));
    }
    match key.delete_value(RUN_NAME) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_or_missing_file_means_defaults() {
        let path = std::env::temp_dir().join(format!("mydpi-tercih-{}.json", std::process::id()));
        assert_eq!(Prefs::load(&path), Prefs::default());
        let wanted = Prefs { theme: Theme::Dark, lang: Lang::En, ..Prefs::default() };
        wanted.save(&path).unwrap();
        assert_eq!(Prefs::load(&path), wanted);
        std::fs::write(&path, "{\"theme\":").unwrap();
        assert_eq!(Prefs::load(&path), Prefs::default());
        std::fs::remove_file(path).unwrap();
    }
}
