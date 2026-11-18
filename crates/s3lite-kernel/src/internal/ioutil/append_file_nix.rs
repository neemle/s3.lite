//! PORT OF go-src/internal/ioutil/append-file_nix.go (47 lines)
#![warn(unused_must_use)]
use crate::prelude::*;

use std::os::unix::fs::OpenOptionsExt;

// AppendFile - appends the file "src" to the file "dst"
pub fn append_file(dst: &str, src: &str, osync: bool) -> Result<()> {
    // flags := os.O_WRONLY | os.O_APPEND | os.O_CREATE (| os.O_SYNC)
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).append(true).create(true).mode(0o666);
    if osync {
        opts.custom_flags(libc::O_SYNC);
    }
    let mut append_file = opts.open(dst)?;
    // defer appendFile.Close() -- closed on drop

    let mut src_file = std::fs::File::open(src)?;
    // defer srcFile.Close() -- closed on drop
    std::io::copy(&mut src_file, &mut append_file)?;
    Ok(())
}
