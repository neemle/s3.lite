//! PORT OF go-src/cmd/os_unix.go (358 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::sync::LazyLock;
use crate::vendor::errors; // Go stdlib errors: Is
use s3lite_sysio::fsops::oflag;
use crate::internal::bpool;
use crate::host::XlStorageHost;

// errno of the last failed libc call, as a Go syscall.Errno-like error.
fn lastErrno() -> Error {
    anyhow::Error::from(std::io::Error::last_os_error())
}

// getdents64(2): reads directory entries (linux_dirent64 records) into `buf`; returns the number of bytes read (0 at
// the end of the directory).
#[cfg(target_os = "linux")]
fn readDirent(fd: i32, buf: &mut [u8]) -> Result<isize> {
    loop {
        let n = unsafe { libc::syscall(libc::SYS_getdents64, fd as libc::c_long, buf.as_mut_ptr() as *mut libc::c_void, buf.len() as libc::c_long) };
        if n >= 0 {
            return Ok(n as isize);
        }
        let e = std::io::Error::last_os_error();
        if e.kind() != std::io::ErrorKind::Interrupted {
            return Err(e.into());
        }
    }
}

// The directory walker parses Linux dirent64 records only.
#[cfg(not(target_os = "linux"))]
fn readDirent(_fd: i32, _buf: &mut [u8]) -> Result<isize> {
    Err(std::io::Error::from_raw_os_error(libc::ENOSYS).into())
}

pub fn access(_host: &dyn XlStorageHost, name: &str) -> Result<()> {
    // unix.Access(name, unix.F_OK)
    let cname = std::ffi::CString::new(name).map_err(|e| anyhow!("{}", e))?;
    let rc = unsafe { libc::access(cname.as_ptr(), libc::F_OK) };
    if rc != 0 {
        return Err(lastErrno().context(format!("lstat {name}")));
    }
    Ok(())
}

// openFileWithFD return 'fd' based file descriptor
pub fn openFileWithFD(host: &dyn XlStorageHost, name: &str, flag: i32, perm: FileMode) -> Result<i32> {
    // NOTE: Go's `defer updateOSMetrics(..)(err)` evaluates err at the defer statement (nil).
    let metric = if flag & writeMode == writeMode { osMetricOpenFileWFd } else { osMetricOpenFileRFd };
    let _defer = scopeguard::guard(updateOSMetrics(host, metric, &[name]), |f: OsCallDone| f(None));
    let cname = std::ffi::CString::new(name).map_err(|e| anyhow!("{}", e))?;
    let fd = unsafe { libc::open(cname.as_ptr(), flag | libc::O_CLOEXEC, perm.0 as libc::c_uint) };
    if fd < 0 {
        let e = lastErrno();
        return Err(e.context(format!("open {name}")));
    }
    Ok(fd)
}

// Forked from Golang but chooses to avoid performing lookup
//
// osMkdirAll creates a directory named path,
// along with any necessary parents, and returns nil,
// or else returns an error.
// The permission bits perm (before umask) are used for all
// directories that MkdirAll creates.
// If path is already a directory, MkdirAll does nothing
// and returns nil.
pub fn osMkdirAll(host: &dyn XlStorageHost, dirPath: &str, perm: FileMode, baseDir: &str) -> Result<()> {
    if baseDir != "" {
        if baseDir.starts_with(dirPath) {
            return Ok(());
        }
    }

    // Slow path: make sure parent exists and then call Mkdir for path.
    let db = dirPath.as_bytes();
    let mut i = db.len();
    while i > 0 && db[i - 1] == b'/' {
        // Skip trailing path separator.
        i -= 1;
    }

    let mut j = i;
    while j > 0 && db[j - 1] != b'/' {
        // Scan backward over element.
        j -= 1;
    }

    if j > 1 {
        // Create parent.
        osMkdirAll(host, &dirPath[..j - 1], perm.clone(), baseDir)?;
    }

    // Parent now exists; invoke Mkdir and use its result.
    if let Err(err) = Mkdir(host, dirPath, perm) {
        if osIsExist(&err) {
            return Ok(());
        }
        return Err(err);
    }

    Ok(())
}

// The buffer must be at least a block long.
// refer https://github.com/golang/go/issues/24015
const blockSize: usize = 8 << 10; // 8192

// By default at least 128 entries in single getdents call (1MiB buffer)
pub static direntPool: LazyLock<bpool::Pool<Vec<u8>>> = LazyLock::new(|| {
    bpool::Pool {
        New: Some(Box::new(|| vec![0u8; blockSize * 128])),
        p: Default::default(),
    }
});

pub static direntNamePool: LazyLock<bpool::Pool<Vec<u8>>> = LazyLock::new(|| {
    bpool::Pool {
        New: Some(Box::new(|| vec![0u8; blockSize])),
        p: Default::default(),
    }
});

