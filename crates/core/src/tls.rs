//! ClientHello içinde alan adını (SNI) bulma: RFC 8446 §4.1.2, §5.1 ve RFC 6066 §3.
use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TlsError {
    NotClientHello,
    /// Şimdiye kadarki baytlar tutarlı, ama alan adına gelmeden veri bitti.
    Truncated,
    Malformed,
}

/// `end`: yapının bildirdiği son. `data` ondan önce bitebilir.
#[derive(Clone, Copy)]
struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
    end: usize,
}

impl Cursor<'_> {
    fn advance(&mut self, n: usize) -> Result<Range<usize>, TlsError> {
        let stop = self.pos + n;
        if stop > self.end {
            return Err(TlsError::Malformed);
        }
        if stop > self.data.len() {
            return Err(TlsError::Truncated);
        }
        let r = self.pos..stop;
        self.pos = stop;
        Ok(r)
    }

    fn uint(&mut self, bytes: usize) -> Result<usize, TlsError> {
        let r = self.advance(bytes)?;
        Ok(self.data[r].iter().fold(0, |v, b| v << 8 | usize::from(*b)))
    }

    /// Uzunluk önekli bir alt yapıya girer ve imleci onun sonrasına taşır.
    fn enter(&mut self, len_bytes: usize) -> Result<Self, TlsError> {
        let len = self.uint(len_bytes)?;
        let end = self.pos + len;
        if end > self.end {
            return Err(TlsError::Malformed);
        }
        let sub = Self { data: self.data, pos: self.pos, end };
        self.pos = end;
        Ok(sub)
    }
}

/// TCP yükünün başındaki ClientHello'da alan adının bayt aralığını döndürür.
/// ClientHello'da SNI yoksa `Ok(None)`.
pub fn find_sni(payload: &[u8]) -> Result<Option<Range<usize>>, TlsError> {
    match payload {
        [0x16, 0x03, 0..=4, ..] => {}
        [] | [0x16] | [0x16, 0x03] => return Err(TlsError::Truncated),
        _ => return Err(TlsError::NotClientHello),
    }
    let Some(len) = payload.get(3..5) else {
        return Err(TlsError::Truncated);
    };
    let record_end = 5 + usize::from(u16::from_be_bytes([len[0], len[1]]));
    // Mesaj sonraki kayda taşıyorsa kaydın sonu "veri bitti" sayılır.
    let visible = &payload[..record_end.min(payload.len())];
    find_sni_in_handshake(visible, 5)
}

/// `data[start..]` bir el sıkışma mesajıyla başlar (QUIC CRYPTO akışında `start` = 0).
pub fn find_sni_in_handshake(data: &[u8], start: usize) -> Result<Option<Range<usize>>, TlsError> {
    let mut c = Cursor { data, pos: start, end: usize::MAX };
    if c.uint(1)? != 1 {
        return Err(TlsError::NotClientHello);
    }
    let mut hello = c.enter(3)?;
    hello.advance(2 + 32)?; // sürüm, rastgele
    hello.enter(1)?; // oturum kimliği
    hello.enter(2)?; // şifre takımları
    hello.enter(1)?; // sıkıştırma
    if hello.pos == hello.end {
        return Ok(None); // uzantısız eski istemci
    }
    let mut exts = hello.enter(2)?;
    while exts.pos < exts.end {
        let kind = exts.uint(2)?;
        let mut body = exts.enter(2)?;
        if kind != 0 {
            continue;
        }
        let mut list = body.enter(2)?;
        while list.pos < list.end {
            let name_type = list.uint(1)?;
            let mut name = list.enter(2)?;
            if name_type == 0 {
                let r = name.advance(name.end - name.pos)?;
                return if is_host_name(&data[r.clone()]) {
                    Ok(Some(r))
                } else {
                    Err(TlsError::Malformed)
                };
            }
        }
        return Ok(None);
    }
    Ok(None)
}

fn is_host_name(name: &[u8]) -> bool {
    (1..=253).contains(&name.len())
        && name.iter().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}
