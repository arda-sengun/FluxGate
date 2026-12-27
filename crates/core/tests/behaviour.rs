mod common;
use common::*;
use mydpi_core::decoy::{decoy, hops, Fault};
use mydpi_core::packet::{tcp_reset, udp_reply, Packet, PacketError};
use mydpi_core::quic::{open_initial, seal_initial, HelloAssembler};
use mydpi_core::split::split_tcp;
use mydpi_core::tls::{find_sni, TlsError};
use mydpi_core::{checksum, dns};

fn checksums_ok(raw: &[u8]) -> bool {
    let p = Packet::parse(raw).unwrap();
    let head = if p.is_v6() { 40 } else { 20 };
    (p.is_v6() || checksum::ipv4_header(&raw[..20]) == 0)
        && checksum::transport(p.src, p.dst, p.proto, &raw[head..]) == 0
}

#[test]
fn finds_the_name() {
    let h = hello(Some("discord.com"), 40);
    let r = find_sni(&h).unwrap().unwrap();
    assert_eq!(&h[r], b"discord.com");
    assert_eq!(find_sni(&hello(None, 40)), Ok(None));
    assert_eq!(find_sni(b"GET / HTTP/1.1"), Err(TlsError::NotClientHello));
}

#[test]
fn every_prefix_is_truncated_until_the_name_is_complete() {
    let h = hello(Some("discord.com"), 1200);
    let end = find_sni(&h).unwrap().unwrap().end;
    for n in 0..end {
        assert_eq!(find_sni(&h[..n]), Err(TlsError::Truncated), "{n}");
    }
    assert!(find_sni(&h[..end]).unwrap().is_some());
}

#[test]
fn hello_continuing_in_a_second_record_is_truncated() {
    let mut h = hello(Some("discord.com"), 40);
    h[3..5].copy_from_slice(&50u16.to_be_bytes());
    assert_eq!(find_sni(&h), Err(TlsError::Truncated));
}

#[test]
fn split_keeps_the_stream_and_fixes_headers() {
    let h = hello(Some("discord.com"), 40);
    let cut = find_sni(&h).unwrap().unwrap().start + 3;
    for v6 in [false, true] {
        // Sıra numarası sarmasını da kapsar.
        let raw = tcp(v6, u32::MAX - 5, 0x18 | 0x80, &h);
        let parts = split_tcp(&Packet::parse(&raw).unwrap(), &[cut]).unwrap();
        assert_eq!(parts.len(), 2);
        assert!(parts.iter().all(|p| checksums_ok(p)));
        let p: Vec<_> = parts.iter().map(|p| Packet::parse(p).unwrap()).collect();
        assert_eq!([p[0].payload(), p[1].payload()].concat(), h);
        let (a, b) = (p[0].tcp.unwrap(), p[1].tcp.unwrap());
        assert_eq!(a.seq, u32::MAX - 5);
        assert_eq!(b.seq, a.seq.wrapping_add(cut as u32));
        assert_eq!((a.flags, b.flags), (0x10 | 0x80, 0x18));
        assert_eq!(find_sni(p[0].payload()), Err(TlsError::Truncated));
    }
}

#[test]
fn split_refuses_syn_and_useless_cuts() {
    let raw = tcp(false, 1, 0x02, b"abc");
    assert!(split_tcp(&Packet::parse(&raw).unwrap(), &[1]).is_none());
    let raw = tcp(false, 1, 0x18, b"abc");
    let p = Packet::parse(&raw).unwrap();
    assert!(split_tcp(&p, &[]).is_none());
    assert!(split_tcp(&p, &[0, 3, 99]).is_none());
    assert_eq!(split_tcp(&p, &[2, 1, 2]).unwrap().len(), 3);
}

#[test]
fn oversized_packet_is_cut_below_the_mtu() {
    let raw = tcp(true, 1, 0x18, &hello(Some("discord.com"), 4000));
    let parts = split_tcp(&Packet::parse(&raw).unwrap(), &[10]).unwrap();
    assert!(parts.iter().all(|p| p.len() <= 1280));
}

