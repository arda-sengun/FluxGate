//! Paket ayrıştırma ve bölme mantığı.
//!
//! Girdilerin tamamı ağdan gelir ve güvenilmezdir: hiçbir fonksiyon bozuk
//! veride panik yapmamalı. `tests/robustness.rs` ve `fuzz/` bunu sınar.
#![forbid(unsafe_code)]

pub mod apps;
pub mod checksum;
pub mod decoy;
pub mod dns;
pub mod hosts;
pub mod packet;
pub mod quic;
pub mod split;
pub mod tls;
