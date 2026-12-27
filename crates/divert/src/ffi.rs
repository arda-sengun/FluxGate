use sha2::{Digest, Sha256};
use std::ffi::{c_char, c_void, CString};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_SERVICE_MARKED_FOR_DELETE, HANDLE, HMODULE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
};

pub const FLAG_SNIFF: u64 = 0x0001;
pub const FLAG_RECV_ONLY: u64 = 0x0004;
const FLAG_NO_INSTALL: u64 = 0x0010;
const UNLOAD_LIMIT: Duration = Duration::from_millis(1500);
const EVENT_REFLECT_OPEN: u8 = 8;
const EVENT_REFLECT_CLOSE: u8 = 9;

const DLL_SHA256: &str = "c1e060ee19444a259b2162f8af0f3fe8c4428a1c6f694dce20de194ac8d7d9a2";
const SYS_SHA256: &str = "8da085332782708d8767bcace5327a6ec7283c17cfb85e40b03cd2323a90ddc2";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum Layer {
    Network = 0,
    Flow = 2,
    Socket = 3,
    Reflect = 4,
}

/// `WINDIVERT_ADDRESS`. Bit alanları tek bir `u32` içinde tutulur.
#[derive(Clone, Copy)]
#[repr(C)]
pub struct Address {
    pub timestamp: i64,
    bits: u32,
    reserved: u32,
    data: [u64; 8],
}
const _: () = assert!(size_of::<Address>() == 80);

const SNIFFED: u32 = 1 << 16;
const OUTBOUND: u32 = 1 << 17;
const IP_CHECKSUM: u32 = 1 << 21;
const TCP_CHECKSUM: u32 = 1 << 22;
const UDP_CHECKSUM: u32 = 1 << 23;

impl Address {
    fn zeroed() -> Self {
        Self { timestamp: 0, bits: 0, reserved: 0, data: [0; 8] }
    }

    pub fn event(&self) -> u8 {
        (self.bits >> 8) as u8
    }

    pub fn outbound(&self) -> bool {
        self.bits & OUTBOUND != 0
    }

    /// Aynı ağ arayüzünde, bu pakete içeri doğru verilecek yanıtın adresi.
    pub fn reversed(&self) -> Self {
        Self { bits: self.bits ^ OUTBOUND, ..self.recomputed() }
    }

    /// Sağlamaları bizim hesapladığımız bir paket için.
    pub fn recomputed(&self) -> Self {
        let bits = (self.bits & !SNIFFED) | IP_CHECKSUM | TCP_CHECKSUM | UDP_CHECKSUM;
        Self { bits, ..*self }
    }
}

type OpenFn = unsafe extern "C" fn(*const c_char, i32, i16, u64) -> HANDLE;
type RecvFn = unsafe extern "C" fn(HANDLE, *mut c_void, u32, *mut u32, *mut Address) -> i32;
type SendFn = unsafe extern "C" fn(HANDLE, *const c_void, u32, *mut u32, *const Address) -> i32;
type ShutdownFn = unsafe extern "C" fn(HANDLE, i32) -> i32;
type CloseFn = unsafe extern "C" fn(HANDLE) -> i32;

pub struct Library {
    open: OpenFn,
    recv: RecvFn,
    send: SendFn,
    shutdown: ShutdownFn,
    close: CloseFn,
}

static LIBRARY: OnceLock<Library> = OnceLock::new();

fn verify(path: &Path, expected: &str) -> io::Result<()> {
    let digest = Sha256::digest(std::fs::read(path)?);
    let actual: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    if actual == expected {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        format!("{} beklenen dosya değil (SHA256 {actual})", path.display()),
    ))
}

impl Library {
    /// `dir` içindeki WinDivert.dll'i, iki dosyanın SHA256'sını doğrulayıp yükler.
    pub fn load(dir: &Path) -> io::Result<&'static Library> {
        if let Some(lib) = LIBRARY.get() {
            return Ok(lib);
        }
        let dir = std::path::absolute(dir)?;
        let dll = dir.join("WinDivert.dll");
        verify(&dll, DLL_SHA256)?;
        verify(&dir.join("WinDivert64.sys"), SYS_SHA256)?;
        let wide: Vec<u16> = dll.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: `wide` sıfırla biter; tam yol verildiği için başka klasör aranmaz.
        let module = unsafe {
            LoadLibraryExW(
                wide.as_ptr(),
                std::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        };
        if module.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: Dosyanın özeti sabit olduğundan imzalar windivert.h 2.2.2 ile aynıdır.
        // Kütüphane hiç boşaltılmaz, işaretçiler süreç boyunca geçerlidir.
        let lib = unsafe {
            Library {
                open: std::mem::transmute::<*const c_void, OpenFn>(symbol(
                    module,
                    c"WinDivertOpen".to_bytes_with_nul(),
                )?),
                recv: std::mem::transmute::<*const c_void, RecvFn>(symbol(
                    module,
                    c"WinDivertRecv".to_bytes_with_nul(),
                )?),
                send: std::mem::transmute::<*const c_void, SendFn>(symbol(
                    module,
                    c"WinDivertSend".to_bytes_with_nul(),
                )?),
                shutdown: std::mem::transmute::<*const c_void, ShutdownFn>(symbol(
                    module,
                    c"WinDivertShutdown".to_bytes_with_nul(),
                )?),
                close: std::mem::transmute::<*const c_void, CloseFn>(symbol(
                    module,
                    c"WinDivertClose".to_bytes_with_nul(),
                )?),
            }
        };
        Ok(LIBRARY.get_or_init(|| lib))
    }
}

