//! DNS iletisi ayrıştırma (RFC 1035). Yanıtlar DoH'tan ham DNS biçiminde gelir
//! (RFC 8484), bu yüzden yalnızca doğrulanıp kimliği değiştirilir.
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

pub const A: u16 = 1;
pub const AAAA: u16 = 28;
pub const HTTPS: u16 = 65;
pub const SERVFAIL: u8 = 2;
pub const NOERROR: u8 = 0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub id: u16,
    /// Küçük harfe çevrilmiş, sonda nokta olmadan.
    pub name: String,
    pub qtype: u16,
    end: usize,
}

fn be16(m: &[u8], at: usize) -> Option<u16> {
    m.get(at..at + 2).map(|b| u16::from_be_bytes([b[0], b[1]]))
}

/// Tek sorulu, standart bir IN sorusu değilse `None`: böyle paketlere dokunulmaz.
fn question(m: &[u8], response: bool) -> Option<Question> {
    let flags = be16(m, 2)?;
    if (flags >> 15 == 1) != response || flags & 0x7800 != 0 || be16(m, 4)? != 1 {
        return None;
    }
    let mut at = 12;
    let mut name = String::new();
    loop {
        let len = usize::from(*m.get(at)?);
        at += 1;
        match len {
            0 => break,
            1..=63 => {
                let label = m.get(at..at + len)?;
                if !label.iter().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) {
                    return None;
                }
                if !name.is_empty() {
                    name.push('.');
                }
                name.extend(label.iter().map(|b| char::from(b.to_ascii_lowercase())));
                at += len;
            }
            _ => return None,
        }
        if name.len() > 253 {
            return None;
        }
    }
    if name.is_empty() || be16(m, at + 2)? != 1 {
        return None;
    }
    Some(Question { id: be16(m, 0)?, name, qtype: be16(m, at)?, end: at + 4 })
}

pub fn parse_query(m: &[u8]) -> Option<Question> {
    question(m, false)
}

pub fn parse_reply(m: &[u8]) -> Option<Question> {
    question(m, true)
}

/// `response`u, aynı soruya gelen `original` yanıtının yerine konabilecek hale
/// getirir: kimlik ve sorunun yazılışı (büyük/küçük harf) birebir aynı olur.
pub fn answer_like(original: &[u8], mut response: Vec<u8>) -> Option<Vec<u8>> {
    let (o, r) = (parse_reply(original)?, parse_reply(&response)?);
    if (&o.name, o.qtype, o.end) != (&r.name, r.qtype, r.end) {
        return None;
    }
    response[..2].copy_from_slice(&original[..2]);
    response[12..o.end].copy_from_slice(&original[12..o.end]);
    Some(response)
}

/// `original` ile aynı soruya, kayıtsız SERVFAIL yanıtı.
pub fn failed_like(original: &[u8]) -> Option<Vec<u8>> {
    let q = parse_reply(original)?;
    let mut r = original[..q.end].to_vec();
    r[3] = (r[3] & 0xf0) | SERVFAIL;
    r[6..12].fill(0);
    Some(r)
}

/// Sorguyu yineleyen, kaydı olmayan yanıt (boş veya hata).
pub fn empty_reply(query: &[u8], rcode: u8) -> Option<Vec<u8>> {
    let q = parse_query(query)?;
    let mut r = query[..q.end].to_vec();
    r[2] = 0x80 | (query[2] & 0x01); // QR, RD kopyası
    r[3] = 0x80 | (rcode & 0x0f); // RA
    r[6..12].fill(0);
    Some(r)
}

/// `response` gerçekten `query`nin yanıtıysa kimliğini eşleyip döndürür.
pub fn match_reply(query: &[u8], mut response: Vec<u8>) -> Option<Vec<u8>> {
    let (q, r) = (parse_query(query)?, question(&response, true)?);
    if q.name != r.name || q.qtype != r.qtype {
        return None;
    }
    response[..2].copy_from_slice(&q.id.to_be_bytes());
    Some(response)
}

/// Sıkıştırılmış olabilen bir adın sonrasına geçer; işaretçi izlenmez.
fn skip_name(m: &[u8], mut at: usize) -> Option<usize> {
    loop {
        match usize::from(*m.get(at)?) {
            0 => return Some(at + 1),
            len @ 1..=63 => at += 1 + len,
            0xc0..=0xff => return Some(at + 2),
            _ => return None,
        }
    }
}

/// Yanıt kodu; ileti başlığı eksikse `None`.
pub fn rcode(response: &[u8]) -> Option<u8> {
    response.get(3).map(|b| b & 0x0f)
}

/// Yanıt kayıtlarındaki geçerlilik sürelerinin (saniye) iletideki yerleri.
fn ttl_fields(response: &[u8]) -> Vec<usize> {
    let mut out = Vec::new();
    let Some(q) = question(response, true) else { return out };
    let mut at = q.end;
    for _ in 0..be16(response, 6).unwrap_or(0) {
        let Some(body) = skip_name(response, at) else { break };
        let Some(len) = be16(response, body + 8) else { break };
        out.push(body + 4);
        at = body + 10 + usize::from(len);
    }
    out
}

