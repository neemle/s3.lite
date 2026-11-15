use super::*;
use crate::prelude::*;
use s3lite_sysio::fsmode::FileMode;
use std::io::{Read as _, Seek as _, Write as _};
use std::sync::atomic::{AtomicBool, Ordering};

// Flags to OpenFile (exactly one of O_RDONLY, O_WRONLY or O_RDWR must be specified).
#[cfg(unix)]
pub(super) mod flags {
    pub const O_RDONLY: i32 = libc::O_RDONLY;
    pub const O_WRONLY: i32 = libc::O_WRONLY;
    pub const O_RDWR: i32 = libc::O_RDWR;
    pub const O_APPEND: i32 = libc::O_APPEND;
    pub const O_CREATE: i32 = libc::O_CREAT;
    pub const O_EXCL: i32 = libc::O_EXCL;
    pub const O_SYNC: i32 = libc::O_SYNC;
    pub const O_TRUNC: i32 = libc::O_TRUNC;
}
#[cfg(not(unix))]
pub(super) mod flags {
    pub const O_RDONLY: i32 = 0x0;
    pub const O_WRONLY: i32 = 0x1;
    pub const O_RDWR: i32 = 0x2;
    pub const O_APPEND: i32 = 0x400;
    pub const O_CREATE: i32 = 0x40;
    pub const O_EXCL: i32 = 0x80;
    pub const O_SYNC: i32 = 0x101000;
    pub const O_TRUNC: i32 = 0x200;
}

/// File represents an open file descriptor.
pub struct File {
    f: std::fs::File,
    name: String,
    closed: AtomicBool,
}

impl std::ops::Deref for File {
    type Target = std::fs::File;
    fn deref(&self) -> &std::fs::File {
        &self.f
    }
}

impl std::fmt::Debug for File {
    fn fmt(&self, fm: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(fm, "File({:?})", self.name)
    }
}

impl File {
    /// NewFile-like constructor (name is only used for error messages / Name()).
    pub fn from_std(f: std::fs::File, name: &str) -> File {
        File { f, name: name.to_string(), closed: AtomicBool::new(false) }
    }

    pub fn as_std(&self) -> &std::fs::File {
        &self.f
    }

    fn chk(&self, op: &str) -> Result<()> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(closedErr(op, &self.name));
        }
        Ok(())
    }

    /// Name returns the name of the file as presented to Open.
    pub fn Name(&self) -> String {
        self.name.clone()
    }

    /// Close closes the File, rendering it unusable for I/O (the descriptor itself is released on drop).
    pub fn Close(&self) -> Result<()> {
        if self.closed.swap(true, Ordering::SeqCst) {
            return Err(closedErr("close", &self.name));
        }
        Ok(())
    }

    /// Stat returns the FileInfo structure describing file.
    pub fn Stat(&self) -> Result<FileInfo> {
        self.chk("stat")?;
        match self.f.metadata() {
            Ok(md) => Ok(fileInfoFromMetadata(&self.name, md)),
            Err(e) => Err(pathErr("stat", &self.name, e)),
        }
    }

    /// Read reads up to len(b) bytes from the File. At end of file, returns `Err(io::EOF)`.
    pub fn Read(&self, b: &mut [u8]) -> Result<usize> {
        self.chk("read")?;
        match (&self.f).read(b) {
            Ok(0) if !b.is_empty() => Err(crate::vendor::io::EOF.clone()),
            Ok(n) => Ok(n),
            Err(e) => Err(pathErr("read", &self.name, e)),
        }
    }

    /// Write writes len(b) bytes from b to the File.
    pub fn Write(&self, b: &[u8]) -> Result<usize> {
        self.chk("write")?;
        match (&self.f).write_all(b) {
            Ok(()) => Ok(b.len()),
            Err(e) => Err(pathErr("write", &self.name, e)),
        }
    }

    /// ReadAt reads len(b) bytes from the File starting at byte offset off. It returns the number of bytes
    /// read; a short read is not an error (only a read of zero bytes at EOF returns `io::EOF`).
    pub fn ReadAt(&self, b: &mut [u8], off: i64) -> Result<usize> {
        self.chk("read")?;
        if off < 0 {
            return Err(PathError { Op: "readat".to_string(), Path: self.name.clone(), Err: anyhow!("negative offset") }.into());
        }
        let mut total = 0usize;
        let mut off = off as u64;
        while total < b.len() {
            #[cfg(unix)]
            let r = std::os::unix::fs::FileExt::read_at(&self.f, &mut b[total..], off);
            #[cfg(windows)]
            let r = std::os::windows::fs::FileExt::seek_read(&self.f, &mut b[total..], off);
            match r {
                Ok(0) => break,
                Ok(n) => {
                    total += n;
                    off += n as u64;
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(pathErr("read", &self.name, e)),
            }
        }
        if total == 0 && !b.is_empty() {
            return Err(crate::vendor::io::EOF.clone());
        }
        Ok(total)
    }

    /// Seek sets the offset for the next Read or Write on file to offset, interpreted according to whence
    /// (0 = start, 1 = current, 2 = end; `io::SeekStart` etc.). Returns the new offset.
    pub fn Seek<W: Into<i64>>(&self, offset: i64, whence: W) -> Result<i64> {
        self.chk("seek")?;
        let pos = match whence.into() {
            0 => std::io::SeekFrom::Start(offset as u64),
            1 => std::io::SeekFrom::Current(offset),
            2 => std::io::SeekFrom::End(offset),
            _ => return Err(PathError { Op: "seek".to_string(), Path: self.name.clone(), Err: ErrInvalid.clone() }.into()),
        };
        match (&self.f).seek(pos) {
            Ok(n) => Ok(n as i64),
            Err(e) => Err(pathErr("seek", &self.name, e)),
        }
    }

    /// Truncate changes the size of the file.
    pub fn Truncate(&self, size: i64) -> Result<()> {
        self.chk("truncate")?;
        match self.f.set_len(size as u64) {
            Ok(()) => Ok(()),
            Err(e) => Err(pathErr("truncate", &self.name, e)),
        }
    }
}

