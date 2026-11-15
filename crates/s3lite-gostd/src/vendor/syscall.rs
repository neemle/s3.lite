//! vendor shim `syscall` (owner: G1) -- the slice of Go's `syscall` the port needs.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

/// syscall.Errno -- an OS error number.  Converts into `anyhow::Error` / `std::io::Error` (so that
/// `errors::Is(&err, &syscall::EISDIR)` and the `err.chain()` + `raw_os_error()` helpers keep working).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Errno(pub i32);

impl Errno {
    pub fn Error(&self) -> String {
        std::io::Error::from_raw_os_error(self.0).to_string()
    }
    pub fn Is(&self, target: &Error) -> bool {
        crate::vendor::errors::Is(&anyhow::Error::from(*self), target)
    }
    pub fn Timeout(&self) -> bool {
        self.0 == EAGAIN.0 || self.0 == ETIMEDOUT.0
    }
    pub fn Temporary(&self) -> bool {
        self.0 == EINTR.0 || self.0 == EMFILE.0 || self.0 == ENFILE.0 || self.Timeout()
    }
}
impl std::fmt::Display for Errno {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", std::io::Error::from_raw_os_error(self.0))
    }
}
impl std::fmt::Debug for Errno {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Errno({})", self.0)
    }
}
impl From<Errno> for std::io::Error {
    fn from(e: Errno) -> std::io::Error {
        std::io::Error::from_raw_os_error(e.0)
    }
}
// NOTE: Errno deliberately does not implement std::error::Error, so this does not overlap with
// anyhow's blanket `From<E: std::error::Error>`.
impl From<Errno> for anyhow::Error {
    fn from(e: Errno) -> anyhow::Error {
        anyhow::Error::from(std::io::Error::from_raw_os_error(e.0))
    }
}
impl From<Errno> for Option<anyhow::Error> {
    fn from(e: Errno) -> Option<anyhow::Error> {
        Some(anyhow::Error::from(e))
    }
}
impl PartialEq<i32> for Errno {
    fn eq(&self, o: &i32) -> bool {
        self.0 == *o
    }
}

// POSIX errno values (Linux numbering; used as plain identifiers on every platform).
pub const EPERM: Errno = Errno(1);
pub const ENOENT: Errno = Errno(2);
pub const ESRCH: Errno = Errno(3);
pub const EINTR: Errno = Errno(4);
pub const EIO: Errno = Errno(5);
pub const ENXIO: Errno = Errno(6);
pub const E2BIG: Errno = Errno(7);
pub const ENOEXEC: Errno = Errno(8);
pub const EBADF: Errno = Errno(9);
pub const ECHILD: Errno = Errno(10);
pub const EAGAIN: Errno = Errno(11);
pub const ENOMEM: Errno = Errno(12);
pub const EACCES: Errno = Errno(13);
pub const EFAULT: Errno = Errno(14);
pub const EBUSY: Errno = Errno(16);
pub const EEXIST: Errno = Errno(17);
pub const EXDEV: Errno = Errno(18);
pub const ENODEV: Errno = Errno(19);
pub const ENOTDIR: Errno = Errno(20);
pub const EISDIR: Errno = Errno(21);
pub const EINVAL: Errno = Errno(22);
pub const ENFILE: Errno = Errno(23);
pub const EMFILE: Errno = Errno(24);
pub const ENOTTY: Errno = Errno(25);
pub const EFBIG: Errno = Errno(27);
pub const ENOSPC: Errno = Errno(28);
pub const ESPIPE: Errno = Errno(29);
pub const EROFS: Errno = Errno(30);
pub const EMLINK: Errno = Errno(31);
pub const EPIPE: Errno = Errno(32);
pub const EDOM: Errno = Errno(33);
pub const ERANGE: Errno = Errno(34);
pub const ENAMETOOLONG: Errno = Errno(36);
pub const ENOSYS: Errno = Errno(38);
pub const ENOTEMPTY: Errno = Errno(39);
pub const ELOOP: Errno = Errno(40);
pub const ENOTSUP: Errno = Errno(95);
pub const EOPNOTSUPP: Errno = Errno(95);
pub const ECONNRESET: Errno = Errno(104);
pub const ECONNABORTED: Errno = Errno(103);
pub const ETIMEDOUT: Errno = Errno(110);
pub const ECONNREFUSED: Errno = Errno(111);
pub const EHOSTUNREACH: Errno = Errno(113);
pub const ESTALE: Errno = Errno(116);

