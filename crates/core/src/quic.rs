//! QUIC Initial paketinden ClientHello'yu okuma (RFC 9000 §17.2.2, RFC 9001 §5, RFC 9369).
//!
//! Initial anahtarları pakette açık duran bağlantı kimliğinden türetilir; bu
//! yüzden yol üstündeki herkes, biz ve operatör dahil, içeriği okuyabilir.
use crate::tls::{find_sni_in_handshake, TlsError};
use aes::cipher::{BlockEncrypt, KeyInit};
use aes::Aes128;
use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes128Gcm, Nonce};
use hkdf::Hkdf;
use sha2::Sha256;

const V1: u32 = 1;
const V2: u32 = 0x6b33_43cf;
const SALT_V1: [u8; 20] = [
    0x38, 0x76, 0x2c, 0xf7, 0xf5, 0x59, 0x34, 0xb3, 0x4d, 0x17, 0x9a, 0xe6, 0xa4, 0xc8, 0x0c, 0xad,
    0xcc, 0xbb, 0x7f, 0x0a,
];
const SALT_V2: [u8; 20] = [
    0x0d, 0xed, 0xe3, 0xde, 0xf7, 0x00, 0xa6, 0xdb, 0x81, 0x93, 0x81, 0xbe, 0x6e, 0x26, 0x9d, 0xcb,
    0xf9, 0xbd, 0x2e, 0xd9,
];
/// ClientHello bundan uzunsa izlemeyi bırakırız; bellek sınırı.
const MAX_HELLO: usize = 16 * 1024;

struct Keys {
    key: [u8; 16],
    iv: [u8; 12],
    hp: [u8; 16],
}

/// TLS 1.3 HKDF-Expand-Label, boş bağlamla (RFC 8446 §7.1).
fn expand(prk: &Hkdf<Sha256>, label: &str, out: &mut [u8]) -> Option<()> {
    let mut info = (out.len() as u16).to_be_bytes().to_vec();
    info.push(6 + label.len() as u8);
    info.extend_from_slice(b"tls13 ");
    info.extend_from_slice(label.as_bytes());
    info.push(0);
    prk.expand(&info, out).ok()
}

fn client_keys(version: u32, dcid: &[u8]) -> Option<Keys> {
    let (salt, prefix) = match version {
        V1 => (&SALT_V1, "quic"),
        V2 => (&SALT_V2, "quicv2"),
        _ => return None,
    };
    let mut secret = [0u8; 32];
    expand(&Hkdf::new(Some(salt), dcid), "client in", &mut secret)?;
    let prk = Hkdf::<Sha256>::from_prk(&secret).ok()?;
    let mut k = Keys { key: [0; 16], iv: [0; 12], hp: [0; 16] };
    expand(&prk, &format!("{prefix} key"), &mut k.key)?;
    expand(&prk, &format!("{prefix} iv"), &mut k.iv)?;
    expand(&prk, &format!("{prefix} hp"), &mut k.hp)?;
    Some(k)
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let r = self.data.get(self.pos..self.pos.checked_add(n)?)?;
        self.pos += n;
        Some(r)
    }

    fn byte(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    fn varint(&mut self) -> Option<usize> {
        let first = self.byte()?;
        let rest = self.take((1 << (first >> 6)) - 1)?;
        let v = rest.iter().fold(u64::from(first & 0x3f), |v, b| v << 8 | u64::from(*b));
        usize::try_from(v).ok()
    }
}

/// Şifresi çözülmüş bir istemci Initial paketi.
#[derive(Debug, PartialEq, Eq)]
pub struct Initial {
    pub dcid: Vec<u8>,
    scid: Vec<u8>,
    plain: Vec<u8>,
}

/// UDP yükü geçerli bir istemci Initial'ı değilse `None`.
pub fn open_initial(datagram: &[u8]) -> Option<Initial> {
    let mut r = Reader { data: datagram, pos: 0 };
    let first = r.byte()?;
    let v = r.take(4)?;
    let version = u32::from_be_bytes([v[0], v[1], v[2], v[3]]);
    let initial_type = match version {
        V1 => 0xc0,
        V2 => 0xd0,
        _ => return None,
    };
    if first & 0xf0 != initial_type {
        return None;
    }
    let len = usize::from(r.byte()?);
    let dcid = r.take(len).filter(|_| len <= 20)?;
    let len = usize::from(r.byte()?);
    let scid = r.take(len).filter(|_| len <= 20)?;
    let token = r.varint()?;
    r.take(token)?;
    let length = r.varint()?;
    let pn_at = r.pos;
    let end = pn_at.checked_add(length)?;
    let sealed = datagram.get(..end)?;
    let sample = sealed.get(pn_at + 4..pn_at + 20)?;

    let keys = client_keys(version, dcid)?;
    let mut mask = aes::Block::clone_from_slice(sample);
    Aes128::new(&keys.hp.into()).encrypt_block(&mut mask);

    let pn_len = usize::from((first ^ mask[0]) & 0x03) + 1;
    let body_at = pn_at + pn_len;
    let mut header = sealed[..body_at].to_vec();
    header[0] ^= mask[0] & 0x0f;
    let mut nonce = keys.iv;
    for i in 0..pn_len {
        header[pn_at + i] ^= mask[1 + i];
        nonce[12 - pn_len + i] ^= header[pn_at + i];
    }
    let plain = Aes128Gcm::new(&keys.key.into())
        .decrypt(Nonce::from_slice(&nonce), Payload { msg: &sealed[body_at..], aad: &header })
        .ok()?;
    Some(Initial { dcid: dcid.to_vec(), scid: scid.to_vec(), plain })
}

