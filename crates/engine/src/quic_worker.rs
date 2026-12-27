use crate::{pass, Action, Event, Shared, Worker, MAX_PACKET};
use mydpi_core::packet::{udp_reply, Packet};
use mydpi_core::quic::{open_initial, HelloAssembler, Initial};
use mydpi_core::tls::TlsError;
use mydpi_divert::{Address, Handle};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Aynı anda izlenen, ClientHello'su henüz tamamlanmamış bağlantılar.
const MAX_PENDING: usize = 256;
const PENDING_FOR: Duration = Duration::from_secs(10);

/// Engelli siteler için QUIC'i reddeder; istemci beklemeden TCP'ye geçer.
pub(crate) fn run(worker: &Worker, shared: &Shared) {
    let handle = &worker.handle;
    let mut pending: HashMap<Vec<u8>, (HelloAssembler, Instant)> = HashMap::new();
    let mut buf = vec![0u8; MAX_PACKET];
    while let Ok((len, addr)) = worker.recv(&mut buf) {
        let raw = &buf[..len];
        let Ok(packet) = Packet::parse(raw) else {
            pass(handle, raw, &addr);
            continue;
        };
        let action = match blocked_initial(&packet, shared, &mut pending) {
            Some(_) if shared.is_untouched(&packet) => {
                pass(handle, raw, &addr);
                Action::Untouched
            }
            Some(initial) => reject(handle, &packet, &initial, &addr),
            None => pass(handle, raw, &addr),
        };
        (shared.observer)(Event {
            local_port: packet.src_port,
            remote: packet.dst,
            remote_port: packet.dst_port,
            action,
        });
    }
}

fn blocked_initial(
    packet: &Packet<'_>,
    shared: &Shared,
    pending: &mut HashMap<Vec<u8>, (HelloAssembler, Instant)>,
) -> Option<Initial> {
    let initial = open_initial(packet.payload())?;
    let mut assembler = pending.remove(&initial.dcid).map(|(a, _)| a).unwrap_or_default();
    match assembler.push(&initial) {
        Ok(Some(name)) if shared.rejects_quic(&name) => return Some(initial),
        Err(TlsError::Truncated) => {
            if pending.len() >= MAX_PENDING {
                pending.retain(|_, (_, since)| since.elapsed() < PENDING_FOR);
            }
            // Ad sonraki pakette. Eksik ClientHello ile bağlantı kurulamayacağı
            // için bu paketi bırakmak sonucu değiştirmez.
            if pending.len() < MAX_PENDING {
                pending.insert(initial.dcid, (assembler, Instant::now()));
            }
        }
        _ => {}
    }
    None
}

fn reject(handle: &Handle, packet: &Packet<'_>, initial: &Initial, addr: &Address) -> Action {
    let sent = udp_reply(packet, &initial.version_negotiation())
        .is_some_and(|r| handle.send(&r, &addr.reversed()).is_ok());
    if sent {
        Action::Rejected
    } else {
        Action::SendFailed
    }
}
