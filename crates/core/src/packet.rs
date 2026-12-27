//! IPv4/IPv6 + TCP/UDP ayrıştırma (RFC 791, 8200, 9293, 768) ve yanıt kurma.
use crate::checksum;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

pub const TCP: u8 = 6;
pub const UDP: u8 = 17;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PacketError {
    Truncated,
    Malformed,
    Fragment,
    Unsupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tcp {
    pub seq: u32,
    pub ack: u32,
    pub flags: u8,
}

/// Doğrulanmış bir paket. Ofsetler `data` içinde geçerlidir.
#[derive(Debug, Clone, Copy)]
pub struct Packet<'a> {
    data: &'a [u8],
    pub src: IpAddr,
    pub dst: IpAddr,
    pub src_port: u16,
    pub dst_port: u16,
    pub proto: u8,
    pub(crate) l4: usize,
    pub(crate) payload: usize,
    /// Yalnızca TCP paketlerinde dolu.
    pub tcp: Option<Tcp>,
}

fn be16(d: &[u8], at: usize) -> Result<u16, PacketError> {
    match d.get(at..at + 2) {
        Some(b) => Ok(u16::from_be_bytes([b[0], b[1]])),
        None => Err(PacketError::Truncated),
    }
}

fn be32(d: &[u8], at: usize) -> Result<u32, PacketError> {
    Ok(u32::from(be16(d, at)?) << 16 | u32::from(be16(d, at + 2)?))
}

impl<'a> Packet<'a> {
    pub fn parse(raw: &'a [u8]) -> Result<Self, PacketError> {
        let first = *raw.first().ok_or(PacketError::Truncated)?;
        let (data, src, dst, proto, l4) = match first >> 4 {
            4 => Self::parse_v4(raw, first)?,
            6 => Self::parse_v6(raw)?,
            _ => return Err(PacketError::Malformed),
        };
        let (src_port, dst_port) = (be16(data, l4)?, be16(data, l4 + 2)?);
        let (payload, tcp) = match proto {
            TCP => {
                let off = *data.get(l4 + 12).ok_or(PacketError::Truncated)?;
                let hlen = usize::from(off >> 4) * 4;
                if hlen < 20 {
                    return Err(PacketError::Malformed);
                }
                let tcp = Tcp {
                    seq: be32(data, l4 + 4)?,
                    ack: be32(data, l4 + 8)?,
                    flags: *data.get(l4 + 13).ok_or(PacketError::Truncated)?,
                };
                (l4 + hlen, Some(tcp))
            }
            UDP => {
                if usize::from(be16(data, l4 + 4)?) != data.len() - l4 {
                    return Err(PacketError::Malformed);
                }
                (l4 + 8, None)
            }
            _ => return Err(PacketError::Unsupported),
        };
        if payload > data.len() {
            return Err(PacketError::Truncated);
        }
        Ok(Self { data, src, dst, src_port, dst_port, proto, l4, payload, tcp })
    }

    #[allow(clippy::type_complexity)]
    fn parse_v4(
        raw: &'a [u8],
        first: u8,
    ) -> Result<(&'a [u8], IpAddr, IpAddr, u8, usize), PacketError> {
        let hlen = usize::from(first & 0x0f) * 4;
        let total = usize::from(be16(raw, 2)?);
        if hlen < 20 || total < hlen {
            return Err(PacketError::Malformed);
        }
        let data = raw.get(..total).ok_or(PacketError::Truncated)?;
        // MF bayrağı veya sıfırdan farklı ofset: parçalanmış paket.
        if be16(data, 6)? & 0x3fff != 0 {
            return Err(PacketError::Fragment);
        }
        let ip = |at: usize| -> Result<IpAddr, PacketError> {
            Ok(IpAddr::V4(Ipv4Addr::from(be32(data, at)?)))
        };
        Ok((data, ip(12)?, ip(16)?, data[9], hlen))
    }

    #[allow(clippy::type_complexity)]
    fn parse_v6(raw: &'a [u8]) -> Result<(&'a [u8], IpAddr, IpAddr, u8, usize), PacketError> {
        let len = usize::from(be16(raw, 4)?);
        let data = raw.get(..40 + len).ok_or(PacketError::Truncated)?;
        let ip = |at: usize| {
            let mut b = [0u8; 16];
            b.copy_from_slice(&data[at..at + 16]);
            IpAddr::V6(Ipv6Addr::from(b))
        };
        let (mut next, mut at) = (data[6], 40);
        for _ in 0..8 {
            let unit = match next {
                TCP | UDP => return Ok((data, ip(8), ip(24), next, at)),
                0 | 43 | 60 => 8,
                44 => return Err(PacketError::Fragment),
                _ => return Err(PacketError::Unsupported),
            };
            let head = data.get(at..at + 2).ok_or(PacketError::Truncated)?;
            next = head[0];
            at += (usize::from(head[1]) + 1) * unit;
        }
        Err(PacketError::Unsupported)
    }

