//! Bir TCP segmentini, baytları değişmeyen daha küçük segmentlere bölme (RFC 9293 §3.7).
use crate::packet::{finalize, Packet};

const FIN: u8 = 0x01;
const PSH: u8 = 0x08;
const URG: u8 = 0x20;
const CWR: u8 = 0x80;
const SYN_RST: u8 = 0x02 | 0x04;

/// Ağ kartı yük devri açıkken MTU'dan büyük paket yakalanabilir. Böyle bir
/// paketin parçaları, IPv6'nın en küçük MTU'suna da sığacak kadar küçük tutulur.
const LARGE_PACKET: usize = 1500;
const SAFE_CHUNK: usize = 1200;

/// `cuts` yük içindeki kesim yerleridir. Bölünecek bir şey yoksa `None`.
pub fn split_tcp(packet: &Packet<'_>, cuts: &[usize]) -> Option<Vec<Vec<u8>>> {
    let tcp = packet.tcp?;
    let payload = packet.payload();
    if tcp.flags & (SYN_RST | URG) != 0 {
        return None;
    }
    let mut points: Vec<usize> =
        cuts.iter().copied().filter(|&c| c > 0 && c < payload.len()).collect();
    if points.is_empty() {
        return None;
    }
    points.extend([0, payload.len()]);
    points.sort_unstable();
    points.dedup();

    let chunk = if packet.bytes().len() > LARGE_PACKET { SAFE_CHUNK } else { usize::MAX };
    let mut ranges = Vec::new();
    for w in points.windows(2) {
        let mut at = w[0];
        while at < w[1] {
            let stop = at.saturating_add(chunk).min(w[1]);
            ranges.push(at..stop);
            at = stop;
        }
    }

    let header = &packet.bytes()[..packet.payload];
    let last = ranges.len() - 1;
    let build = |(i, r): (usize, std::ops::Range<usize>)| {
        let mut out = Vec::with_capacity(header.len() + r.len());
        out.extend_from_slice(header);
        out.extend_from_slice(&payload[r.clone()]);
        if !packet.is_v6() {
            let id = u16::from_be_bytes([out[4], out[5]]).wrapping_add(i as u16);
            out[4..6].copy_from_slice(&id.to_be_bytes());
        }
        let l4 = packet.l4;
        let seq = tcp.seq.wrapping_add(r.start as u32);
        out[l4 + 4..l4 + 8].copy_from_slice(&seq.to_be_bytes());
        if i != last {
            out[l4 + 13] &= !(FIN | PSH);
        }
        if i != 0 {
            out[l4 + 13] &= !CWR;
        }
        finalize(&mut out, packet.src, packet.dst, packet.proto, l4);
        out
    };
    Some(ranges.into_iter().enumerate().map(build).collect())
}
