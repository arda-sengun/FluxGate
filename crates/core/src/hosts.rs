//! Site listesi. `discord.com` girdisi kendisini ve bütün alt alanlarını kapsar.
use std::collections::HashSet;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostList(HashSet<String>);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidHost(pub String);

impl HostList {
    /// Boş satırlar ve `#` ile başlayan açıklamalar atlanır.
    pub fn parse(text: &str) -> Result<Self, InvalidHost> {
        text.lines()
            .map(|l| l.split('#').next().unwrap_or("").trim())
            .filter(|l| !l.is_empty())
            .map(normalize)
            .collect::<Result<_, _>>()
            .map(Self)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(String::as_str)
    }

    /// `host` listedeyse, eşleşen girdinin `host` içinde başladığı yeri döndürür.
    pub fn find(&self, host: &str) -> Option<usize> {
        let host = host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase();
        std::iter::once(0)
            .chain(host.match_indices('.').map(|(i, _)| i + 1))
            .find(|&at| self.0.contains(&host[at..]))
    }
}

fn normalize(entry: &str) -> Result<String, InvalidHost> {
    let host = entry.trim_end_matches('.').to_ascii_lowercase();
    let label_ok = |l: &str| {
        (1..=63).contains(&l.len())
            && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            && !l.starts_with('-')
            && !l.ends_with('-')
    };
    // Tek etiket ("com") bütün bir uzantıyı kapsardı, bu yüzden kabul edilmez.
    let ok = host.len() <= 253
        && host.contains('.')
        && host.split('.').all(label_ok)
        && host.parse::<std::net::IpAddr>().is_err();
    if ok {
        Ok(host)
    } else {
        Err(InvalidHost(entry.to_owned()))
    }
}

/// Sitenin asıl adının başladığı yer: `www.hepsi.com.tr` için `hepsi`. Yalnızca
/// nereden bölüneceğini seçer; yanlış tahmin bağlantıyı bozmaz.
pub fn main_label(host: &str) -> usize {
    let host = host.strip_suffix('.').unwrap_or(host);
    let starts: Vec<usize> =
        std::iter::once(0).chain(host.match_indices('.').map(|(i, _)| i + 1)).collect();
    let n = starts.len();
    let short = n >= 3 && starts[n - 1] - starts[n - 2] <= 4;
    starts[n.saturating_sub(if short { 3 } else { 2 })]
}

/// Eşleşen girdinin ilk etiketinin ortası: `cdn.discordapp.com` için `disco|rdapp`.
pub fn middle_of_label(host: &str, matched_at: usize) -> usize {
    let label = host.get(matched_at..).and_then(|h| h.split('.').next()).unwrap_or("");
    matched_at + (label.len() / 2).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_domain_and_subdomains_only() {
        let l = HostList::parse("# liste\nDiscord.com\n\n discord.gg # davet\n").unwrap();
        assert_eq!(l.len(), 2);
        assert_eq!(l.find("discord.com"), Some(0));
        assert_eq!(l.find("GATEWAY.discord.GG."), Some(8));
        for no in ["notdiscord.com", "discord.com.evil.net", "com", "", ".", "..", "discord"] {
            assert_eq!(l.find(no), None, "{no}");
        }
    }

    #[test]
    fn rejects_bad_entries() {
        for bad in
            ["com", "a..b", "http://discord.com", "*.discord.com", "1.2.3.4", "-a.com", "ğ.com"]
        {
            assert!(HostList::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn main_label_skips_the_public_suffix() {
        for (host, at) in [
            ("cdn.discordapp.com", 4),
            ("roblox.com", 0),
            ("www.hepsi.com.tr", 4),
            ("a.b.co.uk", 2),
            ("localhost", 0),
            ("", 0),
        ] {
            assert_eq!(main_label(host), at, "{host}");
        }
    }

    #[test]
    fn split_point_is_inside_the_label() {
        assert_eq!(middle_of_label("discord.com", 0), 3);
        assert_eq!(middle_of_label("cdn.discordapp.com", 4), 9);
        assert_eq!(middle_of_label("x.co", 0), 1);
    }
}