impl std::io::Read for File {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        (&self.f).read(buf)
    }
}
impl std::io::Read for &File {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        (&self.f).read(buf)
    }
}
impl std::io::Write for File {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        (&self.f).write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        (&self.f).flush()
    }
}
impl std::io::Write for &File {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        (&self.f).write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        (&self.f).flush()
    }
}
impl std::io::Seek for File {
    fn seek(&mut self, pos: std::io::SeekFrom) -> std::io::Result<u64> {
        (&self.f).seek(pos)
    }
}
impl std::io::Seek for &File {
    fn seek(&mut self, pos: std::io::SeekFrom) -> std::io::Result<u64> {
        (&self.f).seek(pos)
    }
}

#[async_trait::async_trait]
impl crate::vendor::io::Reader for File {
    async fn Read(&mut self, p: &mut [u8]) -> Result<usize> {
        File::Read(&*self, p)
    }
}

/// OpenFile is the generalized open call; `flag` is a bitwise OR of the `O_*` flags (plus any raw
/// open(2) flags such as O_DIRECT / O_DSYNC, which are passed through on unix).
pub fn OpenFile(name: &str, flag: i32, perm: FileMode) -> Result<File> {
    let acc = flag & (O_RDONLY | O_WRONLY | O_RDWR);
    let mut o = std::fs::OpenOptions::new();
    match acc {
        x if x == O_WRONLY => {
            o.write(true);
        }
        x if x == O_RDWR => {
            o.read(true).write(true);
        }
        _ => {
            o.read(true);
        }
    }
    if flag & O_APPEND != 0 {
        o.append(true);
    }
    if flag & O_CREATE != 0 {
        if flag & O_EXCL != 0 {
            o.create_new(true);
        } else {
            o.create(true);
        }
    }
    if flag & O_TRUNC != 0 {
        o.truncate(true);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let known = O_RDONLY | O_WRONLY | O_RDWR | O_APPEND | O_CREATE | O_EXCL | O_TRUNC;
        let extra = flag & !known & !libc::O_ACCMODE;
        o.custom_flags(extra | libc::O_CLOEXEC);
        o.mode(perm.0 & 0o7777);
    }
    #[cfg(not(unix))]
    {
        // create without write access is rejected by std; Go would fail at the OS level as well
        if flag & O_SYNC == O_SYNC {
            use std::os::windows::fs::OpenOptionsExt;
            o.custom_flags(0x8000_0000); // FILE_FLAG_WRITE_THROUGH
        }
    }
    match o.open(name) {
        Ok(f) => Ok(File::from_std(f, name)),
        Err(e) => Err(pathErr("open", name, e)),
    }
}

/// Open opens the named file for reading.
pub fn Open(name: &str) -> Result<File> {
    OpenFile(name, O_RDONLY, FileMode(0))
}

/// Create creates or truncates the named file (mode 0666 before umask).
pub fn Create(name: &str) -> Result<File> {
    OpenFile(name, O_RDWR | O_CREATE | O_TRUNC, FileMode(0o666))
}

/// Rename renames (moves) oldpath to newpath.
pub fn Rename(oldpath: &str, newpath: &str) -> Result<()> {
    std::fs::rename(oldpath, newpath).map_err(|e| {
        LinkError { Op: "rename".to_string(), Old: oldpath.to_string(), New: newpath.to_string(), Err: e.into() }.into()
    })
}