fn ttl_at(m: &[u8], at: usize) -> u32 {
    m[at..at + 4].iter().fold(0, |v, b| v << 8 | u32::from(*b))
}

/// Yanıtın en kısa geçerlilik süresi; kayıt yoksa `None`.
pub fn min_ttl(response: &[u8]) -> Option<u32> {
    ttl_fields(response).into_iter().map(|at| ttl_at(response, at)).min()
}

/// Bundan uzun geçerlilik sürelerini `seconds` yapar.
pub fn cap_ttl(response: &mut [u8], seconds: u32) {
    for at in ttl_fields(response) {
        if ttl_at(response, at) > seconds {
            response[at..at + 4].copy_from_slice(&seconds.to_be_bytes());
        }
    }
}

/// Yanıttaki A/AAAA adresleri. Bozuk kayıtta o ana kadar okunanlar döner.
pub fn addresses(response: &[u8]) -> Vec<IpAddr> {
    let mut out = Vec::new();
    let Some(q) = question(response, true) else { return out };
    let mut at = q.end;
    for _ in 0..be16(response, 6).unwrap_or(0) {
        let Some(body) = skip_name(response, at) else { break };
        let (Some(kind), Some(len)) = (be16(response, body), be16(response, body + 8)) else {
            break;
        };
        let start = body + 10;
        at = start + usize::from(len);
        let Some(data) = response.get(start..at) else { break };
        if kind == A {
            if let Ok(b) = <[u8; 4]>::try_from(data) {
                out.push(IpAddr::V4(Ipv4Addr::from(b)));
            }
        } else if kind == AAAA {
            if let Ok(b) = <[u8; 16]>::try_from(data) {
                out.push(IpAddr::V6(Ipv6Addr::from(b)));
            }
        }
    }
    out
}

/// Basit bir özyinelemeli sorgu; otomatik ayar ve testler kullanır.
pub fn build_query(id: u16, name: &str, qtype: u16) -> Option<Vec<u8>> {
    let mut m = Vec::with_capacity(18 + name.len());
    m.extend_from_slice(&id.to_be_bytes());
    m.extend_from_slice(&[1, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
    for label in name.split('.') {
        if !(1..=63).contains(&label.len()) {
            return None;
        }
        m.push(label.len() as u8);
        m.extend_from_slice(label.as_bytes());
    }
    m.push(0);
    m.extend_from_slice(&qtype.to_be_bytes());
    m.extend_from_slice(&[0, 1]);
    parse_query(&m).map(|_| m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_and_empty_reply() {
        let q = build_query(0x1234, "Gateway.Discord.gg", HTTPS).unwrap();
        let p = parse_query(&q).unwrap();
        assert_eq!((p.id, p.name.as_str(), p.qtype), (0x1234, "gateway.discord.gg", HTTPS));
        let r = empty_reply(&q, SERVFAIL).unwrap();
        assert_eq!(r[..4], [0x12, 0x34, 0x81, 0x82]);
        assert!(match_reply(&q, r.clone()).is_some());
        assert!(addresses(&r).is_empty());
        assert!(parse_query(&r).is_none(), "yanıt sorgu sayılmamalı");
    }

    #[test]
    fn reads_compressed_answers_and_checks_the_question() {
        let q = build_query(7, "discord.com", A).unwrap();
        let mut r = build_query(0, "discord.com", A).unwrap();
        r[2] = 0x81;
        r[3] = 0x80;
        r[7] = 2;
        // CNAME, ardından A
        r.extend_from_slice(&[0xc0, 12, 0, 5, 0, 1, 0, 0, 0, 60, 0, 2, 0xc0, 12]);
        r.extend_from_slice(&[0xc0, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 162, 159, 128, 233]);
        let mut r = match_reply(&q, r).unwrap();
        assert_eq!((rcode(&r), min_ttl(&r)), (Some(NOERROR), Some(60)));
        cap_ttl(&mut r, 90);
        assert_eq!(min_ttl(&r), Some(60), "kısaysa uzatılmaz");
        cap_ttl(&mut r, 30);
        assert_eq!((min_ttl(&r), min_ttl(&q)), (Some(30), None));
        assert_eq!(r[..2], [0, 7]);
        assert_eq!(addresses(&r), ["162.159.128.233".parse::<IpAddr>().unwrap()]);
        // Sahte yanıtın yerine: kimlik ve harfler sorandakiyle aynı kalır.
        let mut forged = build_query(9, "discord.com", A).unwrap();
        forged[2] = 0x81;
        forged[13] = b'D';
        let swapped = answer_like(&forged, r.clone()).unwrap();
        assert_eq!((&swapped[..2], swapped[13]), (&[0, 9][..], b'D'));
        assert_eq!(addresses(&swapped), addresses(&r));
        let failed = failed_like(&forged).unwrap();
        assert_eq!((failed[3] & 15, addresses(&failed).len()), (SERVFAIL, 0));
        assert!(parse_reply(&failed).is_some() && answer_like(&q, r.clone()).is_none());
        let other = build_query(7, "example.com", A).unwrap();
        assert!(match_reply(&other, r).is_none());
    }
}
