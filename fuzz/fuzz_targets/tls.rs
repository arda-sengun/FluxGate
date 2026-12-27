#![no_main]
extern crate mydpi_fuzz;
use libfuzzer_sys::fuzz_target;
use mydpi_core::tls;

fuzz_target!(|data: &[u8]| {
    if let Ok(Some(r)) = tls::find_sni(data) {
        assert!(!data[r].is_empty());
    }
    if let Ok(Some(r)) = tls::find_sni_in_handshake(data, 0) {
        assert!(!data[r].is_empty());
    }
});
