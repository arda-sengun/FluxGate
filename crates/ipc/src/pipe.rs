//! Adlandırılmış kanal. Yalnızca bu bilgisayarda oturum açmış kullanıcılar bağlanabilir.
use serde::{de::DeserializeOwned, Serialize};
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::ptr::null_mut;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    LocalFree, ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeServerProcessId, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};

const MAX_CONNECTIONS: u32 = 16;
const BUFFER: u32 = 64 * 1024;
/// Bundan uzun satır kabul edilmez: bir istemci servisin belleğini dolduramasın.
const MAX_LINE: u64 = 512 * 1024;
/// Okuma ve yazma hakkı, `FILE_CREATE_PIPE_INSTANCE` (0x4) olmadan: bağlanan biri
/// kendini servis gibi gösteren ikinci bir kanal ucu açamaz.
const CLIENT_ACCESS: u32 = 0x0012_019b;
/// Ağ girişleri yasak; sistem, yöneticiler ve kanalı açan hesap tam yetkili; oturumdaki
/// kullanıcı yalnızca bağlanabilir.
const WHO: &str = "D:P(D;;GA;;;NU)(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;OW)(A;;0x12019b;;;IU)";

fn wide(text: &str) -> Vec<u16> {
    std::ffi::OsStr::new(text).encode_wide().chain([0]).collect()
}

struct Descriptor(PSECURITY_DESCRIPTOR);

// SAFETY: yalnızca okunan, kendi belleğimiz; bir iş parçacığına bağlı değil.
unsafe impl Send for Descriptor {}

impl Descriptor {
    fn new(sddl: &str) -> io::Result<Self> {
        let (text, mut out) = (wide(sddl), null_mut());
        // SAFETY: `text` sıfırla biter; başarıda `out` LocalFree ile bırakılacak bir bellektir.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                text.as_ptr(),
                SDDL_REVISION_1,
                &mut out,
                null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(out))
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: işaretçi `new` içinde Windows'tan alındı ve bir kez bırakılıyor.
        unsafe { LocalFree(self.0) };
    }
}

/// Servis ucu. Bir sonraki bağlantının yeri hep açık tutulur.
pub struct Listener {
    name: Vec<u16>,
    who: Descriptor,
    next: File,
}

impl Listener {
    /// Aynı adla başka bir kanal varsa hata verir: ad önceden kapılmış olabilir.
    pub fn new(name: &str) -> io::Result<Self> {
        let (name, who) = (wide(name), Descriptor::new(WHO)?);
        let next = instance(&name, &who, FILE_FLAG_FIRST_PIPE_INSTANCE)?;
        Ok(Self { name, who, next })
    }

    /// Biri bağlanana kadar bekler. Karşılanmadan ayrılanlar atlanır.
    pub fn accept(&mut self) -> io::Result<Connection> {
        loop {
            // SAFETY: tutamaç `self.next` yaşadıkça geçerli; kanal eşzamanlı (overlapped değil).
            let ok = unsafe { ConnectNamedPipe(self.next.as_raw_handle(), null_mut()) };
            let error = (ok == 0).then(io::Error::last_os_error);
            let fresh = self.spare()?;
            let taken = std::mem::replace(&mut self.next, fresh);
            match error {
                Some(e) if e.raw_os_error() == Some(ERROR_NO_DATA as i32) => {}
                Some(e) if e.raw_os_error() != Some(ERROR_PIPE_CONNECTED as i32) => return Err(e),
                _ => return Ok(Connection::new(taken)),
            }
        }
    }

    /// Bütün yerler doluysa biri boşalana kadar bekler.
    fn spare(&self) -> io::Result<File> {
        loop {
            match instance(&self.name, &self.who, 0) {
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                done => return done,
            }
        }
    }
}

fn instance(name: &[u16], who: &Descriptor, extra: u32) -> io::Result<File> {
    let security = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: who.0,
        bInheritHandle: 0,
    };
    // SAFETY: ad sıfırla biter, `security` çağrı boyunca yaşar.
    let handle = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX | extra,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            MAX_CONNECTIONS,
            BUFFER,
            BUFFER,
            0,
            &security,
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: tutamaç yeni açıldı ve yalnızca bize ait.
    Ok(unsafe { File::from_raw_handle(handle) })
}

