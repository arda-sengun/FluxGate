//! Operatörün engelli sitelere verdiği sahte adresleri tanıma.
//!
//! Sistemin yanıtının DoH'tan farklı olması yetmez: büyük siteler sorana göre
//! farklı adres verir. Sahte adresi ele veren, birbiriyle ilgisiz sitelerin aynı
//! adrese çıkması ve bu adresin DoH yanıtlarında olmamasıdır.
use crate::doh::Doh;
use crate::probe::parallel;
use crate::scope::is_local_network;
use mydpi_core::dns;
use std::collections::{BTreeSet, HashMap};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};

/// Türk Telekom altyapısında ölçülen adresler.
pub const KNOWN: [IpAddr; 2] = [
    IpAddr::V4(Ipv4Addr::new(195, 175, 254, 2)),
    IpAddr::V6(Ipv6Addr::new(0x2a01, 0x358, 0x4014, 0xa00, 0, 0, 0, 3)),
];

/// Engelli olduğu bilinen, ayrı sahiplere ait siteler.
const CANARIES: [&str; 4] = ["discord.com", "roblox.com", "wattpad.com", "pastebin.com"];

struct Answers {
    system: BTreeSet<IpAddr>,
    real: BTreeSet<IpAddr>,
}

/// Bu hattın kullandığı, henüz bilinmeyen sahte adresler. Soruların hiçbiri
/// DoH'tan yanıtlanamadıysa `None`.
pub(crate) fn discover(doh: &Doh) -> Option<Vec<IpAddr>> {
    let answers: Vec<Answers> = parallel(&CANARIES, |host| {
        let real: BTreeSet<IpAddr> = [dns::A, dns::AAAA]
            .iter()
            .filter_map(|&kind| doh.resolve(&dns::build_query(0, host, kind)?))
            .flat_map(|r| dns::addresses(&r))
            .collect();
        let system = (*host, 443).to_socket_addrs().map(|a| a.map(|s| s.ip()).collect());
        (!real.is_empty()).then(|| Answers { system: system.unwrap_or_default(), real })
    })
    .into_iter()
    .flatten()
    .collect();
    (!answers.is_empty()).then(|| shared_by_unrelated(&answers))
}

fn shared_by_unrelated(answers: &[Answers]) -> Vec<IpAddr> {
    let mut seen: HashMap<IpAddr, usize> = HashMap::new();
    for a in answers {
        for ip in a.system.difference(&a.real).filter(|ip| is_public(**ip)) {
            *seen.entry(*ip).or_default() += 1;
        }
    }
    seen.retain(|ip, n| *n >= 2 && !answers.iter().any(|a| a.real.contains(ip)));
    seen.into_keys().collect()
}

/// Kullanıcının kendi kurduğu süzgeçler (0.0.0.0, yerel ağ) sahte sayılmaz.
pub(crate) fn is_public(ip: IpAddr) -> bool {
    !ip.is_unspecified() && !ip.is_loopback() && !is_local_network(ip)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answers(rows: &[(&[&str], &[&str])]) -> Vec<Answers> {
        let set = |l: &[&str]| l.iter().map(|a| a.parse().unwrap()).collect();
        rows.iter().map(|(s, r)| Answers { system: set(s), real: set(r) }).collect()
    }

    #[test]
    fn same_wrong_address_for_unrelated_sites() {
        let a = answers(&[
            (&["203.0.113.9"], &["162.159.128.233"]),
            (&["203.0.113.9"], &["128.116.21.3"]),
            (&["52.84.150.1"], &["52.84.150.2"]),
        ]);
        assert_eq!(shared_by_unrelated(&a), ["203.0.113.9".parse::<IpAddr>().unwrap()]);
    }

    #[test]
    fn healthy_or_locally_filtered_dns_is_not_forged() {
        // Sorana göre değişen adresler.
        let a = answers(&[(&["1.0.0.1"], &["1.0.0.2"]), (&["2.0.0.1"], &["2.0.0.2"])]);
        assert!(shared_by_unrelated(&a).is_empty());
        for own_filter in ["0.0.0.0", "127.0.0.1", "192.168.1.5", "::", "fd00::1"] {
            let a = answers(&[(&[own_filter], &["1.0.0.2"]), (&[own_filter], &["2.0.0.2"])]);
            assert!(shared_by_unrelated(&a).is_empty(), "{own_filter}");
        }
        // Aynı CDN'deki iki site: adres birinin gerçek yanıtında da var.
        let a = answers(&[
            (&["9.9.9.1"], &["9.9.9.2"]),
            (&["9.9.9.1"], &["9.9.9.3"]),
            (&[], &["9.9.9.1"]),
        ]);
        assert!(shared_by_unrelated(&a).is_empty());
    }
}
