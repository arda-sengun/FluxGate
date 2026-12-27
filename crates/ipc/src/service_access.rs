//! Servisin kim tarafından başlatılabileceği.
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::DACL_SECURITY_INFORMATION;
use windows_sys::Win32::System::Services::{SetServiceObjectSecurity, SC_HANDLE};

/// Windows'un varsayılanı; tek fark, oturumdaki kullanıcının (IU) `RP` (başlatma) hakkı.
/// Durdurma, ayar değiştirme ve silme yalnızca yöneticide kalır.
const WHO: &str = "D:(A;;CCLCSWRPWPDTLOCRRC;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)\
                   (A;;CCLCSWRPLOCRRC;;;IU)(A;;CCLCSWLOCRRC;;;SU)";

/// `service`, `WRITE_DAC` hakkıyla açılmış olmalı.
pub fn let_users_start(service: &windows_service::service::Service) -> io::Result<()> {
    let handle: SC_HANDLE = service.raw_handle();
    let text: Vec<u16> = std::ffi::OsStr::new(WHO).encode_wide().chain([0]).collect();
    let mut descriptor = null_mut();
    // SAFETY: `text` sıfırla biter; `descriptor` başarıda LocalFree ile bırakılır.
    // `handle`, `service` yaşadıkça geçerli.
    unsafe {
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            text.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let ok = SetServiceObjectSecurity(handle, DACL_SECURITY_INFORMATION, descriptor);
        let error = (ok == 0).then(io::Error::last_os_error);
        LocalFree(descriptor);
        error.map_or(Ok(()), Err)
    }
}