#[test]
fn malformed_ip_packets() {
    let raw = tcp(false, 1, 0x18, b"x");
    assert_eq!(Packet::parse(&[]).unwrap_err(), PacketError::Truncated);
    assert_eq!(Packet::parse(&raw[..30]).unwrap_err(), PacketError::Truncated);
    let mut frag = raw.clone();
    frag[6] = 0x20;
    assert_eq!(Packet::parse(&frag).unwrap_err(), PacketError::Fragment);
    let mut short = raw.clone();
    short[0] = 0x44;
    assert_eq!(Packet::parse(&short).unwrap_err(), PacketError::Malformed);
    let mut padded = raw.clone();
    padded.extend_from_slice(&[0; 6]);
    assert_eq!(Packet::parse(&padded).unwrap().payload(), b"x");
}

#[test]
fn ipv6_extension_headers_are_skipped() {
    let plain = tcp(true, 1, 0x18, b"hi");
    let mut raw = plain[..40].to_vec();
    raw[6] = 60;
    raw[4..6].copy_from_slice(&((plain.len() - 40 + 8) as u16).to_be_bytes());
    raw.extend_from_slice(&[6, 0, 1, 4, 0, 0, 0, 0]);
    raw.extend_from_slice(&plain[40..]);
    assert_eq!(Packet::parse(&raw).unwrap().payload(), b"hi");
}

#[test]
fn reset_refuses_exactly_the_connection_request() {
    for v6 in [false, true] {
        // Son sıra numarası başa döner; ECN bayrakları isteği değiştirmez.
        for (seq, flags, payload, ack) in
            [(7, 0x02, &b""[..], 8), (u32::MAX, 0xc2, b"", 0), (7, 0x02, b"abc", 11)]
        {
            let raw = tcp(v6, seq, flags, payload);
            let syn = Packet::parse(&raw).unwrap();
            let reset = tcp_reset(&syn).unwrap();
            assert!(checksums_ok(&reset));
            let r = Packet::parse(&reset).unwrap();
            assert_eq!((r.src, r.src_port), (syn.dst, syn.dst_port));
            assert_eq!((r.dst, r.dst_port), (syn.src, syn.src_port));
            let t = r.tcp.unwrap();
            assert_eq!((t.seq, t.ack, t.flags), (0, ack, 0x14));
            assert!(r.payload().is_empty());
        }
        for flags in [0x12, 0x10, 0x18, 0x04, 0x06, 0x03, 0x00] {
            let raw = tcp(v6, 7, flags, b"");
            assert!(tcp_reset(&Packet::parse(&raw).unwrap()).is_none(), "{flags:#x}");
        }
        assert!(tcp_reset(&Packet::parse(&udp(v6, 443, b"x")).unwrap()).is_none());
    }
}

#[test]
fn dns_reply_packet() {
    let q = dns::build_query(9, "discord.com", dns::HTTPS).unwrap();
    for v6 in [false, true] {
        let raw = udp(v6, 53, &q);
        let query = Packet::parse(&raw).unwrap();
        let reply = udp_reply(&query, &dns::empty_reply(&q, dns::NOERROR).unwrap()).unwrap();
        assert!(checksums_ok(&reply));
        let r = Packet::parse(&reply).unwrap();
        assert_eq!((r.src, r.dst), (query.dst, query.src));
        assert_eq!((r.src_port, r.dst_port), (53, query.src_port));
    }
}

