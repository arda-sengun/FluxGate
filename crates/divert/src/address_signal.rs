use std::io;
use std::net::Ipv4Addr;
use windows_sys::Win32::Foundation::NO_ERROR;
use windows_sys::Win32::NetworkManagement::IpHelper::{
    CreateUnicastIpAddressEntry, DeleteUnicastIpAddressEntry, GetBestInterface,
    InitializeUnicastIpAddressEntry, MIB_UNICASTIPADDRESS_ROW,
};
use windows_sys::Win32::Networking::WinSock::{IpDadStatePreferred, AF_INET};

/// Yerel arayüzde zaten bilgisayarın kendisine ait olan 127.0.0.0/8 içinden bir adres.
const SIGNAL: Ipv4Addr = Ipv4Addr::new(127, 83, 17, 5);
/// Silmeden önce ölürsek adres bu kadar saniye sonra kendiliğinden düşsün.
const LIFETIME: u32 = 10;

/// Uygulamalara "ağ değişti" bildirimi gönderir.
///
/// Chromium tabanlı uygulamalar DNS yanıtlarını Windows'tan ayrı, kendi belleklerinde
/// tutar ve ancak bu bildirimle yeniler; yoksa motor açılmadan önce aldıkları sahte
/// adrese dakikalarca dönerler. Bildirim için yerel arayüze bir adres eklenip hemen
/// silinir; gerçek ağ arayüzlerine, yönlendirmeye ve DNS ayarına dokunulmaz.
/// Yönetici yetkisi ister.
pub fn signal_network_change() -> io::Result<()> {
    let row = signal_row()?;
    // Önceki bir çökmeden kalmış olabilir. Çoğunlukla yoktur ve Windows buna
    // ERROR_INVALID_PARAMETER der; gerçek bir sorun varsa ekleme de hata verir.
    let _ = remove(&row);
    // SAFETY: `row` ilklendirilmiş, geçerli bir yapıdır; çağrı onu yalnızca okur.
    checked(unsafe { CreateUnicastIpAddressEntry(&row) })?;
    remove(&row)
}

fn signal_row() -> io::Result<MIB_UNICASTIPADDRESS_ROW> {
    let mut index = 0u32;
    let loopback = u32::from_ne_bytes(Ipv4Addr::LOCALHOST.octets());
    // SAFETY: çıktı işaretçisi geçerli.
    checked(unsafe { GetBestInterface(loopback, &mut index) })?;
    // SAFETY: yapı yalnızca sayı ve bayt içerir, sıfır geçerlidir; ardından Windows ilklendirir.
    let mut row = unsafe {
        let mut row: MIB_UNICASTIPADDRESS_ROW = std::mem::zeroed();
        InitializeUnicastIpAddressEntry(&mut row);
        row
    };
    row.Address.Ipv4.sin_family = AF_INET;
    row.Address.Ipv4.sin_addr.S_un.S_addr = u32::from_ne_bytes(SIGNAL.octets());
    row.InterfaceIndex = index;
    row.OnLinkPrefixLength = 32;
    row.SkipAsSource = true;
    row.DadState = IpDadStatePreferred;
    row.ValidLifetime = LIFETIME;
    row.PreferredLifetime = LIFETIME;
    Ok(row)
}

fn remove(row: &MIB_UNICASTIPADDRESS_ROW) -> io::Result<()> {
    // SAFETY: `row` geçerli bir yapıdır; çağrı onu yalnızca okur.
    checked(unsafe { DeleteUnicastIpAddressEntry(row) })
}

fn checked(code: u32) -> io::Result<()> {
    match code {
        NO_ERROR => Ok(()),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn row_targets_only_the_loopback_interface() {
        let row = signal_row().unwrap();
        // SAFETY: adres az önce IPv4 olarak yazıldı.
        let (family, address) =
            unsafe { (row.Address.si_family, row.Address.Ipv4.sin_addr.S_un.S_addr) };
        assert_eq!(family, AF_INET);
        assert!(Ipv4Addr::from(address.to_ne_bytes()).is_loopback());
        assert_eq!(row.InterfaceIndex, 1, "Windows'ta yerel arayüz hep 1'dir");
        assert!(row.ValidLifetime <= 60, "çökmede geride kalmamalı");
    }

    /// Bildirim Windows'tan gerçekten çıkıyor mu? Yönetici yetkisi ister.
    #[test]
    #[ignore = "yönetici yetkisi ister"]
    fn signal_reaches_listeners() {
        use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
        use windows_sys::Win32::NetworkManagement::IpHelper::NotifyAddrChange;
        static SEEN: AtomicU32 = AtomicU32::new(0);
        std::thread::spawn(|| loop {
            // SAFETY: iki boş işaretçi, "değişiklik olana kadar bekle" demektir.
            if unsafe { NotifyAddrChange(std::ptr::null_mut(), std::ptr::null()) } != NO_ERROR {
                return;
            }
            SEEN.fetch_add(1, SeqCst);
        });
        std::thread::sleep(Duration::from_secs(1));
        for _ in 0..3 {
            SEEN.store(0, SeqCst);
            signal_network_change().unwrap();
            std::thread::sleep(Duration::from_secs(1));
            assert!(SEEN.load(SeqCst) > 0, "bildirim çıkmadı");
        }
        let row = signal_row().unwrap();
        assert!(remove(&row).is_err(), "adres geride kaldı");
        // Önceki bir çökmeden kalan adres yenisini engellememeli.
        // SAFETY: `row` geçerli bir yapıdır.
        checked(unsafe { CreateUnicastIpAddressEntry(&row) }).unwrap();
        signal_network_change().unwrap();
        assert!(remove(&row).is_err(), "eski adres geride kaldı");
    }
}
