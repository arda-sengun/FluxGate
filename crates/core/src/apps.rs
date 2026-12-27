//! Uygulama kurallarında bir `.exe`nin nasıl tanındığı.
use std::path::Path;

/// Yalnızca dosya adı (`Discord.exe`) ya da tam yol. Güncellenince klasörü
/// değişen uygulamalar için dosya adı daha dayanıklıdır.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppMatch {
    name: String,
    path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidApp(pub String);

impl AppMatch {
    pub fn parse(text: &str) -> Result<Self, InvalidApp> {
        let clean = text.trim().trim_matches('"').replace('/', "\\").to_lowercase();
        let name = clean.rsplit('\\').next().unwrap_or("").to_owned();
        let bad = |c: char| c.is_control() || matches!(c, '<' | '>' | '"' | '|' | '?' | '*' | ':');
        let has_path = name.len() != clean.len();
        let drive = clean.as_bytes().get(..3);
        let absolute = drive.is_some_and(|d| d[0].is_ascii_alphabetic() && &d[1..] == b":\\");
        let name_ok = name.ends_with(".exe") && name.len() > 4 && !name.contains(bad);
        if !name_ok || (has_path && !absolute) {
            return Err(InvalidApp(text.to_owned()));
        }
        Ok(Self { name, path: has_path.then_some(clean) })
    }

    /// `path`, yalnızca ad uyuyorsa ve kural tam yol içeriyorsa sorulur. Yol
    /// okunamazsa (korumalı süreç) ad yeterli sayılır.
    pub fn accepts<P: AsRef<Path>>(&self, name: &str, path: impl FnOnce() -> Option<P>) -> bool {
        if name.to_lowercase() != self.name {
            return false;
        }
        let Some(wanted) = &self.path else { return true };
        path().is_none_or(|p| p.as_ref().to_string_lossy().to_lowercase() == *wanted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none() -> Option<&'static str> {
        None
    }

    #[test]
    fn by_name_ignores_folder_and_case() {
        let m = AppMatch::parse(" Discord.EXE ").unwrap();
        assert!(m.accepts("discord.exe", || -> Option<&str> { unreachable!() }));
        assert!(!m.accepts("discordptb.exe", none));
    }

    #[test]
    fn by_path_requires_the_same_file() {
        let m = AppMatch::parse("\"C:/Oyunlar/Şato/Oyun.exe\"").unwrap();
        assert!(m.accepts("OYUN.exe", || Some("c:\\oyunlar\\şato\\oyun.exe")));
        assert!(!m.accepts("oyun.exe", || Some("d:\\oyun.exe")));
        assert!(m.accepts("oyun.exe", none), "yolu okunamayan korumalı süreç");
    }

    #[test]
    fn rejects_what_is_not_an_exe() {
        for bad in ["", ".exe", "oyun", "oyun.dll", "*.exe", "klasor\\a.exe", "C:\\", "c:a.exe"] {
            assert!(AppMatch::parse(bad).is_err(), "{bad}");
        }
    }
}