#[test]
fn quic_name_spread_over_shuffled_frames_and_packets() {
    let hs = handshake(Some("discord.com"), 1200);
    let dcid = [7; 8];
    for version in [1, 0x6b33_43cf] {
        let first = [crypto(100, &hs[100..700]), vec![0, 1], crypto(0, &hs[..100])].concat();
        let second = crypto(700, &hs[700..]);
        let mut asm = HelloAssembler::default();
        let a = open_initial(&seal_initial(version, &dcid, &first).unwrap()).unwrap();
        assert_eq!(a.dcid, dcid);
        assert_eq!(asm.push(&a), Err(TlsError::Truncated));
        let b = open_initial(&seal_initial(version, &dcid, &second).unwrap()).unwrap();
        assert_eq!(asm.push(&b), Ok(Some("discord.com".into())));
    }
}

#[test]
fn version_negotiation_answers_the_same_connection() {
    let i = open_initial(&seal_initial(1, &[7; 8], &[0; 1200]).unwrap()).unwrap();
    let vn = i.version_negotiation();
    assert_eq!(vn[0] & 0x80, 0x80);
    assert_eq!(vn[1..5], [0; 4]);
    assert_eq!(vn[5], 0, "istemcinin kaynak kimliği boştu");
    assert_eq!(vn[6..15], [8, 7, 7, 7, 7, 7, 7, 7, 7]);
    // Tek önerilen sürüm ayrılmış türden (0x?a?a?a?a): hiçbir istemci kullanmaz.
    assert!(vn.len() == 19 && vn[15..].iter().all(|b| b & 0x0f == 0x0a));
}

/// Üç kusurun her biri paketi sunucu için geçersiz kılmalı, gerisi sağlam kalmalı.
#[test]
fn decoy_looks_real_but_cannot_be_accepted() {
    let secret = hello(Some("discord.com"), 300);
    for v6 in [false, true] {
        let raw = tcp(v6, 7, 0x18, &secret);
        let real = Packet::parse(&raw).unwrap();
        let ttl = if v6 { 7 } else { 8 };
        for fault in [Fault::OldSequence, Fault::BadChecksum, Fault::Ttl(5)] {
            let fake = decoy(&real, fault).unwrap();
            let p = Packet::parse(&fake).unwrap();
            assert_eq!((p.src, p.src_port, p.dst, p.dst_port), (real.src, 0xc000, real.dst, 443));
            assert_eq!(p.payload().len(), secret.len());
            let name = find_sni(p.payload()).unwrap().unwrap();
            assert_eq!(&p.payload()[name], b"www.google.com");
            assert!(!fake.windows(7).any(|w| w == b"discord"));
            assert_eq!(checksums_ok(&fake), fault != Fault::BadChecksum);
            assert_eq!(fake[ttl] == raw[ttl], !matches!(fault, Fault::Ttl(_)));
            let distance = real.tcp.unwrap().seq.wrapping_sub(p.tcp.unwrap().seq);
            match fault {
                Fault::OldSequence => assert!(distance as usize > p.payload().len()),
                _ => assert_eq!(distance, 0),
            }
        }
    }
}

#[test]
fn decoy_is_only_made_for_an_ordinary_hello() {
    let h = hello(Some("discord.com"), 300);
    for flags in [0x02, 0x14, 0x19] {
        let raw = tcp(false, 1, flags, &h);
        assert_eq!(decoy(&Packet::parse(&raw).unwrap(), Fault::OldSequence), None);
    }
    let raw = tcp(false, 1, 0x18, b"kisa");
    assert_eq!(decoy(&Packet::parse(&raw).unwrap(), Fault::OldSequence), None);
    let raw = tcp(true, 1, 0x18, &hello(Some("discord.com"), 4000));
    assert!(decoy(&Packet::parse(&raw).unwrap(), Fault::OldSequence).unwrap().len() <= 1280);
}

#[test]
fn distance_comes_from_the_nearest_starting_ttl() {
    for (ttl, expected) in [(64, 0), (55, 9), (128, 0), (113, 15), (255, 0), (240, 15), (65, 63)] {
        let mut raw = tcp(false, 1, 0x12, &[]);
        raw[8] = ttl;
        assert_eq!(hops(&Packet::parse(&raw).unwrap()), expected, "{ttl}");
    }
}
