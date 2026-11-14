//! PORT OF go-src/internal/ioutil/append-file_nix.go (47 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
//go:build !windows

use std::os::unix::fs::OpenOptionsExt;

// AppendFile - appends the file "src" to the file "dst"
pub fn AppendFile(dst: &str, src: &str, osync: bool) -> Result<()> {
    // flags := os.O_WRONLY | os.O_APPEND | os.O_CREATE (| os.O_SYNC)
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).append(true).create(true).mode(0o666);
    if osync {
        opts.custom_flags(libc::O_SYNC);
    }
    let mut appendFile = opts.open(dst)?;
    // defer appendFile.Close() -- closed on drop

    let mut srcFile = std::fs::File::open(src)?;
    // defer srcFile.Close() -- closed on drop
    std::io::copy(&mut srcFile, &mut appendFile)?;
    Ok(())
}
