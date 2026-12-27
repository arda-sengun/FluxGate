#![no_main]
//! Girdi hem ham paket hem de çerçeve olarak denenir. Şifre çözmeyi aşıp çerçeve ayrıştırıcısına ulaşması için önce mühürlenir.
extern crate mydpi_fuzz;
use libfuzzer_sys::fuzz_target;
use mydpi_core::quic::{open_initial, seal_initial, HelloAssembler};

fuzz_target!(|data: &[u8]| {
    let _ = open_initial(data);
    let frames = &data[..data.len().min(8000)];
    if let Some(i) = seal_initial(1, &[1; 8], frames).and_then(|p| open_initial(&p)) {
        assert!(i.version_negotiation().len() >= 11);
        let mut asm = HelloAssembler::default();
        let _ = asm.push(&i);
        let _ = asm.push(&i);
    }
});
