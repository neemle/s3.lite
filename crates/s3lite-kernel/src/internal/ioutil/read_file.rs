//! PORT OF go-src/internal/ioutil/read_file.go (79 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::io::Read;


// OpenFileDirectIO allows overriding default function.
pub use s3lite_sysio::disk::open_file_direct_io;

// OsOpen allows overriding default function.
// os.Open
pub fn os_open(name: &str) -> std::io::Result<std::fs::File> {
    std::fs::File::open(name)
}

// OsOpenFile allows overriding default function.
// os.OpenFile(name, flag, perm)
pub fn os_open_file(name: &str, flag: i32, perm: u32) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    let acc = flag & libc::O_ACCMODE;
    let mut options = std::fs::OpenOptions::new();
    options.read(acc == libc::O_RDONLY || acc == libc::O_RDWR);
    options.write(acc == libc::O_WRONLY || acc == libc::O_RDWR);
    options.custom_flags(flag & !libc::O_ACCMODE);
    options.mode(perm);
    options.open(name)
}

// ReadFileWithFileInfo reads the named file and returns the contents.
// A successful call returns err == nil, not err == EOF.
// Because ReadFile reads the whole file, it does not treat an EOF from Read
// as an error to be reported.
pub fn read_file_with_file_info(name: &str) -> Result<(Vec<u8>, std::fs::Metadata)> {
    let mut f = os_open_file(name, READ_MODE, 0o666)?;
    // defer f.Close() -- closed on drop

    let state = f.metadata()?;
    let destination = read_open(&mut f, Some(state.len()))?;
    Ok((destination, state))
}

// ReadFile reads the named file and returns the contents.
// A successful call returns err == nil, not err == EOF.
// Because ReadFile reads the whole file, it does not treat an EOF from Read
// as an error to be reported.
//
// passes NOATIME flag for reads to avoid atime updates.
pub fn read_file(name: &str) -> Result<Vec<u8>> {
    // Don't wrap with un-needed buffer.
    // Don't use os.ReadFile, since it doesn't pass NO_ATIME when present.
    let mut f = os_open_file(name, READ_MODE, 0o666)?;
    // defer f.Close() -- closed on drop
    let size = f.metadata().ok().map(|state| state.len());
    read_open(&mut f, size)
}

// read_open reads an open file: exactly `size` bytes when its size is known, else everything up to EOF.
pub(crate) fn read_open(f: &mut impl Read, size: Option<u64>) -> Result<Vec<u8>> {
    match size {
        Some(n) => {
            let mut destination = vec![0u8; n as usize];
            f.read_exact(&mut destination)?;
            Ok(destination)
        }
        None => {
            let mut buffer = Vec::new();
            f.read_to_end(&mut buffer)?;
            Ok(buffer)
        }
    }
}