/// İki ucun da kullandığı satır satır JSON.
pub struct Connection(BufReader<File>);

impl Connection {
    fn new(file: File) -> Self {
        Self(BufReader::new(file))
    }

    /// Karşı uç kapandıysa `None`.
    pub fn read<T: DeserializeOwned>(&mut self) -> io::Result<Option<T>> {
        let mut line = Vec::new();
        self.0.by_ref().take(MAX_LINE).read_until(b'\n', &mut line)?;
        if line.is_empty() {
            return Ok(None);
        }
        if line.pop() != Some(b'\n') {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Some(serde_json::from_slice(&line)?))
    }

    pub fn write<T: Serialize>(&mut self, message: &T) -> io::Result<()> {
        let mut line = serde_json::to_vec(message)?;
        line.push(b'\n');
        self.0.get_mut().write_all(&line)
    }

    /// Karşıdaki (servis) sürecin numarası.
    pub fn server_pid(&self) -> io::Result<u32> {
        let mut pid = 0;
        // SAFETY: tutamaç geçerli, `pid` yazılabilir.
        let ok = unsafe { GetNamedPipeServerProcessId(self.0.get_ref().as_raw_handle(), &mut pid) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(pid)
    }
}

/// Arayüz ucu.
pub fn connect(name: &str, limit: Duration) -> io::Result<Connection> {
    let started = Instant::now();
    loop {
        // Kimlik düzeyi: karşıdaki sahte bile olsa bizim adımıza iş yapamaz.
        let opened = OpenOptions::new()
            .access_mode(CLIENT_ACCESS)
            .security_qos_flags(SECURITY_IDENTIFICATION)
            .open(name);
        match opened {
            Ok(f) => return Ok(Connection::new(f)),
            Err(e)
                if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32)
                    && started.elapsed() < limit =>
            {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Request, State};

    fn name(tag: &str) -> String {
        format!(r"\\.\pipe\mydpi-deneme-{tag}-{}", std::process::id())
    }

    #[test]
    fn talks_both_ways_and_rejects_garbage() {
        let name = name("konusma");
        let mut listener = Listener::new(&name).unwrap();
        assert!(Listener::new(&name).is_err(), "aynı ad ikinci kez alınamaz");
        let server = std::thread::spawn(move || {
            let mut c = listener.accept().unwrap();
            let got: Request = c.read().unwrap().unwrap();
            assert_eq!(got, Request::Power { on: true });
            c.write(&Err::<State, _>("olmaz")).unwrap();
            assert!(c.read::<Request>().unwrap().is_none(), "istemci kapandı");
            let mut c = listener.accept().unwrap();
            assert!(c.read::<Request>().is_err(), "bozuk istek");
            // Yanıt bekleyen istemci, ancak bu uç kapanınca döner.
            drop(c);
            let mut c = listener.accept().unwrap();
            assert!(c.read::<Request>().is_err(), "çok uzun satır");
        });
        let limit = Duration::from_secs(5);
        let mut c = connect(&name, limit).unwrap();
        assert_eq!(c.server_pid().unwrap(), std::process::id());
        c.write(&Request::Power { on: true }).unwrap();
        assert_eq!(c.read::<crate::Reply>().unwrap(), Some(Err("olmaz".into())));
        drop(c);
        let mut c = connect(&name, limit).unwrap();
        c.0.get_mut().write_all(b"\xff\x00{]\n").unwrap();
        assert!(!matches!(c.read::<crate::Reply>(), Ok(Some(_))), "servis yanıtsız kapatır");
        let mut c = connect(&name, limit).unwrap();
        // Servis sınırda okumayı bırakıp kapatır; yazma o zaman hata verebilir.
        let _ = c.0.get_mut().write_all(&vec![b'a'; MAX_LINE as usize + 1]);
        drop(c);
        server.join().unwrap();
    }
}
