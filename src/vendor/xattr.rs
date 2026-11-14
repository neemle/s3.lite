//! vendor shim `xattr` (owner: G4) -- stand-in for github.com/pkg/xattr (L* variants do not follow symlinks).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

#[cfg(target_os = "linux")]
fn cpath(path: &str) -> Result<std::ffi::CString> {
    Ok(std::ffi::CString::new(path)?)
}

#[cfg(target_os = "linux")]
fn get_impl(path: &str, name: &str, follow: bool) -> Result<Vec<u8>> {
    let p = cpath(path)?;
    let n = std::ffi::CString::new(name)?;
    loop {
        // find size
        let size = unsafe {
            if follow {
                libc::getxattr(p.as_ptr(), n.as_ptr(), std::ptr::null_mut(), 0)
            } else {
                libc::lgetxattr(p.as_ptr(), n.as_ptr(), std::ptr::null_mut(), 0)
            }
        };
        if size < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        if size == 0 {
            return Ok(Vec::new());
        }
        let mut buf = vec![0u8; size as usize];
        let r = unsafe {
            if follow {
                libc::getxattr(p.as_ptr(), n.as_ptr(), buf.as_mut_ptr() as *mut libc::c_void, buf.len())
            } else {
                libc::lgetxattr(p.as_ptr(), n.as_ptr(), buf.as_mut_ptr() as *mut libc::c_void, buf.len())
            }
        };
        if r < 0 {
            let e = std::io::Error::last_os_error();
            if e.raw_os_error() == Some(libc::ERANGE) {
                continue; // attribute grew in between, retry
            }
            return Err(e.into());
        }
        buf.truncate(r as usize);
        return Ok(buf);
    }
}

#[cfg(target_os = "linux")]
fn set_impl(path: &str, name: &str, data: &[u8], follow: bool) -> Result<()> {
    let p = cpath(path)?;
    let n = std::ffi::CString::new(name)?;
    let r = unsafe {
        if follow {
            libc::setxattr(p.as_ptr(), n.as_ptr(), data.as_ptr() as *const libc::c_void, data.len(), 0)
        } else {
            libc::lsetxattr(p.as_ptr(), n.as_ptr(), data.as_ptr() as *const libc::c_void, data.len(), 0)
        }
    };
    if r < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn remove_impl(path: &str, name: &str, follow: bool) -> Result<()> {
    let p = cpath(path)?;
    let n = std::ffi::CString::new(name)?;
    let r = unsafe {
        if follow {
            libc::removexattr(p.as_ptr(), n.as_ptr())
        } else {
            libc::lremovexattr(p.as_ptr(), n.as_ptr())
        }
    };
    if r < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

/// LGet retrieves extended attribute data associated with path (does not follow symlinks).
#[cfg(target_os = "linux")]
pub fn LGet(path: &str, name: &str) -> Result<Vec<u8>> {
    get_impl(path, name, false)
}

/// LSet sets extended attribute data associated with path (does not follow symlinks).
#[cfg(target_os = "linux")]
pub fn LSet(path: &str, name: &str, data: &[u8]) -> Result<()> {
    set_impl(path, name, data, false)
}

/// LRemove removes the extended attribute (does not follow symlinks).
#[cfg(target_os = "linux")]
pub fn LRemove(path: &str, name: &str) -> Result<()> {
    remove_impl(path, name, false)
}

/// Get retrieves extended attribute data associated with path.
#[cfg(target_os = "linux")]
pub fn Get(path: &str, name: &str) -> Result<Vec<u8>> {
    get_impl(path, name, true)
}

/// Set sets extended attribute data associated with path.
#[cfg(target_os = "linux")]
pub fn Set(path: &str, name: &str, data: &[u8]) -> Result<()> {
    set_impl(path, name, data, true)
}

/// Remove removes the extended attribute.
#[cfg(target_os = "linux")]
pub fn Remove(path: &str, name: &str) -> Result<()> {
    remove_impl(path, name, true)
}

// TODO(port): macOS/BSD (different libc signatures) and Windows (no xattr) -- unsupported.
#[cfg(not(target_os = "linux"))]
pub fn LGet(path: &str, name: &str) -> Result<Vec<u8>> {
    Err(anyhow!("xattr: operation not supported on this platform"))
}
#[cfg(not(target_os = "linux"))]
pub fn LSet(path: &str, name: &str, data: &[u8]) -> Result<()> {
    Err(anyhow!("xattr: operation not supported on this platform"))
}
#[cfg(not(target_os = "linux"))]
pub fn LRemove(path: &str, name: &str) -> Result<()> {
    Err(anyhow!("xattr: operation not supported on this platform"))
}
#[cfg(not(target_os = "linux"))]
pub fn Get(path: &str, name: &str) -> Result<Vec<u8>> {
    Err(anyhow!("xattr: operation not supported on this platform"))
}
#[cfg(not(target_os = "linux"))]
pub fn Set(path: &str, name: &str, data: &[u8]) -> Result<()> {
    Err(anyhow!("xattr: operation not supported on this platform"))
}
#[cfg(not(target_os = "linux"))]
pub fn Remove(path: &str, name: &str) -> Result<()> {
    Err(anyhow!("xattr: operation not supported on this platform"))
}