impl Initial {
    /// Ortak sürüm olmadığını bildiren yanıt (RFC 9000 §17.2.1). İstemci bağlantıyı
    /// hemen bırakır (§6.2); tarayıcılar bu durumda TCP'ye geçer.
    pub fn version_negotiation(&self) -> Vec<u8> {
        let mut p = vec![0xc0, 0, 0, 0, 0];
        for id in [&self.scid, &self.dcid] {
            p.push(id.len() as u8);
            p.extend_from_slice(id);
        }
        // Ayrılmış, hiç kullanılmayacak bir sürüm (§15).
        p.extend_from_slice(&[0x1a, 0x2a, 0x3a, 0x4a]);
        p
    }

    /// CRYPTO çerçevelerini gezer. Initial'da izinli olmayan çerçevede durur.
    fn for_each_crypto(&self, mut f: impl FnMut(usize, &[u8])) -> Option<()> {
        let mut r = Reader { data: &self.plain, pos: 0 };
        while r.pos < r.data.len() {
            match r.varint()? {
                0 | 1 => {} // PADDING, PING
                kind @ (2 | 3) => {
                    r.varint()?;
                    r.varint()?;
                    let ranges = r.varint()?;
                    r.varint()?;
                    for _ in 0..ranges {
                        r.varint()?;
                        r.varint()?;
                    }
                    if kind == 3 {
                        for _ in 0..3 {
                            r.varint()?;
                        }
                    }
                }
                6 => {
                    let (offset, len) = (r.varint()?, r.varint()?);
                    f(offset, r.take(len)?);
                }
                _ => return None,
            }
        }
        Some(())
    }
}

/// Tarayıcılar ClientHello'yu birkaç çerçeveye ve pakete, karışık sırayla
/// dağıtabilir. Bu yapı aynı bağlantının parçalarını birleştirir.
#[derive(Debug, Default)]
pub struct HelloAssembler {
    data: Vec<u8>,
    have: Vec<bool>,
}

impl HelloAssembler {
    /// Alan adı bulunduysa `Ok(Some(ad))`, ClientHello'da ad yoksa `Ok(None)`.
    /// `Err(Truncated)`: sonraki paket gerekli.
    pub fn push(&mut self, initial: &Initial) -> Result<Option<String>, TlsError> {
        initial.for_each_crypto(|offset, chunk| {
            let Some(end) = offset.checked_add(chunk.len()).filter(|&e| e <= MAX_HELLO) else {
                return;
            };
            if end > self.data.len() {
                self.data.resize(end, 0);
                self.have.resize(end, false);
            }
            self.data[offset..end].copy_from_slice(chunk);
            self.have[offset..end].fill(true);
        });
        let ready = self.have.iter().position(|h| !h).unwrap_or(self.have.len());
        let data = &self.data[..ready];
        let name = find_sni_in_handshake(data, 0)?;
        Ok(name.map(|r| data[r].iter().map(|b| char::from(*b)).collect()))
    }
}

/// Yalnızca testler için: verilen çerçevelerle geçerli bir Initial üretir.
#[doc(hidden)]
pub fn seal_initial(version: u32, dcid: &[u8], frames: &[u8]) -> Option<Vec<u8>> {
    let keys = client_keys(version, dcid)?;
    let mut header = vec![if version == V2 { 0xd0 } else { 0xc0 }];
    header.extend_from_slice(&version.to_be_bytes());
    header.push(dcid.len() as u8);
    header.extend_from_slice(dcid);
    header.extend_from_slice(&[0, 0]); // boş kaynak kimliği ve token
    let length = 1 + frames.len() + 16;
    header.extend_from_slice(&(0x4000 | length as u16).to_be_bytes());
    let pn_at = header.len();
    header.push(0); // paket numarası 0: nonce = iv
    let sealed = Aes128Gcm::new(&keys.key.into())
        .encrypt(Nonce::from_slice(&keys.iv), Payload { msg: frames, aad: &header })
        .ok()?;
    let mut out = header;
    out.extend_from_slice(&sealed);
    let mut mask = aes::Block::clone_from_slice(out.get(pn_at + 4..pn_at + 20)?);
    Aes128::new(&keys.hp.into()).encrypt_block(&mut mask);
    out[0] ^= mask[0] & 0x0f;
    out[pn_at] ^= mask[1];
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DCID: [u8; 8] = [0x83, 0x94, 0xc8, 0xf0, 0x3e, 0x51, 0x57, 0x08];

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    /// RFC 9001 Ek A.1 ve RFC 9369 Ek A.1'deki değerler.
    #[test]
    fn key_derivation_matches_the_rfcs() {
        let k = client_keys(V1, &DCID).unwrap();
        assert_eq!(hex(&k.key), "1f369613dd76d5467730efcbe3b1a22d");
        assert_eq!(hex(&k.iv), "fa044b2f42a3fd3b46fb255c");
        assert_eq!(hex(&k.hp), "9f50449e04a0e810283a1e9933adedd2");
        let k = client_keys(V2, &DCID).unwrap();
        assert_eq!(hex(&k.key), "8b1a0bc121284290a29e0971b5cd045d");
        assert_eq!(hex(&k.iv), "91f73e2351d8fa91660e909f");
        assert_eq!(hex(&k.hp), "45b95e15235d6f45a6b19cbcb0294ba9");
    }

    #[test]
    fn tampered_packet_is_rejected() {
        let good = seal_initial(V1, &DCID, &[0; 64]).unwrap();
        assert!(open_initial(&good).is_some());
        for i in 0..good.len() {
            let mut bad = good.clone();
            bad[i] ^= 0x10;
            assert!(open_initial(&bad).is_none(), "bayt {i}");
        }
    }
}
