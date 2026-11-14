//! PORT OF go-src/internal/lock/lock_windows.go (261 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use windows_sys::Win32::Foundation::{GetLastError, HANDLE, INVALID_HANDLE_VALUE};
// TODO(compile): needs windows-sys feature Win32_Security in Cargo.toml (CreateFileW)
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, LockFileEx, FILE_APPEND_DATA, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_ALWAYS, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::OVERLAPPED;

// https://msdn.microsoft.com/en-us/library/windows/desktop/aa365203(v=vs.85).aspx
pub const lockFileExclusiveLock: u32 = 2;
pub const lockFileFailImmediately: u32 = 1;

// see https://msdn.microsoft.com/en-us/library/windows/desktop/ms681382(v=vs.85).aspx
pub const errLockViolation: u32 = 0x21;

const GENERIC_READ: u32 = 0x80000000;
const GENERIC_WRITE: u32 = 0x40000000;

// lockedOpenFile is an internal function.
pub fn lockedOpenFile(path: &str, flag: i32, perm: u32, lockType: u32) -> Result<LockedFile> {
    let f = Open(path, flag, perm)?;

    if let Err(e) = lockFile(f.as_raw_handle() as HANDLE, lockType) {
        drop(f); // f.Close()
        return Err(e);
    }

    let st = match std::fs::metadata(path) {
        Ok(st) => st,
        Err(e) => {
            drop(f); // f.Close()
            return Err(e.into());
        }
    };

    if st.is_dir() {
        drop(f); // f.Close()
        return Err(std::io::Error::new(
            std::io::ErrorKind::Other,
            format!("open {}: is a directory", path),
        )
        .into()); // &os.PathError{Op: "open", Path: path, Err: syscall.EISDIR}
    }

    Ok(LockedFile { File: OsFile(Some(f)) })
}

// TryLockedOpenFile - tries a new write lock, functionality
// it is similar to LockedOpenFile with with syscall.LOCK_EX
// mode but along with syscall.LOCK_NB such that the function
// doesn't wait forever but instead returns if it cannot
// acquire a write lock.
pub fn TryLockedOpenFile(path: &str, flag: i32, perm: u32) -> Result<LockedFile> {
    let mut lockType: u32 = lockFileFailImmediately | lockFileExclusiveLock;
    if flag == libc::O_RDONLY {
        // https://docs.microsoft.com/en-us/windows/desktop/api/fileapi/nf-fileapi-lockfileex
        //lint:ignore SA4016 Reasons
        lockType = lockFileFailImmediately; // Set this to enable shared lock and fail immediately.
    }
    lockedOpenFile(path, flag, perm, lockType)
}

// LockedOpenFile - initializes a new lock and protects
// the file from concurrent access.
pub fn LockedOpenFile(path: &str, flag: i32, perm: u32) -> Result<LockedFile> {
    let mut lockType: u32 = lockFileExclusiveLock;
    if flag == libc::O_RDONLY {
        // https://docs.microsoft.com/en-us/windows/desktop/api/fileapi/nf-fileapi-lockfileex
        lockType = 0; // Set this to enable shared lock.
    }
    lockedOpenFile(path, flag, perm, lockType)
}

// fixLongPath returns the extended-length (\\?\-prefixed) form of
// path when needed, in order to avoid the default 260 character file
// path limit imposed by Windows. If path is not easily converted to
// the extended-length form (for example, if path is a relative path
// or contains .. elements), or is short enough, fixLongPath returns
// path unmodified.
//
// See https://msdn.microsoft.com/en-us/library/windows/desktop/aa365247(v=vs.85).aspx#maxpath
pub fn fixLongPath(path: &str) -> String {
    // Do nothing (and don't allocate) if the path is "short".
    // Empirically (at least on the Windows Server 2013 builder),
    // the kernel is arbitrarily okay with < 248 bytes. That
    // matches what the docs above say:
    // "When using an API to create a directory, the specified
    // path cannot be so long that you cannot append an 8.3 file
    // name (that is, the directory name cannot exceed MAX_PATH
    // minus 12)." Since MAX_PATH is 260, 260 - 12 = 248.
    //
    // The MSDN docs appear to say that a normal path that is 248 bytes long
    // will work; empirically the path must be less then 248 bytes long.
    if path.len() < 248 {
        // Don't fix. (This is how Go 1.7 and earlier worked,
        // not automatically generating the \\?\ form)
        return path.to_string();
    }

    // The extended form begins with \\?\, as in
    // \\?\c:\windows\foo.txt or \\?\UNC\server\share\foo.txt.
    // The extended form disables evaluation of . and .. path
    // elements and disables the interpretation of / as equivalent
    // to \. The conversion here rewrites / to \ and elides
    // . elements as well as trailing or duplicate separators. For
    // simplicity it avoids the conversion entirely for relative
    // paths or paths containing .. elements. For now,
    // \\server\share paths are not converted to
    // \\?\UNC\server\share paths because the rules for doing so
    // are less well-specified.
    if path.len() >= 2 && &path[..2] == r"\\" {
        // Don't canonicalize UNC paths.
        return path.to_string();
    }
    if !std::path::Path::new(path).is_absolute() {
        // Relative path
        return path.to_string();
    }

    const prefix: &str = r"\\?";

    let path = path.as_bytes();
    let mut pathbuf: Vec<u8> = vec![0u8; prefix.len() + path.len() + 1];
    pathbuf[..prefix.len()].copy_from_slice(prefix.as_bytes());
    let n = path.len();
    let (mut r, mut w) = (0usize, prefix.len());
    let IsPathSeparator = |c: u8| c == b'\\' || c == b'/';
    while r < n {
        if IsPathSeparator(path[r]) {
            // empty block
            r += 1;
        } else if path[r] == b'.' && (r + 1 == n || IsPathSeparator(path[r + 1])) {
            // /./
            r += 1;
        } else if r + 1 < n
            && path[r] == b'.'
            && path[r + 1] == b'.'
            && (r + 2 == n || IsPathSeparator(path[r + 2]))
        {
            // /../ is currently unhandled
            return String::from_utf8_lossy(path).to_string();
        } else {
            pathbuf[w] = b'\\';
            w += 1;
            while r < n && !IsPathSeparator(path[r]) {
                pathbuf[w] = path[r];
                w += 1;
                r += 1;
            }
        }
    }
    // A drive's root directory needs a trailing \
    if w == r"\\?\c:".len() {
        pathbuf[w] = b'\\';
        w += 1;
    }
    String::from_utf8_lossy(&pathbuf[..w]).to_string()
}

