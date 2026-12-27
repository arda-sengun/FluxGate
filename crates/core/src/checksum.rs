//! İnternet sağlama toplamı (RFC 1071) ve TCP/UDP sözde başlığı.
use std::net::IpAddr;

fn sum(mut acc: u64, data: &[u8]) -> u64 {
    let (words, rest) = data.as_chunks::<2>();
    for w in words {
        acc += u64::from(u16::from_be_bytes(*w));
    }
    if let [last] = rest {
        acc += u64::from(*last) << 8;
    }
    acc
}

fn fold(mut acc: u64) -> u16 {
    while acc > 0xffff {
        acc = (acc & 0xffff) + (acc >> 16);
    }
    !(acc as u16)
}

pub fn ipv4_header(header: &[u8]) -> u16 {
    fold(sum(0, header))
}

/// Sağlama alanı sıfırlanmış `segment` için TCP/UDP sağlaması. Alan doluyken
/// çağrılırsa, sağlama doğruysa 0 döner.
pub fn transport(src: IpAddr, dst: IpAddr, proto: u8, segment: &[u8]) -> u16 {
    let mut acc = 0;
    for ip in [src, dst] {
        acc = match ip {
            IpAddr::V4(a) => sum(acc, &a.octets()),
            IpAddr::V6(a) => sum(acc, &a.octets()),
        };
    }
    acc += u64::from(proto) + segment.len() as u64;
    fold(sum(acc, segment))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_ipv4_header() {
        let mut h = [
            0x45, 0, 0, 0x73, 0, 0, 0x40, 0, 0x40, 0x11, 0, 0, 0xc0, 0xa8, 0, 1, 0xc0, 0xa8, 0,
            0xc7,
        ];
        assert_eq!(ipv4_header(&h), 0xb861);
        h[10..12].copy_from_slice(&0xb861u16.to_be_bytes());
        assert_eq!(ipv4_header(&h), 0);
    }
}
