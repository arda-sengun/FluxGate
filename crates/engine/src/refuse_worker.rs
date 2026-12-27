use crate::{forged::KNOWN, pass, Action, Event, Shared, Worker, MAX_PACKET};
use mydpi_core::packet::{tcp_reset, Packet};
use std::net::IpAddr;

/// Yalnızca ölçülmüş sahte adreslere giden HTTPS bağlantı istekleri. Bu hatta yeni
/// bulunan sahte adresler bilerek dışarıda: yanlış tanınan bir adres kapatılmasın.
pub(crate) fn filter() -> String {
    let addresses = KNOWN.map(|ip| match ip {
        IpAddr::V4(ip) => format!("ip.DstAddr == {ip}"),
        IpAddr::V6(ip) => format!("ipv6.DstAddr == {ip}"),
    });
    format!(
        "outbound and !loopback and tcp.DstPort == 443 and tcp.Syn and !tcp.Ack and ({})",
        addresses.join(" or ")
    )
}

/// Sahte adrese bağlanmak isteyen uygulamaya "reddedildi" yanıtı verir; yoksa sunucu
/// susunca Windows 21 sn bekler. Kuşkulu her durumda paket olduğu gibi gider.
pub(crate) fn run(worker: &Worker, shared: &Shared) {
    let handle = &worker.handle;
    let mut buf = vec![0u8; MAX_PACKET];
    while let Ok((len, addr)) = worker.recv(&mut buf) {
        let raw = &buf[..len];
        let Ok(packet) = Packet::parse(raw) else {
            pass(handle, raw, &addr);
            continue;
        };
        let action = if !shared.refuses(packet.dst, packet.dst_port) {
            pass(handle, raw, &addr)
        } else if !shared.may_interfere(&packet) {
            pass(handle, raw, &addr);
            Action::Untouched
        } else if tcp_reset(&packet).is_some_and(|r| handle.send(&r, &addr.reversed()).is_ok()) {
            Action::Refused
        } else {
            pass(handle, raw, &addr);
            Action::SendFailed
        };
        (shared.observer)(Event {
            local_port: packet.src_port,
            remote: packet.dst,
            remote_port: packet.dst_port,
            action,
        });
    }
}