// Open - perm param is ignored, on windows file perms/NT acls
// are not octet combinations. Providing access to NT
// acls is out of scope here.
pub fn Open(path: &str, flag: i32, perm: u32) -> Result<std::fs::File> {
    if path == "" {
        return Err(std::io::Error::from_raw_os_error(2).into()); // syscall.ERROR_FILE_NOT_FOUND
    }

    let pathp: Vec<u16> = fixLongPath(path).encode_utf16().chain(std::iter::once(0)).collect();

    let access: u32;
    // switch flag
    if flag == libc::O_RDONLY {
        access = GENERIC_READ;
    } else if flag == libc::O_WRONLY {
        access = GENERIC_WRITE;
    } else if flag == libc::O_RDWR
        || flag == (libc::O_RDWR | libc::O_CREAT)
        || flag == (libc::O_WRONLY | libc::O_CREAT)
    {
        access = GENERIC_READ | GENERIC_WRITE;
    } else if flag == (libc::O_WRONLY | libc::O_CREAT | libc::O_APPEND) {
        access = FILE_APPEND_DATA;
    } else {
        return Err(anyhow!("Unsupported flag ({})", flag));
    }

    let createflag: u32;
    if flag & libc::O_CREAT == libc::O_CREAT {
        createflag = OPEN_ALWAYS;
    } else {
        createflag = OPEN_EXISTING;
    }

    let shareflag: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    let accessAttr: u32 = FILE_ATTRIBUTE_NORMAL | 0x80000000;

    let fd = unsafe {
        CreateFileW(
            pathp.as_ptr(),
            access,
            shareflag,
            std::ptr::null(),
            createflag,
            accessAttr,
            std::ptr::null_mut(),
        )
    };
    if fd == INVALID_HANDLE_VALUE {
        return Err(std::io::Error::last_os_error().into());
    }

    Ok(unsafe { std::fs::File::from_raw_handle(fd as _) })
}

pub fn lockFile(fd: HANDLE, flags: u32) -> Result<()> {
    // https://msdn.microsoft.com/en-us/library/windows/desktop/aa365203(v=vs.85).aspx
    if fd == INVALID_HANDLE_VALUE {
        return Ok(());
    }

    let mut ol: OVERLAPPED = unsafe { std::mem::zeroed() };
    let err = lockFileEx(fd, flags, 1, 0, &mut ol);
    let e = match err {
        Ok(()) => return Ok(()),
        Err(e) => e,
    };
    if e.raw_os_error() == Some(errLockViolation as i32) {
        return Ok(());
    }
    if e.to_string()
        == "The process cannot access the file because another process has locked a portion of the file."
    {
        return Err(ErrAlreadyLocked.into());
    }
    Err(e.into())
}

pub fn lockFileEx(h: HANDLE, flags: u32, locklow: u32, lockhigh: u32, ol: &mut OVERLAPPED) -> std::io::Result<()> {
    let reserved: u32 = 0;
    let r1 = unsafe { LockFileEx(h, flags, reserved, locklow, lockhigh, ol as *mut OVERLAPPED) };
    if r1 == 0 {
        let e1 = unsafe { GetLastError() };
        if e1 != 0 {
            return Err(std::io::Error::from_raw_os_error(e1 as i32));
        } else {
            return Err(std::io::Error::from_raw_os_error(22)); // syscall.EINVAL
        }
    }
    Ok(())
}