// Windows system error codes (syscall.ERROR_*).
pub const ERROR_FILE_NOT_FOUND: Errno = Errno(2);
pub const ERROR_PATH_NOT_FOUND: Errno = Errno(3);
pub const ERROR_ACCESS_DENIED: Errno = Errno(5);
pub const ERROR_INVALID_HANDLE: Errno = Errno(6);
pub const ERROR_NOT_ENOUGH_MEMORY: Errno = Errno(8);
pub const ERROR_NO_MORE_FILES: Errno = Errno(18);
pub const ERROR_SHARING_VIOLATION: Errno = Errno(32);
pub const ERROR_LOCK_VIOLATION: Errno = Errno(33);
pub const ERROR_HANDLE_EOF: Errno = Errno(38);
pub const ERROR_NOT_SUPPORTED: Errno = Errno(50);
pub const ERROR_FILE_EXISTS: Errno = Errno(80);
pub const ERROR_INVALID_PARAMETER: Errno = Errno(87);
pub const ERROR_DISK_FULL: Errno = Errno(112);
pub const ERROR_INSUFFICIENT_BUFFER: Errno = Errno(122);
pub const ERROR_INVALID_NAME: Errno = Errno(123);
pub const ERROR_DIR_NOT_EMPTY: Errno = Errno(145);
pub const ERROR_ALREADY_EXISTS: Errno = Errno(183);
pub const ERROR_MORE_DATA: Errno = Errno(234);

// Signals
pub type Signal = i32;
pub const SIGHUP: i32 = 1;
pub const SIGINT: i32 = 2;
pub const SIGQUIT: i32 = 3;
pub const SIGABRT: i32 = 6;
pub const SIGKILL: i32 = 9;
pub const SIGUSR1: i32 = 10;
pub const SIGSEGV: i32 = 11;
pub const SIGUSR2: i32 = 12;
pub const SIGPIPE: i32 = 13;
pub const SIGALRM: i32 = 14;
pub const SIGTERM: i32 = 15;

// Windows file attributes
pub const FILE_ATTRIBUTE_READONLY: u32 = 0x1;
pub const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
pub const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;
pub const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
pub const FILE_ATTRIBUTE_ARCHIVE: u32 = 0x20;
pub const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;
pub const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

// open(2) flags (Linux numbering) -- see also `s3lite_sysio::fsops::oflag`
pub const O_RDONLY: i32 = 0x0;
pub const O_WRONLY: i32 = 0x1;
pub const O_RDWR: i32 = 0x2;
pub const O_CREAT: i32 = 0x40;
pub const O_EXCL: i32 = 0x80;
pub const O_TRUNC: i32 = 0x200;
pub const O_APPEND: i32 = 0x400;
pub const O_SYNC: i32 = 0x101000;
pub const O_CLOEXEC: i32 = 0x80000;
pub const O_DIRECT: i32 = 0x4000;

/// syscall.Rename
pub fn Rename(oldpath: &str, newpath: &str) -> Result<()> {
    std::fs::rename(oldpath, newpath)?;
    Ok(())
}

/// syscall.Getpid
pub fn Getpid() -> i32 {
    std::process::id() as i32
}

/// syscall.Getpagesize
pub fn Getpagesize() -> i32 {
    4096
}

/// syscall.ReadDirent(fd, buf) -- reads directory entries (linux_dirent64 records) into `buf`;
/// returns the number of bytes read (0 at the end of the directory).
#[cfg(target_os = "linux")]
pub fn ReadDirent(fd: i32, buf: &mut [u8]) -> Result<isize> {
    loop {
        let n = unsafe { libc::syscall(libc::SYS_getdents64, fd as libc::c_long, buf.as_mut_ptr() as *mut libc::c_void, buf.len() as libc::c_long) };
        if n < 0 {
            let e = std::io::Error::last_os_error();
            if e.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(e.into());
        }
        return Ok(n as isize);
    }
}

#[cfg(all(unix, not(target_os = "linux")))]
pub fn ReadDirent(fd: i32, buf: &mut [u8]) -> Result<isize> {
    // TODO(port): getdirentries(2) for non-linux unixes.
    Err(Errno(ENOSYS.0).into())
}

#[cfg(windows)]
pub fn ReadDirent(fd: i32, buf: &mut [u8]) -> Result<isize> {
    Err(Errno(ENOSYS.0).into())
}

// ---------------------------------------------------------------------------------------------
// UTF-16 helpers (windows API)
// ---------------------------------------------------------------------------------------------

/// A NUL-terminated UTF-16 string (what Go's `*uint16` from `UTF16PtrFromString` points at).
#[derive(Clone, Debug, Default)]
pub struct Utf16Ptr(pub Vec<u16>);

impl Utf16Ptr {
    pub fn as_ptr(&self) -> *const u16 {
        self.0.as_ptr()
    }
}

/// syscall.UTF16FromString
pub fn UTF16FromString(s: &str) -> Result<Vec<u16>> {
    if s.contains('\0') {
        return Err(EINVAL.into());
    }
    let mut v: Vec<u16> = s.encode_utf16().collect();
    v.push(0);
    Ok(v)
}

