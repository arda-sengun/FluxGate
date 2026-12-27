#![no_main]
extern crate mydpi_fuzz;
use libfuzzer_sys::fuzz_target;
use mydpi_core::{
    decoy::{decoy, hops, Fault},
    packet::{udp_reply, Packet},
    split::split_tcp,
};

fuzz_target!(|input: (u16, u16, &[u8])| {
    let (a, b, data) = input;
    let Ok(p) = Packet::parse(data) else { return };
    if let Some(parts) = split_tcp(&p, &[a.into(), b.into()]) {
        let joined: Vec<u8> =
            parts.iter().flat_map(|x| Packet::parse(x).unwrap().payload().to_vec()).collect();
        assert_eq!(joined, p.payload());
    }
    let _ = hops(&p);
    for fault in [Fault::OldSequence, Fault::BadChecksum, Fault::Ttl(a as u8)] {
        if let Some(d) = decoy(&p, fault) {
            assert!(Packet::parse(&d).unwrap().payload().len() <= p.payload().len());
        }
    }
    if let Some(r) = udp_reply(&p, p.payload()) {
        assert_eq!(Packet::parse(&r).unwrap().payload(), p.payload());
    }
});
