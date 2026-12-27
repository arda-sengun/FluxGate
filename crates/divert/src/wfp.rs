//! Windows filtre motorunda (WFP) kalan WinDivert filtreleri.
use std::io;
use windows_sys::core::PCWSTR;
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::NetworkManagement::WindowsFilteringPlatform::{
    FwpmEngineClose0, FwpmEngineOpen0, FwpmFilterCreateEnumHandle0, FwpmFilterDestroyEnumHandle0,
    FwpmFilterEnum0, FwpmFreeMemory0, FWPM_FILTER0,
};

const RPC_C_AUTHN_WINNT: u32 = 10;
const PAGE: u32 = 256;

struct Engine(HANDLE);

impl Drop for Engine {
    fn drop(&mut self) {
        // SAFETY: tutamaç yalnızca burada kapatılır.
        unsafe { FwpmEngineClose0(self.0) };
    }
}

fn checked(code: u32) -> io::Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code as i32))
    }
}

/// WinDivert'in eklediği ve henüz kalkmamış filtrelerin sayısı.
///
/// Süreç ölünce bunları sürücü değil Windows kaldırır, yani biraz sonra.
pub fn windivert_filters() -> io::Result<usize> {
    let mut raw: HANDLE = std::ptr::null_mut();
    // SAFETY: boş işaretçiler belgede "varsayılan" demektir; çıktı işaretçisi geçerli.
    checked(unsafe {
        FwpmEngineOpen0(
            std::ptr::null(),
            RPC_C_AUTHN_WINNT,
            std::ptr::null(),
            std::ptr::null(),
            &mut raw,
        )
    })?;
    let engine = Engine(raw);
    let mut list: HANDLE = std::ptr::null_mut();
    // SAFETY: motor tutamacı açık; boş şablon "hepsi" demektir.
    checked(unsafe { FwpmFilterCreateEnumHandle0(engine.0, std::ptr::null(), &mut list) })?;
    let found = count(&engine, list);
    // SAFETY: `list` bu motorda açıldı ve bir kez kapatılıyor.
    unsafe { FwpmFilterDestroyEnumHandle0(engine.0, list) };
    found
}

fn count(engine: &Engine, list: HANDLE) -> io::Result<usize> {
    let mut found = 0;
    loop {
        let (mut page, mut got) = (std::ptr::null_mut::<*mut FWPM_FILTER0>(), 0u32);
        // SAFETY: tutamaçlar açık, çıktı işaretçileri geçerli.
        checked(unsafe { FwpmFilterEnum0(engine.0, list, PAGE, &mut page, &mut got) })?;
        if !page.is_null() {
            // SAFETY: Windows `got` tane geçerli filtre işaretçisi verdi; ad sıfırla
            // biter. Bellek, okuma bittikten sonra bir kez geri veriliyor.
            unsafe {
                let filters = std::slice::from_raw_parts(page, got as usize);
                found += filters.iter().filter(|f| is_windivert((***f).displayData.name)).count();
                FwpmFreeMemory0((&raw mut page).cast());
            }
        }
        if got < PAGE {
            return Ok(found);
        }
    }
}

/// # Safety
/// `name` boş ya da sıfırla biten geçerli bir metin olmalı.
unsafe fn is_windivert(name: PCWSTR) -> bool {
    // Karşılaştırma ilk farkta, en geç metnin sonunda durur.
    !name.is_null()
        && "WinDivert".encode_utf16().enumerate().all(|(i, c)| unsafe { *name.add(i) } == c)
}