/// syscall.UTF16PtrFromString
pub fn UTF16PtrFromString(s: &str) -> Result<Utf16Ptr> {
    Ok(Utf16Ptr(UTF16FromString(s)?))
}

/// syscall.UTF16ToString -- stops at the first NUL.
pub fn UTF16ToString(s: &[u16]) -> String {
    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    String::from_utf16_lossy(&s[..end])
}

// ---------------------------------------------------------------------------------------------
// FindFirstFile & co (windows)
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Filetime {
    pub LowDateTime: u32,
    pub HighDateTime: u32,
}

impl Filetime {
    /// Nanoseconds since the Unix epoch.
    pub fn Nanoseconds(&self) -> i64 {
        let ft = ((self.HighDateTime as i64) << 32) | (self.LowDateTime as i64);
        (ft - 116444736000000000) * 100
    }
}

/// syscall.Win32finddata
#[derive(Clone, Debug)]
pub struct Win32finddata {
    pub FileAttributes: u32,
    pub CreationTime: Filetime,
    pub LastAccessTime: Filetime,
    pub LastWriteTime: Filetime,
    pub FileSizeHigh: u32,
    pub FileSizeLow: u32,
    pub Reserved0: u32,
    pub Reserved1: u32,
    pub FileName: [u16; 260],
    pub AlternateFileName: [u16; 14],
}

impl Default for Win32finddata {
    fn default() -> Self {
        Win32finddata {
            FileAttributes: 0,
            CreationTime: Filetime::default(),
            LastAccessTime: Filetime::default(),
            LastWriteTime: Filetime::default(),
            FileSizeHigh: 0,
            FileSizeLow: 0,
            Reserved0: 0,
            Reserved1: 0,
            FileName: [0u16; 260],
            AlternateFileName: [0u16; 14],
        }
    }
}

/// syscall.Handle
pub type Handle = isize;
pub const InvalidHandle: Handle = -1;

#[cfg(windows)]
mod win {
    use super::*;
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::Storage::FileSystem::{FindClose as WFindClose, FindFirstFileW, FindNextFileW, WIN32_FIND_DATAW};

    fn conv(dst: &mut Win32finddata, src: &WIN32_FIND_DATAW) {
        dst.FileAttributes = src.dwFileAttributes;
        dst.CreationTime = Filetime { LowDateTime: src.ftCreationTime.dwLowDateTime, HighDateTime: src.ftCreationTime.dwHighDateTime };
        dst.LastAccessTime = Filetime { LowDateTime: src.ftLastAccessTime.dwLowDateTime, HighDateTime: src.ftLastAccessTime.dwHighDateTime };
        dst.LastWriteTime = Filetime { LowDateTime: src.ftLastWriteTime.dwLowDateTime, HighDateTime: src.ftLastWriteTime.dwHighDateTime };
        dst.FileSizeHigh = src.nFileSizeHigh;
        dst.FileSizeLow = src.nFileSizeLow;
        dst.Reserved0 = src.dwReserved0;
        dst.Reserved1 = src.dwReserved1;
        dst.FileName.copy_from_slice(&src.cFileName);
        dst.AlternateFileName.copy_from_slice(&src.cAlternateFileName);
    }

    pub fn find_first(name: &Utf16Ptr, data: &mut Win32finddata) -> Result<Handle> {
        let mut raw: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
        let h = unsafe { FindFirstFileW(name.as_ptr(), &mut raw) };
        let hv = h as isize;
        if hv == -1 {
            return Err(std::io::Error::last_os_error().into());
        }
        conv(data, &raw);
        Ok(hv)
    }

    pub fn find_next(h: Handle, data: &mut Win32finddata) -> Result<()> {
        let mut raw: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
        let ok = unsafe { FindNextFileW(h as _, &mut raw) };
        if ok == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        conv(data, &raw);
        Ok(())
    }

    pub fn find_close(h: Handle) -> Result<()> {
        let ok = unsafe { WFindClose(h as _) };
        if ok == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(())
    }
}

/// syscall.FindFirstFile(name, &data) (handle, err)
#[cfg(windows)]
pub fn FindFirstFile(name: Utf16Ptr, data: &mut Win32finddata) -> Result<Handle> {
    win::find_first(&name, data)
}

/// syscall.FindNextFile(handle, &data) (err)
#[cfg(windows)]
pub fn FindNextFile(handle: Handle, data: &mut Win32finddata) -> Result<()> {
    win::find_next(handle, data)
}

/// syscall.FindClose(handle) (err)
#[cfg(windows)]
pub fn FindClose(handle: Handle) -> Result<()> {
    win::find_close(handle)
}
