//! Bağlantıların ve süreçlerin sahipleri.
use std::collections::HashSet;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::time::Duration;
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_INSUFFICIENT_BUFFER, HANDLE, INVALID_HANDLE_VALUE, NO_ERROR,
};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, GetExtendedUdpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID,
    MIB_UDP6ROW_OWNER_PID, MIB_UDPROW_OWNER_PID, TCP_TABLE_OWNER_PID_CONNECTIONS,
    UDP_TABLE_OWNER_PID,
};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::ProcessStatus::K32EnumProcesses;
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
};

/// Dört tablo satırının da düz veri olduğunu işaretler.
///
/// # Safety
/// Yalnızca her bit deseni geçerli olan, 4 bayt hizalı türler için.
unsafe trait Row: Copy {}
// SAFETY: dördü de yalnızca `u32` ve `u8` dizilerinden oluşur.
unsafe impl Row for MIB_TCPROW_OWNER_PID {}
unsafe impl Row for MIB_TCP6ROW_OWNER_PID {}
unsafe impl Row for MIB_UDPROW_OWNER_PID {}
unsafe impl Row for MIB_UDP6ROW_OWNER_PID {}

/// `call(tablo, boyut)` ile bir IP Helper tablosunu okur.
fn table<R: Row>(call: impl Fn(*mut core::ffi::c_void, *mut u32) -> u32) -> Vec<R> {
    const { assert!(align_of::<R>() == 4) };
    let mut buf: Vec<u32> = vec![0; 4096];
    for _ in 0..5 {
        let mut size = (buf.len() * 4) as u32;
        match call(buf.as_mut_ptr().cast(), &mut size) {
            NO_ERROR => {
                let room = (buf.len() - 1) * 4 / size_of::<R>();
                let count = (buf[0] as usize).min(room);
                // SAFETY: satırlar sayıdan hemen sonra başlar, 4 bayt hizalıdır ve
                // `count` tamponun içinde kalacak biçimde sınırlandı; bkz. `Row`.
                return unsafe {
                    std::slice::from_raw_parts(buf.as_ptr().add(1).cast::<R>(), count).to_vec()
                };
            }
            // Okurken büyüyebilir, pay bırak.
            ERROR_INSUFFICIENT_BUFFER => buf.resize(size as usize / 4 + 1024, 0),
            _ => break,
        }
    }
    Vec::new()
}

fn port(raw: u32) -> u16 {
    u16::from_be(raw as u16)
}

fn v4(raw: u32) -> IpAddr {
    IpAddr::from(raw.to_ne_bytes())
}

pub fn tcp_owner(local: SocketAddr, remote: SocketAddr) -> Option<u32> {
    let family = u32::from(if local.is_ipv4() { AF_INET } else { AF_INET6 });
    // SAFETY: `table` işaretçileri geçerli bir tampondan ve boyutundan verir.
    let call = |p, size| unsafe {
        GetExtendedTcpTable(p, size, 0, family, TCP_TABLE_OWNER_PID_CONNECTIONS, 0)
    };
    let wanted = (local.ip(), local.port(), remote.ip(), remote.port());
    if local.is_ipv4() {
        let same = |r: &&MIB_TCPROW_OWNER_PID| {
            let l = (v4(r.dwLocalAddr), port(r.dwLocalPort));
            (l.0, l.1, v4(r.dwRemoteAddr), port(r.dwRemotePort)) == wanted
        };
        table(call).iter().find(same).map(|r| r.dwOwningPid)
    } else {
        let same = |r: &&MIB_TCP6ROW_OWNER_PID| {
            let l = (IpAddr::from(r.ucLocalAddr), port(r.dwLocalPort));
            (l.0, l.1, IpAddr::from(r.ucRemoteAddr), port(r.dwRemotePort)) == wanted
        };
        table(call).iter().find(same).map(|r| r.dwOwningPid)
    }
}

pub fn udp_owner(local: SocketAddr) -> Option<u32> {
    // SAFETY: bkz. `tcp_owner`.
    let call = |family: u16| {
        move |p, size| unsafe {
            GetExtendedUdpTable(p, size, 0, family.into(), UDP_TABLE_OWNER_PID, 0)
        }
    };
    let ours =
        |ip: IpAddr, p: u32| port(p) == local.port() && (ip == local.ip() || ip.is_unspecified());
    let from_v4 = || {
        let rows: Vec<MIB_UDPROW_OWNER_PID> = table(call(AF_INET));
        rows.iter().find(|r| ours(v4(r.dwLocalAddr), r.dwLocalPort)).map(|r| r.dwOwningPid)
    };
    let from_v6 = || {
        let rows: Vec<MIB_UDP6ROW_OWNER_PID> = table(call(AF_INET6));
        rows.iter()
            .find(|r| ours(IpAddr::from(r.ucLocalAddr), r.dwLocalPort))
            .map(|r| r.dwOwningPid)
    };
    // Çift yığınlı bir IPv6 soketi IPv4 paketi de gönderebilir.
    if local.is_ipv4() {
        from_v4().or_else(from_v6)
    } else {
        from_v6()
    }
}

struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: tutamaç yalnızca burada kapatılır.
        unsafe { CloseHandle(self.0) };
    }
}

/// Sürecin çalıştırılabilir dosyasının tam yolu.
pub fn image_path(pid: u32) -> Option<PathBuf> {
    let mut buf = vec![0u16; 32_768];
    let mut len = buf.len() as u32;
    // SAFETY: tutamaç denetleniyor; `len` tamponun boyutudur ve yazılan uzunluğa iner.
    unsafe {
        let raw = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if raw.is_null() {
            return None;
        }
        let process = Owned(raw);
        if QueryFullProcessImageNameW(process.0, 0, buf.as_mut_ptr(), &mut len) == 0 {
            return None;
        }
    }
    Some(std::ffi::OsString::from_wide(buf.get(..len as usize)?).into())
}

/// Süreci sonlandırır ve en çok `limit` kadar kapanmasını bekler.
pub fn terminate(pid: u32, limit: Duration) -> io::Result<()> {
    let limit = u32::try_from(limit.as_millis()).unwrap_or(u32::MAX - 1);
    // SAFETY: tutamaç denetleniyor ve gerekli iki hakla açılıyor.
    unsafe {
        let raw = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, 0, pid);
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        let process = Owned(raw);
        if TerminateProcess(process.0, 1) == 0 {
            return Err(io::Error::last_os_error());
        }
        WaitForSingleObject(process.0, limit);
    }
    Ok(())
}

/// Yalnızca süreç numaraları; `running`den çok daha ucuz.
pub fn process_ids() -> Option<HashSet<u32>> {
    let mut ids = vec![0u32; 4096];
    loop {
        let (size, mut used) = ((ids.len() * 4) as u32, 0u32);
        // SAFETY: tampon `size` bayttır, yazılan miktar `used`a gelir.
        if unsafe { K32EnumProcesses(ids.as_mut_ptr(), size, &mut used) } == 0 {
            return None;
        }
        if used < size {
            ids.truncate(used as usize / 4);
            return Some(ids.into_iter().collect());
        }
        ids.resize(ids.len() * 2, 0);
    }
}

/// Çalışan süreçlerin numarası ve dosya adı.
pub fn running() -> io::Result<Vec<(u32, String)>> {
    // SAFETY: yapı düz veridir ve boyutu belgede istendiği gibi yazılıyor.
    unsafe {
        let raw = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if raw == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let snapshot = Owned(raw);
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut out = Vec::with_capacity(400);
        let mut more = Process32FirstW(snapshot.0, &mut entry);
        while more != 0 {
            let name = &entry.szExeFile;
            let len = name.iter().position(|c| *c == 0).unwrap_or(name.len());
            out.push((entry.th32ProcessID, String::from_utf16_lossy(&name[..len])));
            more = Process32NextW(snapshot.0, &mut entry);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{TcpListener, TcpStream, UdpSocket};

    #[test]
    fn finds_this_process() {
        let me = std::process::id();
        let exe = std::env::current_exe().unwrap();
        assert_eq!(image_path(me).unwrap(), exe);
        let name = exe.file_name().unwrap().to_string_lossy().into_owned();
        assert!(running().unwrap().contains(&(me, name)));
        assert!(process_ids().unwrap().contains(&me));
        assert_eq!(image_path(u32::MAX), None);
    }

    #[test]
    fn finds_socket_owners() {
        let me = Some(std::process::id());
        for address in ["127.0.0.1:0", "[::1]:0"] {
            let server = TcpListener::bind(address).unwrap();
            let client = TcpStream::connect(server.local_addr().unwrap()).unwrap();
            let (local, remote) = (client.local_addr().unwrap(), client.peer_addr().unwrap());
            assert_eq!(tcp_owner(local, remote), me, "{address}");
            assert_eq!(tcp_owner(local, (remote.ip(), 1).into()), None);
        }
        for bind in ["0.0.0.0:0", "127.0.0.1:0", "[::]:0"] {
            let port = UdpSocket::bind(bind).unwrap();
            let port_number = port.local_addr().unwrap().port();
            assert_eq!(udp_owner(([127, 0, 0, 1], port_number).into()), me, "{bind}");
        }
    }
}
