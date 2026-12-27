use crate::{Action, Event, Shared, Worker, MAX_PACKET};
use mydpi_core::packet::Packet;
use mydpi_divert::signal_network_change;

/// Motor açılmadan önce öğrendiği sahte adrese giden uygulamayı yakalar ve
/// uygulamalara adresleri yeniden sordurur.
///
/// Bildirim, uygulamaların açık bağlantılarını da tazeletir; bu yüzden her açılışta
/// değil, yalnızca gerçekten gerekince ve bir kez gönderilir. Paketlerin kopyası
/// gelir, asılları beklemeden gider.
pub(crate) fn run(worker: &Worker, shared: &Shared) {
    let mut buf = vec![0u8; MAX_PACKET];
    while let Ok((len, _)) = worker.recv(&mut buf) {
        let Ok(packet) = Packet::parse(&buf[..len]) else { continue };
        if !shared.needs_signal(packet.dst) || shared.is_untouched(&packet) {
            continue;
        }
        shared.signal_sent();
        if let Err(e) = signal_network_change() {
            *shared.signal_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(e);
            continue;
        }
        (shared.observer)(Event {
            local_port: packet.src_port,
            remote: packet.dst,
            remote_port: packet.dst_port,
            action: Action::Signalled,
        });
    }
}
