//! Bozuk paketlerle dayanıklılık: rastgele baytlar ve geçerli paketlerin
//! bozulmuş halleri. Kapsam güdümlü sürüm `fuzz/` altında.
mod common;
use common::*;
use mydpi_core::decoy::{decoy, hops, Fault};
use mydpi_core::packet::{tcp_reset, udp_reply, Packet};
use mydpi_core::quic::{open_initial, seal_initial, HelloAssembler};
use mydpi_core::split::split_tcp;
use mydpi_core::{dns, tls};
use proptest::prelude::*;

fn exercise(data: &[u8], cuts: &[usize]) {
    let _ = tls::find_sni(data);
    let _ = tls::find_sni_in_handshake(data, 0);
    let _ = dns::parse_query(data);
    let _ = dns::empty_reply(data, dns::SERVFAIL);
    let _ = dns::match_reply(data, data.to_vec());
    let _ = dns::addresses(data);
    let _ = dns::rcode(data);
    let mut capped = data.to_vec();
    dns::cap_ttl(&mut capped, 30);
    assert!(dns::min_ttl(&capped).is_none_or(|ttl| ttl <= 30));
    let _ = dns::failed_like(data);
    let _ = dns::answer_like(data, data.to_vec());
    if let Some(i) = open_initial(data) {
        let _ = HelloAssembler::default().push(&i);
    }
    if let Ok(p) = Packet::parse(data) {
        let _ = tls::find_sni(p.payload());
        if let Some(parts) = split_tcp(&p, cuts) {
            let joined: Vec<u8> =
                parts.iter().flat_map(|x| Packet::parse(x).unwrap().payload().to_vec()).collect();
            assert_eq!(joined, p.payload());
        }
        let _ = hops(&p);
        for fault in [Fault::OldSequence, Fault::BadChecksum, Fault::Ttl(4)] {
            if let Some(d) = decoy(&p, fault) {
                assert!(Packet::parse(&d).unwrap().payload().len() <= p.payload().len());
            }
        }
        if let Some(r) = tcp_reset(&p) {
            let r = Packet::parse(&r).unwrap();
            assert_eq!((r.dst, r.dst_port, r.tcp.unwrap().flags), (p.src, p.src_port, 0x14));
        }
        if let Some(r) = udp_reply(&p, p.payload()) {
            assert_eq!(Packet::parse(&r).unwrap().payload(), p.payload());
        }
    }
}

fn seeds() -> Vec<Vec<u8>> {
    let h = hello(Some("discord.com"), 60);
    let q = dns::build_query(1, "discord.com", 1).unwrap();
    let mut answer = q.clone();
    answer[2] = 0x81;
    answer[7] = 1;
    answer.extend_from_slice(&[0xc0, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 1, 2, 3, 4]);
    let quic = seal_initial(1, &[1; 8], &crypto(0, &handshake(Some("discord.com"), 60))).unwrap();
    vec![
        tcp(false, 1, 0x18, &h),
        tcp(true, 1, 0x18, &h),
        tcp(false, 1, 0x02, &[]),
        tcp(true, 1, 0xc2, &[]),
        udp(false, 53, &q),
        udp(true, 443, &quic),
        h,
        handshake(Some("a.b"), 0),
        q,
        answer,
        quic,
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(20_000))]

    #[test]
    fn random_bytes_never_panic(
        data in proptest::collection::vec(any::<u8>(), 0..300),
        cuts in proptest::collection::vec(0usize..300, 0..5),
    ) {
        exercise(&data, &cuts);
    }

    #[test]
    fn damaged_packets_never_panic(
        seed in proptest::sample::select(seeds()),
        edits in proptest::collection::vec((any::<proptest::sample::Index>(), any::<u8>()), 1..6),
        keep in any::<proptest::sample::Index>(),
        cut_tail in any::<bool>(),
        cuts in proptest::collection::vec(0usize..300, 0..5),
    ) {
        let mut data = seed;
        for (at, value) in edits {
            let i = at.index(data.len());
            data[i] = value;
        }
        if cut_tail {
            data.truncate(keep.index(data.len()));
        }
        exercise(&data, &cuts);
    }

    /// Her kesimde, IPv4 ve IPv6'da bayt akışı aynı kalır ve segmentler bitişiktir.
    #[test]
    fn split_is_lossless(
        payload in proptest::collection::vec(any::<u8>(), 1..3000),
        cuts in proptest::collection::vec(0usize..3000, 0..6),
        seq in any::<u32>(),
        v6 in any::<bool>(),
    ) {
        let raw = tcp(v6, seq, 0x18, &payload);
        if let Some(parts) = split_tcp(&Packet::parse(&raw).unwrap(), &cuts) {
            let mut next = seq;
            let mut joined = Vec::new();
            for part in &parts {
                let p = Packet::parse(part).unwrap();
                prop_assert_eq!(p.tcp.unwrap().seq, next);
                prop_assert!(!p.payload().is_empty());
                next = next.wrapping_add(p.payload().len() as u32);
                joined.extend_from_slice(p.payload());
            }
            prop_assert_eq!(joined, payload);
        }
    }
}
