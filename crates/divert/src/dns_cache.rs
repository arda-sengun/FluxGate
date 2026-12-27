use windows_sys::core::{s, w};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};

/// Eski (sahte ya da bizden kalan) yanıtlar Windows'un önbelleğinde kalmasın.
///
/// `ipconfig /flushdns` de bu işlevi çağırır; süreç başlatmamak için doğrudan
/// kullanıyoruz. Belgelenmediğinden, yoksa sessizce vazgeçilir: kayıtlar zaten
/// kısa sürede kendiliğinden düşer.
pub fn flush_dns_cache() -> bool {
    // SAFETY: yalnızca System32'den yüklenir; işlev argüman almaz, BOOL döndürür.
    unsafe {
        let module =
            LoadLibraryExW(w!("dnsapi.dll"), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if module.is_null() {
            return false;
        }
        let Some(raw) = GetProcAddress(module, s!("DnsFlushResolverCache")) else { return false };
        let flush: unsafe extern "system" fn() -> i32 = std::mem::transmute(raw);
        flush() != 0
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn is_available() {
        assert!(super::flush_dns_cache());
    }
}