    /// IP uzunluk alanına göre kırpılmış ham paket.
    pub fn bytes(&self) -> &'a [u8] {
        self.data
    }

    pub fn payload(&self) -> &'a [u8] {
        &self.data[self.payload..]
    }

    pub fn is_v6(&self) -> bool {
        self.src.is_ipv6()
    }
}

/// `data` içindeki IP uzunluğunu ve bütün sağlamaları yeniden yazar.
pub(crate) fn finalize(data: &mut [u8], src: IpAddr, dst: IpAddr, proto: u8, l4: usize) {
    let total = data.len();
    if src.is_ipv4() {
        data[2..4].copy_from_slice(&(total as u16).to_be_bytes());
        data[10..12].fill(0);
        // İlk TCP/UDP baytından öncesi IPv4 başlığıdır.
        let sum = checksum::ipv4_header(&data[..l4]);
        data[10..12].copy_from_slice(&sum.to_be_bytes());
    } else {
        data[4..6].copy_from_slice(&((total - 40) as u16).to_be_bytes());
    }
    let field = l4 + if proto == TCP { 16 } else { 6 };
    data[field..field + 2].fill(0);
    let mut sum = checksum::transport(src, dst, proto, &data[l4..]);
    if proto == UDP && sum == 0 {
        sum = 0xffff; // RFC 768: 0 "sağlama yok" demektir.
    }
    data[field..field + 2].copy_from_slice(&sum.to_be_bytes());
}

/// `query` paketine, uçları ters çevrilmiş bir UDP yanıtı kurar.
pub fn udp_reply(query: &Packet<'_>, payload: &[u8]) -> Option<Vec<u8>> {
    let (from, to) = ((query.dst, query.dst_port), (query.src, query.src_port));
    (query.proto == UDP).then(|| build_udp(from, to, payload))?
}

/// Uçları aynı, yükü farklı bir UDP paketi kurar.
pub fn with_udp_payload(packet: &Packet<'_>, payload: &[u8]) -> Option<Vec<u8>> {
    let (from, to) = ((packet.src, packet.src_port), (packet.dst, packet.dst_port));
    (packet.proto == UDP).then(|| build_udp(from, to, payload))?
}

fn build_udp(from: (IpAddr, u16), to: (IpAddr, u16), payload: &[u8]) -> Option<Vec<u8>> {
    let mut l4 = Vec::with_capacity(8 + payload.len());
    l4.extend_from_slice(&from.1.to_be_bytes());
    l4.extend_from_slice(&to.1.to_be_bytes());
    l4.extend_from_slice(&u16::try_from(8 + payload.len()).ok()?.to_be_bytes());
    l4.extend_from_slice(&[0; 2]);
    l4.extend_from_slice(payload);
    build_ip(from.0, to.0, UDP, &l4)
}

/// `syn` bağlantı isteğine, uçları ters çevrilmiş "reddedildi" yanıtı kurar
/// (RFC 9293, 3.10.7.1). İlk bağlantı isteği olmayan pakete yanıt kurulmaz.
pub fn tcp_reset(syn: &Packet<'_>) -> Option<Vec<u8>> {
    const SYN: u8 = 0x02;
    const RST_ACK: u8 = 0x14;
    let tcp = syn.tcp.filter(|t| t.flags & 0x17 == SYN)?;
    // SYN de sıra numarasında bir bayt sayılır.
    let ack = tcp.seq.wrapping_add(1).wrapping_add(syn.payload().len() as u32);
    let mut l4 = [0u8; 20];
    l4[..2].copy_from_slice(&syn.dst_port.to_be_bytes());
    l4[2..4].copy_from_slice(&syn.src_port.to_be_bytes());
    l4[8..12].copy_from_slice(&ack.to_be_bytes());
    l4[12] = 5 << 4;
    l4[13] = RST_ACK;
    build_ip(syn.dst, syn.src, TCP, &l4)
}

/// `body`nin önüne IP başlığı koyar, uzunluk ve sağlamaları doldurur.
fn build_ip(src: IpAddr, dst: IpAddr, proto: u8, body: &[u8]) -> Option<Vec<u8>> {
    let l4 = if src.is_ipv6() { 40 } else { 20 };
    if l4 + body.len() > usize::from(u16::MAX) {
        return None;
    }
    let mut p = vec![0u8; l4];
    match (src, dst) {
        (IpAddr::V4(from), IpAddr::V4(to)) => {
            p[0] = 0x45;
            p[8] = 64;
            p[9] = proto;
            p[12..16].copy_from_slice(&from.octets());
            p[16..20].copy_from_slice(&to.octets());
        }
        (IpAddr::V6(from), IpAddr::V6(to)) => {
            p[0] = 0x60;
            p[6] = proto;
            p[7] = 64;
            p[8..24].copy_from_slice(&from.octets());
            p[24..40].copy_from_slice(&to.octets());
        }
        _ => return None,
    }
    p.extend_from_slice(body);
    finalize(&mut p, src, dst, proto, l4);
    Some(p)
}
