use crate::{Shared, Worker, MAX_PACKET};
use mydpi_core::{decoy::hops, packet::Packet};

/// Sunucunun bağlantı kabulünden uzaklığını öğrenir. Yalnızca kısa ömürlü yanıltma
/// paketi kullanılırken çalışır; paketlerin kopyası gelir, asılları beklemeden gider.
pub(crate) fn run(worker: &Worker, shared: &Shared) {
    let mut buf = vec![0u8; MAX_PACKET];
    while let Ok((len, _)) = worker.recv(&mut buf) {
        if let Ok(packet) = Packet::parse(&buf[..len]) {
            shared.set_distance(packet.src, hops(&packet));
        }
    }
}
