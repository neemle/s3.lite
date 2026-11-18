//! PORT OF go-src/cmd/os-dirent_namelen_linux.go (45 lines)
#![warn(unused_must_use)]
use crate::prelude::*;

//go:build linux && !appengine
pub(crate) fn dirent_namlen(dirent: &libc::dirent) -> Result<u64> {
    let fixed_hdr: u16 = std::mem::offset_of!(libc::dirent, d_name) as u16;
    // nameBuf := (*[unsafe.Sizeof(dirent.Name)]byte)(unsafe.Pointer(&dirent.Name[0]))
    let name_buf: &[u8] = unsafe {
        std::slice::from_raw_parts(dirent.d_name.as_ptr() as *const u8, std::mem::size_of_val(&dirent.d_name))
    };
    let name_buf_len: u16 = name_buf.len() as u16;
    let mut limit: u16 = dirent.d_reclen.wrapping_sub(fixed_hdr);
    if limit > name_buf_len {
        limit = name_buf_len;
    }
    // Avoid bugs in long file names
    // https://github.com/golang/tools/commit/5f9a5413737ba4b4f692214aebee582b47c8be74
    let name_len = name_buf[..limit as usize].iter().position(|&byte| byte == 0);
    match name_len {
        None => Err(anyhow!("failed to find terminating 0 byte in dirent")),
        Some(n) => Ok(n as u64),
    }
}
