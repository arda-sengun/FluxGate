//! Fuzz hedefleri için geçerli başlangıç paketleri yazar:
//! `cargo run -p mydpi-core --example fuzz_seeds -- fuzz/seeds`
#[path = "../tests/common/mod.rs"]
mod common;
use common::*;
use mydpi_core::{dns, quic::seal_initial};
use std::{fs, path::Path};

fn main() -> std::io::Result<()> {
    let root = std::env::args().nth(1).expect("hedef klasör");
    let save = |target: &str, name: &str, data: &[u8]| {
        let dir = Path::new(&root).join(target);
        fs::create_dir_all(&dir)?;
        fs::write(dir.join(name), data)
    };
    let hs = handshake(Some("discord.com"), 60);
    let h = hello(Some("discord.com"), 60);
    save("tls", "hello", &h)?;
    save("tls", "hello-no-sni", &hello(None, 60))?;
    save("tls", "handshake", &hs)?;

    // İlk 4 bayt: iki kesim yeri.
    let cut = |p: Vec<u8>| [vec![90, 0, 5, 0], p].concat();
    save("packet", "tcp4", &cut(tcp(false, 1, 0x18, &h)))?;
    save("packet", "tcp6", &cut(tcp(true, 1, 0x18, &h)))?;
    save("packet", "tcp4-large", &cut(tcp(false, 1, 0x18, &[7; 1800])))?;

    let q = dns::build_query(1, "discord.com", dns::A).unwrap();
    save("packet", "udp4", &cut(udp(false, 53, &q)))?;
    save("packet", "udp6", &cut(udp(true, 53, &q)))?;
    let mut answer = q.clone();
    answer[2] = 0x81;
    answer[7] = 2;
    answer.extend_from_slice(&[0xc0, 12, 0, 5, 0, 1, 0, 0, 0, 60, 0, 2, 0xc0, 12]);
    answer.extend_from_slice(&[0xc0, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 1, 2, 3, 4]);
    save("dns", "query", &q)?;
    save("dns", "answer", &answer)?;

    let frames = [crypto(50, &hs[50..]), vec![0, 1, 2, 0, 0, 0, 0], crypto(0, &hs[..50])].concat();
    save("quic", "frames", &frames)?;
    save("quic", "sealed-v1", &seal_initial(1, &[1; 8], &frames).unwrap())?;
    save("quic", "sealed-v2", &seal_initial(0x6b33_43cf, &[1; 8], &frames).unwrap())
}