// unexpectedFileMode is a sentinel (and bogus) os.FileMode
// value used to represent a syscall.DT_UNKNOWN Dirent.Type.
pub const unexpectedFileMode: FileMode = FileMode(FileMode::NAMED_PIPE.0 | FileMode::SOCKET.0 | FileMode::DEVICE.0);

pub fn parseDirEnt(buf: &[u8]) -> Result<(usize, Vec<u8>, FileMode)> {
    let mut consumed: usize = 0;
    let mut name: Vec<u8> = Vec::new();
    let mut typ: FileMode = FileMode(0);
    // golang.org/issue/15653
    let dirent: &libc::dirent = unsafe { &*(buf.as_ptr() as *const libc::dirent) };
    let v = std::mem::offset_of!(libc::dirent, d_reclen) + std::mem::size_of::<u16>();
    if buf.len() < v {
        return Err(anyhow!("buf size of {} smaller than dirent header size {}", buf.len(), v));
    }
    if buf.len() < dirent.d_reclen as usize {
        return Err(anyhow!("buf size {} < record length {}", buf.len(), dirent.d_reclen));
    }
    consumed = dirent.d_reclen as usize;
    if direntInode(dirent) == 0 {
        // File absent in directory.
        return Ok((consumed, name, typ));
    }
    match dirent.d_type {
        libc::DT_REG => {
            typ = FileMode(0);
        }
        libc::DT_DIR => {
            typ = FileMode::DIR;
        }
        libc::DT_LNK => {
            typ = FileMode::SYMLINK;
        }
        _ => {
            // Skip all other file types. Revisit if/when this code needs
            // to handle such files, s3.lite is only interested in
            // files and directories.
            typ = unexpectedFileMode;
        }
    }

    let nameBuf: &[u8] = unsafe {
        std::slice::from_raw_parts(dirent.d_name.as_ptr() as *const u8, std::mem::size_of_val(&dirent.d_name))
    };
    let nameLen = direntNamlen(dirent)?;

    Ok((consumed, nameBuf[..nameLen as usize].to_vec(), typ))
}

// readDirFn applies the fn() function on each entries at dirPath, doesn't recurse into
// the directory itself, if the dirPath doesn't exist this function doesn't return
// an error.
pub fn readDirFn(host: &dyn XlStorageHost, dirPath: &str, mut f: impl FnMut(String, FileMode) -> Result<()>) -> Result<()> {
    let mut fd = match openFileWithFD(host, dirPath, readMode, FileMode(0o666)) {
        Ok(fd) => fd,
        Err(err) => {
            // A directory that does not exist is an empty listing (the error is mapped once: a copy of the error would
            // not keep the OS error the mapping looks at).
            let permission = osIsPermission(&err);
            let mapped = osErrToFileErr(err).unwrap();
            if s3lite_errkit::has(&mapped, &StorageError::FileNotFound) {
                return Ok(());
            }
            if !permission {
                return Err(mapped);
            }
            // There may be permission error when dirPath
            // is at the root of the disk mount that may
            // not have the permissions to avoid 'noatime'
            match openFileWithFD(host, dirPath, oflag::RDONLY, FileMode(0o666)) {
                Ok(fd) => fd,
                Err(err) => {
                    let mapped = osErrToFileErr(err).unwrap();
                    if s3lite_errkit::has(&mapped, &StorageError::FileNotFound) {
                        return Ok(());
                    }
                    return Err(mapped);
                }
            }
        }
    };
    let _closeFd = scopeguard::guard(fd, |fd| unsafe {
        libc::close(fd);
    });

    let mut bufg = scopeguard::guard(direntPool.Get(), |b| direntPool.Put(b));
    let buf: &mut Vec<u8> = &mut *bufg;

    let mut boff: usize = 0; // starting read position in buf
    let mut nbuf: isize = 0; // end valid data in buf

    loop {
        if boff as isize >= nbuf {
            boff = 0;
            let stop = host.os_metrics().time(osMetricReadDirent);
            let r = readDirent(fd, &mut buf[..]);
            stop();
            match r {
                Ok(n) => {
                    nbuf = n;
                }
                Err(err) => {
                    if isSysErrNotDir(&err) {
                        return Ok(());
                    }
                    let err = osErrToFileErr(err).unwrap();
                    if s3lite_errkit::has(&err, &StorageError::FileNotFound) {
                        return Ok(());
                    }
                    return Err(err);
                }
            }
            if nbuf <= 0 {
                break; // EOF
            }
        }
        let (consumed, name, mut typ) = parseDirEnt(&buf[boff..nbuf as usize])?;
        boff += consumed;
        if name.len() == 0 || name == b"." || name == b".." {
            continue;
        }

        // Fallback for filesystems (like old XFS) that don't
        // support Dirent.Type and have DT_UNKNOWN (0) there
        // instead.
        if typ == unexpectedFileMode || typ.0 & FileMode::SYMLINK.0 == FileMode::SYMLINK.0 {
            let fi = match Stat(host, &pathJoin(&[dirPath, &String::from_utf8_lossy(&name)])) {
                Ok(fi) => fi,
                Err(err) => {
                    // It got deleted in the meantime, not found
                    // or returns too many symlinks ignore this
                    // file/directory.
                    if osIsNotExist(&err) || isSysErrPathNotFound(&err) || isSysErrTooManySymlinks(&err) {
                        continue;
                    }
                    return Err(err);
                }
            };

            // Ignore symlinked directories.
            if typ.0 & FileMode::SYMLINK.0 == FileMode::SYMLINK.0 && fi.is_dir() {
                continue;
            }

            typ = FileMode(FileMode::from_metadata(&fi).0 & FileMode::TYPE.0);
        }
        if let Err(err) = f(String::from_utf8_lossy(&name).to_string(), typ) {
            if s3lite_errkit::has(&err, &StorageError::DoneForNow) {
                // fn() requested to return by caller.
                return Ok(());
            }
        }
    }

    Ok(())
}

