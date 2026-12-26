//! The few Win32 calls the standard library does not expose.

use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;

type Handle = *mut core::ffi::c_void;

#[repr(C)]
struct ProcessEntry {
    size: u32,
    usage: u32,
    process_id: u32,
    default_heap: usize,
    module_id: u32,
    threads: u32,
    parent_id: u32,
    priority: i32,
    flags: u32,
    exe_file: [u16; 260],
}

#[repr(C)]
struct LastInput {
    size: u32,
    time: u32,
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> Handle;
    fn Process32FirstW(snap: Handle, entry: *mut ProcessEntry) -> i32;
    fn Process32NextW(snap: Handle, entry: *mut ProcessEntry) -> i32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
    fn QueryFullProcessImageNameW(h: Handle, flags: u32, buf: *mut u16, len: *mut u32) -> i32;
    fn GetCurrentProcess() -> Handle;
    fn CloseHandle(h: Handle) -> i32;
    fn LocalFree(h: Handle) -> Handle;
    fn GetTickCount() -> u32;
    fn CreateMutexW(attrs: *const core::ffi::c_void, owner: i32, name: *const u16) -> Handle;
    fn GetLastError() -> u32;
}

#[link(name = "advapi32")]
extern "system" {
    fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
    fn GetTokenInformation(
        token: Handle,
        info_class: u32,
        buf: *mut core::ffi::c_void,
        len: u32,
        return_len: *mut u32,
    ) -> i32;
    fn ConvertSidToStringSidW(sid: *const core::ffi::c_void, string_sid: *mut *mut u16) -> i32;
}

#[link(name = "user32")]
extern "system" {
    fn GetLastInputInfo(info: *mut LastInput) -> i32;
}

pub struct Process {
    pub name: String,
    /// `None` when Windows will not let us read the image path.
    pub path: Option<PathBuf>,
}

pub fn processes() -> io::Result<Vec<Process>> {
    const SNAP_PROCESS: u32 = 0x2;
    const QUERY_LIMITED: u32 = 0x1000;
    let mut out = Vec::new();
    // SAFETY: the structs are sized as documented and every handle is closed once.
    unsafe {
        let snap = CreateToolhelp32Snapshot(SNAP_PROCESS, 0);
        if snap as isize == -1 {
            return Err(io::Error::last_os_error());
        }
        let mut entry: ProcessEntry = std::mem::zeroed();
        entry.size = std::mem::size_of::<ProcessEntry>() as u32;
        let mut more = Process32FirstW(snap, &mut entry);
        while more != 0 {
            let end = entry.exe_file.iter().position(|&c| c == 0).unwrap_or(260);
            let name = String::from_utf16_lossy(&entry.exe_file[..end]);
            let mut path = None;
            let h = OpenProcess(QUERY_LIMITED, 0, entry.process_id);
            if !h.is_null() {
                let mut buf = vec![0u16; 32_768];
                let mut len = buf.len() as u32;
                if QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0 {
                    path = Some(PathBuf::from(OsString::from_wide(&buf[..len as usize])));
                }
                CloseHandle(h);
            }
            out.push(Process { name, path });
            more = Process32NextW(snap, &mut entry);
        }
        CloseHandle(snap);
    }
    if out.is_empty() {
        return Err(io::Error::other("process list was empty"));
    }
    Ok(out)
}

/// Seconds since the last keyboard or mouse input in this session.
pub fn user_idle_secs() -> io::Result<u64> {
    let mut info = LastInput { size: 8, time: 0 };
    // SAFETY: `info` is a correctly sized LASTINPUTINFO.
    unsafe {
        if GetLastInputInfo(&mut info) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(u64::from(GetTickCount().wrapping_sub(info.time)) / 1000)
    }
}

pub struct Lock(Handle);

impl Drop for Lock {
    fn drop(&mut self) {
        // SAFETY: handle came from CreateMutexW and is closed only here.
        unsafe { CloseHandle(self.0) };
    }
}

/// Session-wide single-instance lock. `None` if another run holds it.
pub fn single_instance(name: &str) -> Option<Lock> {
    const ALREADY_EXISTS: u32 = 183;
    let wide: Vec<u16> = std::ffi::OsStr::new(name)
        .encode_wide()
        .chain(Some(0))
        .collect();
    // SAFETY: `wide` is NUL terminated and outlives the call.
    unsafe {
        let h = CreateMutexW(std::ptr::null(), 0, wide.as_ptr());
        if h.is_null() {
            return None;
        }
        let exists = GetLastError() == ALREADY_EXISTS;
        let lock = Lock(h);
        (!exists).then_some(lock)
    }
}

/// String SID (e.g. `S-1-5-21-...`) of the current process user.
pub fn current_user_sid() -> io::Result<String> {
    const TOKEN_QUERY: u32 = 0x0008;
    const TOKEN_USER: u32 = 1;
    // SAFETY: token handle is valid for the duration of this scope and closed on every exit.
    unsafe {
        let mut token: Handle = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        let result = (|| {
            let mut needed: u32 = 0;
            let _ = GetTokenInformation(token, TOKEN_USER, std::ptr::null_mut(), 0, &mut needed);
            if needed == 0 {
                return Err(io::Error::last_os_error());
            }
            let words = (needed as usize).div_ceil(std::mem::size_of::<usize>());
            let mut buf = vec![0usize; words];
            if GetTokenInformation(
                token,
                TOKEN_USER,
                buf.as_mut_ptr().cast(),
                (buf.len() * std::mem::size_of::<usize>()) as u32,
                &mut needed,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            // TOKEN_USER starts with SID_AND_ATTRIBUTES { PSID Sid; DWORD Attributes; }.
            let sid = *buf.as_ptr().cast::<*const core::ffi::c_void>();
            if sid.is_null() {
                return Err(io::Error::other("current user SID was null"));
            }
            let mut wide_ptr: *mut u16 = std::ptr::null_mut();
            if ConvertSidToStringSidW(sid, &mut wide_ptr) == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut len = 0usize;
            while *wide_ptr.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(wide_ptr, len);
            let out = String::from_utf16_lossy(slice);
            LocalFree(wide_ptr.cast());
            Ok(out)
        })();
        CloseHandle(token);
        result
    }
}
