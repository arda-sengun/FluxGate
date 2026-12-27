//! Motorun hangi sitelere dokunacağı.
use mydpi_core::hosts::HostList;
use std::net::IpAddr;

#[derive(Debug, Clone)]
pub enum Scope {
    /// Bu istisnalar dışındaki bütün siteler.
    AllExcept(HostList),
    Only(HostList),
}

impl Scope {
    /// Kullanıcının yazdığı adlar: istisnalar ya da izin verilenler.
    fn names(&self) -> &HostList {
        match self {
            Self::AllExcept(l) | Self::Only(l) => l,
        }
    }

    pub fn names_contain(&self, host: &str) -> bool {
        self.names().find(host).is_some()
    }

    pub fn includes(&self, host: &str) -> bool {
        self.names_contain(host) == matches!(self, Self::Only(_))
    }

    /// Adı görünmeyen bir bağlantı. `named`: adres, yazılan adlardan birine ait.
    pub fn includes_unnamed(&self, named: bool) -> bool {
        named == matches!(self, Self::Only(_))
    }

    /// `host` içinde bölünecek etiketin başladığı yer.
    pub fn label(&self, host: &str) -> usize {
        match self {
            Self::Only(l) => l.find(host).unwrap_or(0),
            Self::AllExcept(_) => mydpi_core::hosts::main_label(host),
        }
    }
}

/// Ev ya da iş yeri ağındaki adresler; operatör bunları görmez.
pub(crate) fn is_local_network(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_unique_local() || ip.is_unicast_link_local(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_means_exceptions_or_targets() {
        let list = HostList::parse("banka.com.tr").unwrap();
        let (all, only) = (Scope::AllExcept(list.clone()), Scope::Only(list));
        for (host, in_all) in [("www.banka.com.tr", false), ("discord.com", true)] {
            assert_eq!(all.includes(host), in_all);
            assert_eq!(only.includes(host), !in_all);
        }
        assert!(all.includes_unnamed(false) && !all.includes_unnamed(true));
        assert!(only.includes_unnamed(true) && !only.includes_unnamed(false));
    }
}