/// SAFETY: `module` geçerli, `name` sıfırla biten bir ad olmalı.
unsafe fn symbol(module: HMODULE, name: &[u8]) -> io::Result<*const c_void> {
    match unsafe { GetProcAddress(module, name.as_ptr()) } {
        Some(f) => Ok(f as *const c_void),
        None => Err(io::Error::last_os_error()),
    }
}

/// Açık bir WinDivert tutamacı. Bırakılınca kapanır ve filtresi kalkar.
pub struct Handle {
    lib: &'static Library,
    raw: HANDLE,
}

// SAFETY: WinDivert tutamaçları iş parçacıkları arasında paylaşılabilir; bütün
// çağrılar çekirdek tarafından eşitlenir.
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

impl Handle {
    pub fn open(
        lib: &'static Library,
        filter: &str,
        layer: Layer,
        priority: i16,
        flags: u64,
    ) -> io::Result<Self> {
        let filter = CString::new(filter)?;
        let started = Instant::now();
        loop {
            // SAFETY: `filter` çağrı boyunca yaşar ve sıfırla biter.
            let raw = unsafe { (lib.open)(filter.as_ptr(), layer as i32, priority, flags) };
            if raw != INVALID_HANDLE_VALUE {
                return Ok(Self { lib, raw });
            }
            let e = io::Error::last_os_error();
            if !still_unloading(&e) || started.elapsed() > UNLOAD_LIMIT {
                return Err(open_error(e));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Bir paket bekler. `shutdown` sonrasında kuyruk boşalınca hata döner.
    pub fn recv(&self, buf: &mut [u8]) -> io::Result<(usize, Address)> {
        let (mut len, mut addr) = (0u32, Address::zeroed());
        let cap = u32::try_from(buf.len()).unwrap_or(u32::MAX);
        // SAFETY: `buf` en az `cap` bayt yazılabilir; çıktı işaretçileri geçerli.
        let ok =
            unsafe { (self.lib.recv)(self.raw, buf.as_mut_ptr().cast(), cap, &mut len, &mut addr) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((len as usize, addr))
    }

    pub fn send(&self, packet: &[u8], addr: &Address) -> io::Result<()> {
        let len = u32::try_from(packet.len()).map_err(io::Error::other)?;
        // SAFETY: `packet` en az `len` bayt okunabilir; gönderilen uzunluk istenmiyor.
        let ok = unsafe {
            (self.lib.send)(self.raw, packet.as_ptr().cast(), len, std::ptr::null_mut(), addr)
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// Yeni paket alımını keser; kuyruktakiler yine okunabilir.
    pub fn shutdown_recv(&self) {
        // SAFETY: tutamaç `Drop`a kadar geçerli.
        unsafe { (self.lib.shutdown)(self.raw, 1) };
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: tutamaç yalnızca burada, bir kez kapatılır.
        unsafe { (self.lib.close)(self.raw) };
    }
}

/// Sürücüyü şu anda kullanan diğer süreçler.
pub(crate) fn other_users(lib: &'static Library) -> io::Result<Vec<u32>> {
    let flags = FLAG_SNIFF | FLAG_RECV_ONLY | FLAG_NO_INSTALL;
    let handle = Handle::open(lib, "true", Layer::Reflect, 0, flags)?;
    // Açık tutamaçlar açılışta sıraya konur; gerisini beklemeyiz.
    handle.shutdown_recv();
    let mut users = Vec::new();
    let mut buf = vec![0u8; 65_535];
    while let Ok((_, addr)) = handle.recv(&mut buf) {
        let pid = addr.data[1] as u32; // WINDIVERT_DATA_REFLECT.ProcessId
        match addr.event() {
            EVENT_REFLECT_OPEN if pid != std::process::id() => users.push(pid),
            EVENT_REFLECT_CLOSE => {
                if let Some(at) = users.iter().position(|u| *u == pid) {
                    users.swap_remove(at);
                }
            }
            _ => {}
        }
    }
    Ok(users)
}

/// Sürücü az önce söküldüyse Windows eski kaydını silmeyi bitirmemiş olabilir ve
/// yenisini "dosya yok" ya da "silinmek üzere" diye reddeder. Dosyanın yerinde
/// olduğunu `Library::load` doğruladığı için bu hatalar geçicidir.
fn still_unloading(e: &io::Error) -> bool {
    let code = e.raw_os_error().unwrap_or(0) as u32;
    matches!(code, ERROR_FILE_NOT_FOUND | ERROR_SERVICE_MARKED_FOR_DELETE)
}

/// Sürücüye başka bir program izin vermediyse açma hatasının türü. Bilinen örnek: Easy
/// Anti-Cheat kullanan bir oyun açıkken WinDivert 433 ile açılmıyor.
pub const DRIVER_TAKEN: io::ErrorKind = io::ErrorKind::ConnectionAborted;

/// Ender de olsa Windows'un filtre motoru, eski bir filtreyi bırakmayıp yenisini
/// reddedebiliyor. Bunu yalnızca yeniden başlatma çözer; kullanıcı bilsin.
fn open_error(e: io::Error) -> io::Error {
    const FWP_E_IN_USE: u32 = 0x8032_000A;
    const ERROR_NO_SUCH_DEVICE: u32 = 433;
    const ERROR_DRIVER_BLOCKED: u32 = 1275;
    let code = e.raw_os_error().unwrap_or(0) as u32;
    if matches!(code, ERROR_NO_SUCH_DEVICE | ERROR_DRIVER_BLOCKED) {
        return io::Error::new(DRIVER_TAKEN, e);
    }
    if code != FWP_E_IN_USE {
        return e;
    }
    io::Error::other(
        "Windows filtre motoru takılı kaldı, bilgisayarı yeniden başlatın (0x8032000a)",
    )
}
