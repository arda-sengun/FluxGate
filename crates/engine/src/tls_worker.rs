use crate::scope::is_local_network;
use crate::{pass, Action, Cuts, Decoy, Event, Shared, Worker, MAX_PACKET};
use mydpi_core::{decoy::decoy, hosts, packet::Packet, split::split_tcp, tls, tls::TlsError};
use mydpi_divert::{Address, Handle};
use std::time::Duration;

/// Bağlantı kabulünün kopyası ayrı iş parçacığında işlenir; ClientHello onu geçebilir.
const DISTANCE_TRIES: u32 = 20;
const DISTANCE_WAIT: Duration = Duration::from_millis(1);

pub(crate) fn run(worker: &Worker, shared: &Shared) {
    let handle = &worker.handle;
    let mut buf = vec![0u8; MAX_PACKET];
    std::thread::scope(|scope| {
        while let Ok((len, addr)) = worker.recv(&mut buf) {
            let raw = &buf[..len];
            let Ok(packet) = Packet::parse(raw) else {
                pass(handle, raw, &addr);
                continue;
            };
            let event = |action| Event {
                local_port: packet.src_port,
                remote: packet.dst,
                remote_port: packet.dst_port,
                action,
            };
            let gap = Duration::from_millis(shared.strategy().gap_ms.into());
            match pieces(&packet, shared) {
                Some(_) if shared.is_untouched(&packet) => {
                    pass(handle, raw, &addr);
                    (shared.observer)(event(Action::Untouched));
                }
                None => (shared.observer)(event(pass(handle, raw, &addr))),
                Some(parts) => {
                    if let Some(fake) = fake(&packet, shared) {
                        // Gidemezse de gerçek istek gitmeli.
                        let _ = handle.send(&fake, &addr.recomputed());
                    }
                    if gap.is_zero() {
                        (shared.observer)(event(send_all(handle, &parts, &addr, gap)));
                        continue;
                    }
                    // Beklerken diğer bağlantıların paketleri durmasın.
                    let done = event(Action::Split);
                    scope.spawn(move || {
                        let action = send_all(handle, &parts, &addr, gap);
                        (shared.observer)(Event { action, ..done });
                    });
                }
            }
        }
    });
}

/// Paket kapsamdaki bir siteye aitse ve bölünmesi gerekiyorsa, gönderilecek sırayla parçaları.
fn pieces(packet: &Packet<'_>, shared: &Shared) -> Option<Vec<Vec<u8>>> {
    if is_local_network(packet.dst) {
        return None;
    }
    let payload = packet.payload();
    let strategy = shared.strategy();
    let (middle, end) = match tls::find_sni(payload) {
        Ok(Some(name)) => {
            let host = std::str::from_utf8(&payload[name.clone()]).ok()?;
            if !shared.scope.includes(host) {
                return None;
            }
            let label = hosts::middle_of_label(host, shared.scope.label(host));
            (Some(name.start + label), name.end)
        }
        // Büyük ClientHello iki pakete yayılmış ve ad ikincide kalmış: site, DNS'ten
        // öğrenilen adresten tanınır. Yalnızca sabit yerli kesimler yapılabilir.
        Err(TlsError::Truncated)
            if shared.scope.includes_unnamed(shared.is_learned(packet.dst)) =>
        {
            (None, payload.len())
        }
        _ => return None,
    };
    let mut cuts = match strategy.cuts {
        Cuts::None => return None,
        Cuts::Name => vec![],
        Cuts::At(n) => vec![n.into()],
        Cuts::AtAndName(n) => vec![n.into()],
        Cuts::Every(n) => (0..end).step_by(usize::from(n.max(1))).collect(),
    };
    if matches!(strategy.cuts, Cuts::Name | Cuts::AtAndName(_)) {
        cuts.extend(middle);
    }
    let mut parts = split_tcp(packet, &cuts)?;
    if strategy.reverse {
        parts.reverse();
    }
    Some(parts)
}

fn fake(packet: &Packet<'_>, shared: &Shared) -> Option<Vec<u8>> {
    let kind = shared.strategy().decoy?;
    if kind == Decoy::ShortLife {
        for _ in 0..DISTANCE_TRIES {
            if shared.distance(packet.dst).is_some() {
                break;
            }
            std::thread::sleep(DISTANCE_WAIT);
        }
    }
    decoy(packet, shared.fault(kind, packet.dst)?)
}

fn send_all(handle: &Handle, parts: &[Vec<u8>], addr: &Address, gap: Duration) -> Action {
    let addr = addr.recomputed();
    for (i, part) in parts.iter().enumerate() {
        if i > 0 && !gap.is_zero() {
            std::thread::sleep(gap);
        }
        if handle.send(part, &addr).is_err() {
            // Eksik parçayı Windows'un TCP katmanı yeniden gönderir.
            return Action::SendFailed;
        }
    }
    Action::Split
}
