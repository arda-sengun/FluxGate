//! MSVC'de kapsam sayaçlarının sınır sembolleri ASan kütüphanesinden gelir.
//! ASan olmadan (`-s none`) derleyebilmek için onları burada tanımlıyoruz.
//! Bölüm adları LLVM'in Windows'ta ürettikleriyle aynı; bağlayıcı `$` sonrasını
//! alfabetik sıralar, böylece A başta, Z sonda kalır.
//! Ayrı kütüphanede durmaları şart: ölçülen kodla aynı birimde adlar çakışır.
#![cfg(all(windows, target_env = "msvc"))]
#![allow(non_upper_case_globals)]

#[used]
#[unsafe(no_mangle)]
#[unsafe(link_section = ".SCOV$CA")]
static mut __start___sancov_cntrs: u64 = 0;
#[used]
#[unsafe(no_mangle)]
#[unsafe(link_section = ".SCOV$CZ")]
static mut __stop___sancov_cntrs: u8 = 0; // sayaçlar tek bayt: hizalama boşluğu kalmasın
#[used]
#[unsafe(no_mangle)]
#[unsafe(link_section = ".SCOVP$A")]
static __start___sancov_pcs: u64 = 0;
#[used]
#[unsafe(no_mangle)]
#[unsafe(link_section = ".SCOVP$Z")]
static __stop___sancov_pcs: u64 = 0;
