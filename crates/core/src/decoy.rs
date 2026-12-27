//! Yanıltma paketi: gerçek ClientHello'dan önce giden, içinde zararsız bir site adı olan
//! sahte ClientHello. Yoldaki denetim cihazı onu gerçek sanabilir; sunucunun ise kabul
//! edemeyeceği bir kusuru vardır. Yöntem: Bock ve ark., "Geneva" (CCS 2019), §5.
use crate::packet::{finalize, Packet, TCP};

const FIN_SYN_RST_URG: u8 = 0x01 | 0x02 | 0x04 | 0x20;
const CWR: u8 = 0x80;
/// Sunucunun beklediğinden bu kadar geride: segment bütünüyle eski sayılır ve atılır
/// (RFC 9293 §3.10.7.4). En büyük yanıltma paketinden uzun olmalı.
const BEHIND: u32 = 10_000;
/// Her yolun MTU'suna sığar.
const MAX_LEN: usize = 1200;
const NAME: &[u8] = b"www.google.com";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// Sunucunun çoktan aldığı bir sıra numarası.
    OldSequence,
    /// Yanlış TCP sağlaması.
    BadChecksum,
    /// Sunucuya varmadan ömrü biten paket.
    Ttl(u8),
}

/// `hello` paketiyle aynı bağlantıya ait, aynı uzunlukta bir yanıltma paketi. Gerçek
/// paketin yükünden hiçbir şey taşımaz.
pub fn decoy(hello: &Packet<'_>, fault: Fault) -> Option<Vec<u8>> {
    let tcp = hello.tcp.filter(|t| t.flags & FIN_SYN_RST_URG == 0)?;
    let payload = harmless_hello(hello.payload().len().min(MAX_LEN))?;
    let mut out = hello.bytes()[..hello.payload].to_vec();
    out.extend_from_slice(&payload);
    let l4 = hello.l4;
    out[l4 + 13] &= !CWR;
    match fault {
        Fault::OldSequence => {
            let seq = tcp.seq.wrapping_sub(BEHIND);
            out[l4 + 4..l4 + 8].copy_from_slice(&seq.to_be_bytes());
        }
        Fault::Ttl(ttl) => out[if hello.is_v6() { 7 } else { 8 }] = ttl,
        Fault::BadChecksum => {}
    }
    finalize(&mut out, hello.src, hello.dst, TCP, l4);
    if fault == Fault::BadChecksum {
        out[l4 + 16] ^= 0x55;
    }
    Some(out)
}

/// Gelen bir paketin kaç yönlendirici geçtiği. Sistemler 64, 128 ya da 255 ile başlatır.
pub fn hops(packet: &Packet<'_>) -> u8 {
    let ttl = packet.bytes()[if packet.is_v6() { 7 } else { 8 }];
    let start = [64, 128, 255].into_iter().find(|s| *s >= ttl).unwrap_or(255);
    start - ttl
}

/// Tam `len` baytlık bir ClientHello; kısa kalan yer dolgu uzantısıyla (RFC 7685) dolar.
fn harmless_hello(len: usize) -> Option<Vec<u8>> {
    fn block(out: &mut Vec<u8>, kind: u16, body: &[u8]) {
        out.extend_from_slice(&kind.to_be_bytes());
        out.extend_from_slice(&(body.len() as u16).to_be_bytes());
        out.extend_from_slice(body);
    }
    let mut extensions = Vec::with_capacity(len);
    let name = NAME.len() as u16;
    let list = [&(name + 3).to_be_bytes()[..], &[0], &name.to_be_bytes(), NAME].concat();
    block(&mut extensions, 0, &list);
    block(&mut extensions, 10, &[0, 2, 0, 29]); // x25519
    block(&mut extensions, 13, &[0, 4, 4, 3, 8, 4]); // ECDSA ve RSA-PSS, SHA-256
    block(&mut extensions, 43, &[2, 3, 4]); // TLS 1.3
    let share = [&[0, 36, 0, 29, 0, 32][..], &[9; 32]].concat();
    block(&mut extensions, 51, &share);

    // Kayıt ve mesaj başlıkları, sürüm, rastgele, oturum, üç şifre takımı, sıkıştırma.
    const BEFORE: usize = 5 + 4 + 2 + 32 + 33 + 8 + 2 + 2;
    let padding = len.checked_sub(BEFORE + extensions.len() + 4)?;
    block(&mut extensions, 21, &vec![0; padding]);

    let mut out = Vec::with_capacity(len);
    out.extend_from_slice(&[0x16, 3, 1]);
    out.extend_from_slice(&((len - 5) as u16).to_be_bytes());
    out.extend_from_slice(&[1, 0]);
    out.extend_from_slice(&((len - 9) as u16).to_be_bytes());
    out.extend_from_slice(&[3, 3]);
    out.extend_from_slice(&[7; 32]);
    out.push(32);
    out.extend_from_slice(&[5; 32]);
    out.extend_from_slice(&[0, 6, 0x13, 1, 0x13, 2, 0x13, 3, 1, 0]);
    out.extend_from_slice(&(extensions.len() as u16).to_be_bytes());
    out.extend_from_slice(&extensions);
    Some(out)
}