// Return count entries at the directory dirPath and all entries
// if count is set to -1
pub fn readDirWithOpts(host: &dyn XlStorageHost, dirPath: &str, opts: readDirOpts) -> Result<Vec<String>> {
    let mut entries: Vec<String> = Vec::new();
    let fd = match openFileWithFD(host, dirPath, readMode, FileMode(0o666)) {
        Ok(fd) => fd,
        Err(err) => {
            if !osIsPermission(&err) {
                return Err(osErrToFileErr(err).unwrap());
            }
            // There may be permission error when dirPath
            // is at the root of the disk mount that may
            // not have the permissions to avoid 'noatime'
            match openFileWithFD(host, dirPath, oflag::RDONLY, FileMode(0o666)) {
                Ok(fd) => fd,
                Err(err) => {
                    return Err(osErrToFileErr(err).unwrap());
                }
            }
        }
    };
    let _closeFd = scopeguard::guard(fd, |fd| unsafe {
        libc::close(fd);
    });

    let mut bufg = scopeguard::guard(direntPool.Get(), |b| direntPool.Put(b));
    let buf: &mut Vec<u8> = &mut *bufg;

    let mut nameTmp = scopeguard::guard(direntNamePool.Get(), |b| direntNamePool.Put(b));
    let tmp: &mut Vec<u8> = &mut *nameTmp;

    let mut boff: usize = 0; // starting read position in buf
    let mut nbuf: isize = 0; // end valid data in buf

    let mut count = opts.count;

    while count != 0 {
        if boff as isize >= nbuf {
            boff = 0;
            let stop = host.os_metrics().time(osMetricReadDirent);
            let r = readDirent(fd, &mut buf[..]);
            stop();
            match r {
                Ok(n) => {
                    nbuf = n;
                }
                Err(err) => {
                    if isSysErrNotDir(&err) {
                        return Err(anyhow::Error::new(StorageError::FileNotFound));
                    }
                    return Err(osErrToFileErr(err).unwrap());
                }
            }
            if nbuf <= 0 {
                break;
            }
        }
        let (consumed, name, mut typ) = parseDirEnt(&buf[boff..nbuf as usize])?;
        boff += consumed;
        if name.len() == 0 || name == b"." || name == b".." {
            continue;
        }

        // Fallback for filesystems (like old XFS) that don't
        // support Dirent.Type and have DT_UNKNOWN (0) there
        // instead.
        if typ == unexpectedFileMode || typ.0 & FileMode::SYMLINK.0 == FileMode::SYMLINK.0 {
            let fi = match Stat(host, &pathJoin(&[dirPath, &String::from_utf8_lossy(&name)])) {
                Ok(fi) => fi,
                Err(err) => {
                    // It got deleted in the meantime, not found
                    // or returns too many symlinks ignore this
                    // file/directory.
                    if osIsNotExist(&err) || isSysErrPathNotFound(&err) || isSysErrTooManySymlinks(&err) {
                        continue;
                    }
                    return Err(err);
                }
            };

            // Ignore symlinked directories.
            if !opts.followDirSymlink && typ.0 & FileMode::SYMLINK.0 == FileMode::SYMLINK.0 && fi.is_dir() {
                continue;
            }

            typ = FileMode(FileMode::from_metadata(&fi).0 & FileMode::TYPE.0);
        }

        let mut nameStr = String::new();
        if typ.is_regular() {
            nameStr = String::from_utf8_lossy(&name).to_string();
        } else if typ.is_dir() {
            // Use temp buffer to append a slash to avoid string concat.
            tmp.truncate(0);
            tmp.extend_from_slice(&name);
            tmp.push(b'/'); // SlashSeparator
            nameStr = String::from_utf8_lossy(&tmp[..]).to_string();
        }

        count -= 1;
        entries.push(nameStr);
    }

    Ok(entries)
}

pub fn globalSync(host: &dyn XlStorageHost) {
    let _defer = scopeguard::guard(host.os_metrics().time(osMetricSync), |f| f());
    unsafe {
        libc::sync();
    }
}
