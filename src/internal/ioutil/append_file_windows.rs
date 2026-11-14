//! PORT OF go-src/internal/ioutil/append-file_windows.go (42 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::internal::lock;

// AppendFile - appends the file "src" to the file "dst"
pub fn AppendFile(dst: &str, src: &str, osync: bool) -> Result<()> {
    let mut appendFile = lock::Open(dst, libc::O_WRONLY | libc::O_APPEND | libc::O_CREAT, 0o666)?;
    // defer appendFile.Close() -- closed on drop

    let mut srcFile = lock::Open(src, libc::O_RDONLY, 0o666)?;
    // defer srcFile.Close() -- closed on drop
    std::io::copy(&mut srcFile, &mut appendFile)?;
    Ok(())
}
