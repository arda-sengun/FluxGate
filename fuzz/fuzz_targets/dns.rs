#![no_main]
extern crate mydpi_fuzz;
use libfuzzer_sys::fuzz_target;
use mydpi_core::dns;

fuzz_target!(|data: &[u8]| {
    let _ = dns::addresses(data);
    let _ = dns::rcode(data);
    let mut capped = data.to_vec();
    dns::cap_ttl(&mut capped, 30);
    assert_eq!(capped.len(), data.len());
    assert!(dns::min_ttl(&capped).is_none_or(|ttl| ttl <= 30));
    if let Some(r) = dns::failed_like(data) {
        assert!(dns::answer_like(data, r).is_some());
    }
    if let Some(r) = dns::empty_reply(data, dns::SERVFAIL) {
        assert!(dns::match_reply(data, r).is_some());
    }
});
