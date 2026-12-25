use std::ffi::{CStr, CString, c_char, c_int, c_short};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::time::Duration;

const X_OK: c_int = 1;
const POLLIN: c_short = 1;

#[cfg(target_os = "macos")]
type PollCount = std::ffi::c_uint;
#[cfg(not(target_os = "macos"))]
type PollCount = std::ffi::c_ulong;

#[repr(C)]
struct PollDescriptor {
    descriptor: c_int,
    events: c_short,
    returned_events: c_short,
}

unsafe extern "C" {
    safe fn geteuid() -> u32;
    safe fn getegid() -> u32;
    fn access(path: *const c_char, mode: c_int) -> c_int;
    fn poll(descriptors: *mut PollDescriptor, count: PollCount, timeout: c_int) -> c_int;
    fn gethostname(name: *mut c_char, length: usize) -> c_int;
}

pub fn effective_user_id() -> u32 {
    geteuid()
}

pub fn effective_group_id() -> u32 {
    getegid()
}

pub fn is_executable(path: &Path) -> bool {
    CString::new(path.as_os_str().as_bytes())
        .is_ok_and(|path| unsafe { access(path.as_ptr(), X_OK) } == 0)
}

pub fn hostname() -> Option<String> {
    let mut name = [0_u8; 256];
    if unsafe { gethostname(name.as_mut_ptr().cast(), 255) } != 0 {
        return None;
    }
    Some(
        CStr::from_bytes_until_nul(&name)
            .ok()?
            .to_str()
            .ok()?
            .to_owned(),
    )
}

pub fn wait_readable(descriptors: [Option<c_int>; 2], timeout: Duration) -> [bool; 2] {
    let mut polled = descriptors.map(|descriptor| PollDescriptor {
        descriptor: descriptor.unwrap_or(-1),
        events: POLLIN,
        returned_events: 0,
    });
    let milliseconds = c_int::try_from(timeout.as_micros().div_ceil(1000)).unwrap_or(c_int::MAX);
    let ready = unsafe { poll(polled.as_mut_ptr(), 2, milliseconds) };
    polled.map(|descriptor| ready > 0 && descriptor.returned_events != 0)
}
