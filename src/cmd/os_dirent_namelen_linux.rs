//! PORT OF go-src/cmd/os-dirent_namelen_linux.go (45 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

//go:build linux && !appengine
#[cfg(target_os = "linux")]
pub fn direntNamlen(dirent: &libc::dirent) -> Result<u64> {
    let fixedHdr: u16 = std::mem::offset_of!(libc::dirent, d_name) as u16;
    // nameBuf := (*[unsafe.Sizeof(dirent.Name)]byte)(unsafe.Pointer(&dirent.Name[0]))
    let nameBuf: &[u8] = unsafe {
        std::slice::from_raw_parts(dirent.d_name.as_ptr() as *const u8, std::mem::size_of_val(&dirent.d_name))
    };
    let nameBufLen: u16 = nameBuf.len() as u16;
    let mut limit: u16 = dirent.d_reclen.wrapping_sub(fixedHdr);
    if limit > nameBufLen {
        limit = nameBufLen;
    }
    // Avoid bugs in long file names
    // https://github.com/golang/tools/commit/5f9a5413737ba4b4f692214aebee582b47c8be74
    let nameLen = nameBuf[..limit as usize].iter().position(|&b| b == 0);
    match nameLen {
        None => Err(anyhow!("failed to find terminating 0 byte in dirent")),
        Some(n) => Ok(n as u64),
    }
}
