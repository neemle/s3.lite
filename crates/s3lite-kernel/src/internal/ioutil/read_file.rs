//! PORT OF go-src/internal/ioutil/read_file.go (79 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::io::Read;

use s3lite_sysio::disk;

// OpenFileDirectIO allows overriding default function.
pub use s3lite_sysio::disk::OpenFileDirectIO;

// OsOpen allows overriding default function.
// os.Open
pub fn OsOpen(name: &str) -> std::io::Result<std::fs::File> {
    std::fs::File::open(name)
}

// OsOpenFile allows overriding default function.
// os.OpenFile(name, flag, perm)
#[cfg(unix)]
pub fn OsOpenFile(name: &str, flag: i32, perm: u32) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    let acc = flag & libc::O_ACCMODE;
    let mut o = std::fs::OpenOptions::new();
    o.read(acc == libc::O_RDONLY || acc == libc::O_RDWR);
    o.write(acc == libc::O_WRONLY || acc == libc::O_RDWR);
    o.custom_flags(flag & !libc::O_ACCMODE);
    o.mode(perm);
    o.open(name)
}

#[cfg(not(unix))]
pub fn OsOpenFile(name: &str, flag: i32, perm: u32) -> std::io::Result<std::fs::File> {
    // TODO(port): honor flag/perm on windows
    std::fs::File::open(name)
}

// ReadFileWithFileInfo reads the named file and returns the contents.
// A successful call returns err == nil, not err == EOF.
// Because ReadFile reads the whole file, it does not treat an EOF from Read
// as an error to be reported.
pub fn ReadFileWithFileInfo(name: &str) -> Result<(Vec<u8>, std::fs::Metadata)> {
    let mut f = OsOpenFile(name, readMode, 0o666)?;
    // defer f.Close() -- closed on drop

    let st = f.metadata()?;
    let dst = read_open(&mut f, Some(st.len()))?;
    Ok((dst, st))
}

// ReadFile reads the named file and returns the contents.
// A successful call returns err == nil, not err == EOF.
// Because ReadFile reads the whole file, it does not treat an EOF from Read
// as an error to be reported.
//
// passes NOATIME flag for reads on Unix systems to avoid atime updates.
pub fn ReadFile(name: &str) -> Result<Vec<u8>> {
    // Don't wrap with un-needed buffer.
    // Don't use os.ReadFile, since it doesn't pass NO_ATIME when present.
    let mut f = OsOpenFile(name, readMode, 0o666)?;
    // defer f.Close() -- closed on drop
    let size = f.metadata().ok().map(|st| st.len());
    read_open(&mut f, size)
}

// read_open reads an open file: exactly `size` bytes when its size is known, else everything up to EOF.
pub(crate) fn read_open(f: &mut impl Read, size: Option<u64>) -> Result<Vec<u8>> {
    match size {
        Some(n) => {
            let mut dst = vec![0u8; n as usize];
            f.read_exact(&mut dst)?;
            Ok(dst)
        }
        None => {
            let mut v = Vec::new();
            f.read_to_end(&mut v)?;
            Ok(v)
        }
    }
}
