use windows_sys::Win32::Foundation::NO_ERROR;
use windows_sys::Win32::NetworkManagement::IpHelper::GetNetworkConnectivityHint;
use windows_sys::Win32::Networking::WinSock::{
    NetworkConnectivityLevelHintLocalAccess, NetworkConnectivityLevelHintNone,
    NL_NETWORK_CONNECTIVITY_HINT,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Connectivity {
    /// Hiçbir ağa bağlı değil.
    None,
    /// Modeme ulaşılıyor, internete ulaşılamıyor.
    Local,
    /// İnternet var ya da Windows sınırlı/bilinmiyor diyor.
    Internet,
}

/// Windows'un bağlantı hakkındaki kanısı; sorulamazsa `None`. Paket göndermez.
///
/// `GetBestInterface` burada işe yaramıyor: Wi-Fi koptuğunda da eski arayüzü döndürüyor.
/// Windows 10 2004 ve sonrası ister.
pub fn connectivity() -> Option<Connectivity> {
    let mut hint = NL_NETWORK_CONNECTIVITY_HINT::default();
    // SAFETY: çıktı işaretçisi geçerli.
    if unsafe { GetNetworkConnectivityHint(&mut hint) } != NO_ERROR {
        return None;
    }
    #[allow(non_upper_case_globals)]
    Some(match hint.ConnectivityLevel {
        NetworkConnectivityLevelHintNone => Connectivity::None,
        NetworkConnectivityLevelHintLocalAccess => Connectivity::Local,
        _ => Connectivity::Internet,
    })
}
