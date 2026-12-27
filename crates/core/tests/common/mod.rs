#![allow(dead_code)]
//! Elle kurulan, gerçekçi test paketleri.

fn block(len_bytes: usize, body: &[u8]) -> Vec<u8> {
    let mut v = (body.len() as u32).to_be_bytes()[4 - len_bytes..].to_vec();
    v.extend_from_slice(body);
    v
}

fn ext(kind: u16, body: &[u8]) -> Vec<u8> {
    [kind.to_be_bytes().to_vec(), block(2, body)].concat()
}

/// `pad`: SNI'dan önce gelen, büyük anahtar paylaşımını taklit eden uzantının boyu.
pub fn handshake(sni: Option<&str>, pad: usize) -> Vec<u8> {
    let mut exts = ext(0x0033, &vec![0xaa; pad]);
    if let Some(name) = sni {
        let entry = [vec![0], block(2, name.as_bytes())].concat();
        exts.extend(ext(0, &block(2, &entry)));
    }
    exts.extend(ext(0x002b, &[2, 3, 4]));
    let body = [
        vec![3, 3],
        vec![0x11; 32],
        block(1, &[0x22; 32]),
        block(2, &[0x13, 1, 0x13, 2]),
        block(1, &[0]),
        block(2, &exts),
    ]
    .concat();
    [vec![1], block(3, &body)].concat()
}

pub fn hello(sni: Option<&str>, pad: usize) -> Vec<u8> {
    [vec![0x16, 3, 1], block(2, &handshake(sni, pad))].concat()
}

pub fn ip(v6: bool, proto: u8, l4: &[u8]) -> Vec<u8> {
    let mut p;
    if v6 {
        p = vec![0x60, 0, 0, 0];
        p.extend_from_slice(&(l4.len() as u16).to_be_bytes());
        p.extend_from_slice(&[proto, 64]);
        p.extend_from_slice(&[0x20, 1, 0xd, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
        p.extend_from_slice(&[0x20, 1, 0xd, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2]);
    } else {
        p = vec![0x45, 0];
        p.extend_from_slice(&(20 + l4.len() as u16).to_be_bytes());
        p.extend_from_slice(&[0xff, 0xff, 0x40, 0, 128, proto, 0, 0]);
        p.extend_from_slice(&[192, 0, 2, 1, 198, 51, 100, 2]);
    }
    p.extend_from_slice(l4);
    p
}

/// 12 baytlık zaman damgası seçeneği taşıyan bir TCP segmenti.
pub fn tcp(v6: bool, seq: u32, flags: u8, payload: &[u8]) -> Vec<u8> {
    let mut t = vec![0xc0, 0, 0x01, 0xbb];
    t.extend_from_slice(&seq.to_be_bytes());
    t.extend_from_slice(&[0, 0, 0, 9, 0x80, flags, 0xff, 0xff, 0, 0, 0, 0]);
    t.extend_from_slice(&[1, 1, 8, 10, 1, 2, 3, 4, 5, 6, 7, 8]);
    t.extend_from_slice(payload);
    ip(v6, 6, &t)
}

pub fn udp(v6: bool, dst_port: u16, payload: &[u8]) -> Vec<u8> {
    let mut u = vec![0xd0, 0];
    u.extend_from_slice(&dst_port.to_be_bytes());
    u.extend_from_slice(&(8 + payload.len() as u16).to_be_bytes());
    u.extend_from_slice(&[0, 0]);
    u.extend_from_slice(payload);
    ip(v6, 17, &u)
}

pub fn crypto(offset: u16, data: &[u8]) -> Vec<u8> {
    let mut f = vec![6];
    f.extend_from_slice(&(0x4000 | offset).to_be_bytes());
    f.extend_from_slice(&(0x4000 | data.len() as u16).to_be_bytes());
    f.extend_from_slice(data);
    f
}
