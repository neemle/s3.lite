//! PORT OF go-src/cmd/os_unix.go (358 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::sync::LazyLock;
use s3lite_sysio::fsops::oflag;
use crate::internal::bpool;
use crate::host::XlStorageHost;

// errno of the last failed libc call, as a Go syscall.Errno-like error.
fn last_errno() -> Error {
    anyhow::Error::from(std::io::Error::last_os_error())
}

// getdents64(2): reads directory entries (linux_dirent64 records) into `buf`; returns the number of bytes read (0 at
// the end of the directory).
fn read_dirent(fd: i32, buffer: &mut [u8]) -> Result<isize> {
    loop {
        let n = unsafe { libc::syscall(libc::SYS_getdents64, fd as libc::c_long, buffer.as_mut_ptr() as *mut libc::c_void, buffer.len() as libc::c_long) };
        if n >= 0 {
            return Ok(n as isize);
        }
        let error = std::io::Error::last_os_error();
        if error.kind() != std::io::ErrorKind::Interrupted {
            return Err(error.into());
        }
    }
}

pub fn access(_host: &dyn XlStorageHost, name: &str) -> Result<()> {
    // unix.Access(name, unix.F_OK)
    let cname = std::ffi::CString::new(name).map_err(|error| anyhow!("{error}"))?;
    let rc = unsafe { libc::access(cname.as_ptr(), libc::F_OK) };
    if rc != 0 {
        return Err(last_errno().context(format!("lstat {name}")));
    }
    Ok(())
}

// openFileWithFD return 'fd' based file descriptor
pub(crate) fn open_file_with_fd(host: &dyn XlStorageHost, name: &str, flag: i32, perm: FileMode) -> Result<i32> {
    // NOTE: Go's `defer updateOSMetrics(..)(err)` evaluates err at the defer statement (nil).
    let metric = if flag & WRITE_MODE == WRITE_MODE { OS_METRIC_OPEN_FILE_W_FD } else { OS_METRIC_OPEN_FILE_R_FD };
    let _defer = scopeguard::guard(update_os_metrics(host, metric, &[name]), |f: OsCallDone| f(None));
    let cname = std::ffi::CString::new(name).map_err(|error| anyhow!("{error}"))?;
    let fd = unsafe { libc::open(cname.as_ptr(), flag | libc::O_CLOEXEC, perm.0 as libc::c_uint) };
    if fd < 0 {
        let error = last_errno();
        return Err(error.context(format!("open {name}")));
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
pub fn os_mkdir_all(host: &dyn XlStorageHost, dir_path: &str, perm: FileMode, base_dir: &str) -> Result<()> {
    if base_dir != ""
        && base_dir.starts_with(dir_path) {
            return Ok(());
        }

    // Slow path: make sure parent exists and then call Mkdir for path.
    let db = dir_path.as_bytes();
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
        os_mkdir_all(host, &dir_path[..j - 1], perm.clone(), base_dir)?;
    }

    // Parent now exists; invoke Mkdir and use its result.
    if let Err(error) = mkdir(host, dir_path, perm) {
        if os_is_exist(&error) {
            return Ok(());
        }
        return Err(error);
    }

    Ok(())
}

// The buffer must be at least a block long.
// refer https://github.com/golang/go/issues/24015
const BLOCK_SIZE: usize = 8 << 10; // 8192

// By default at least 128 entries in single getdents call (1MiB buffer)
pub(crate) static DIRENT_POOL: LazyLock<bpool::Pool<Vec<u8>>> = LazyLock::new(|| {
    bpool::Pool {
        new: Some(Box::new(|| vec![0u8; BLOCK_SIZE * 128])),
        items: Default::default(),
    }
});

pub(crate) static DIRENT_NAME_POOL: LazyLock<bpool::Pool<Vec<u8>>> = LazyLock::new(|| {
    bpool::Pool {
        new: Some(Box::new(|| vec![0u8; BLOCK_SIZE])),
        items: Default::default(),
    }
});

// unexpectedFileMode is a sentinel (and bogus) os.FileMode
// value used to represent a syscall.DT_UNKNOWN Dirent.Type.
pub(crate) const UNEXPECTED_FILE_MODE: FileMode = FileMode(FileMode::NAMED_PIPE.0 | FileMode::SOCKET.0 | FileMode::DEVICE.0);

// d_type of a directory entry as a file mode; unexpectedFileMode for the types that are not handled here.
fn dirent_file_mode(d_type: u8) -> FileMode {
    match d_type {
        libc::DT_REG => FileMode(0),
        libc::DT_DIR => FileMode::DIR,
        libc::DT_LNK => FileMode::SYMLINK,
        // Skip all other file types. Revisit if/when this code needs
        // to handle such files, s3.lite is only interested in
        // files and directories.
        _ => UNEXPECTED_FILE_MODE,
    }
}

pub(crate) fn parse_dir_ent(buffer: &[u8]) -> Result<(usize, Vec<u8>, FileMode)> {
    // golang.org/issue/15653
    let dirent: &libc::dirent = unsafe { &*(buffer.as_ptr() as *const libc::dirent) };
    let reclen_end = std::mem::offset_of!(libc::dirent, d_reclen) + std::mem::size_of::<u16>();
    if buffer.len() < reclen_end {
        return Err(anyhow!("buf size of {} smaller than dirent header size {}", buffer.len(), reclen_end));
    }
    if buffer.len() < dirent.d_reclen as usize {
        return Err(anyhow!("buf size {} < record length {}", buffer.len(), dirent.d_reclen));
    }
    let consumed = dirent.d_reclen as usize;
    if dirent_inode(dirent) == 0 {
        // File absent in directory.
        return Ok((consumed, Vec::new(), FileMode(0)));
    }
    let typ = dirent_file_mode(dirent.d_type);

    let name_buf: &[u8] = unsafe {
        std::slice::from_raw_parts(dirent.d_name.as_ptr() as *const u8, std::mem::size_of_val(&dirent.d_name))
    };
    let name_len = dirent_namlen(dirent)?;

    Ok((consumed, name_buf[..name_len as usize].to_vec(), typ))
}

// Opens dirPath for reading. A permission error may happen when dirPath is at the root of the disk mount that may not
// have the permissions to avoid 'noatime', then it is opened once more without extra flags. The errors are returned
// mapped to the storage errors.
fn open_dir_fd(host: &dyn XlStorageHost, dir_path: &str) -> Result<i32> {
    let error = match open_file_with_fd(host, dir_path, READ_MODE, FileMode(0o666)) {
        Ok(fd) => return Ok(fd),
        Err(error) => error,
    };
    if !os_is_permission(&error) {
        return Err(os_err_to_file_err(error).unwrap());
    }
    open_file_with_fd(host, dir_path, oflag::RDONLY, FileMode(0o666)).map_err(|error| os_err_to_file_err(error).unwrap())
}

// Position in the getdents buffer: `boff` is the starting read position, `nbuf` the end of the valid data.
#[derive(Default)]
struct DirentCursor {
    boff: usize,
    nbuf: isize,
}

// Makes sure the buffer holds unread entries, reading the next batch of them when it is consumed; false at the end of
// the directory. The error is the raw one of getdents.
fn fill_dirent_buf(host: &dyn XlStorageHost, fd: i32, buffer: &mut [u8], current: &mut DirentCursor) -> Result<bool> {
    if (current.boff as isize) < current.nbuf {
        return Ok(true);
    }
    current.boff = 0;
    let stop = host.os_metrics().time(OS_METRIC_READ_DIRENT);
    let result = read_dirent(fd, buffer);
    stop();
    current.nbuf = result?;
    Ok(current.nbuf > 0)
}

// Takes the next entry out of the buffer; None for the entries that are not listed ("", "." and "..").
fn take_dirent(buffer: &[u8], current: &mut DirentCursor) -> Result<Option<(Vec<u8>, FileMode)>> {
    let (consumed, name, typ) = parse_dir_ent(&buffer[current.boff..current.nbuf as usize])?;
    current.boff += consumed;
    if name.is_empty() || name == b"." || name == b".." {
        return Ok(None);
    }
    Ok(Some((name, typ)))
}

// Fallback for filesystems (like old XFS) that don't support Dirent.Type and have DT_UNKNOWN (0) there instead, and
// for symlinks: the type comes from the target. None for the entries to be skipped.
fn resolve_dirent_type(
    host: &dyn XlStorageHost, dir_path: &str, name: &[u8], typ: FileMode, follow_dir_symlink: bool,
) -> Result<Option<FileMode>> {
    let is_symlink = typ.0 & FileMode::SYMLINK.0 == FileMode::SYMLINK.0;
    if typ != UNEXPECTED_FILE_MODE && !is_symlink {
        return Ok(Some(typ));
    }
    let file_info = match fetch_stat(host, &path_join(&[dir_path, &String::from_utf8_lossy(name)])) {
        Ok(file_info) => file_info,
        // It got deleted in the meantime, not found or returns too many symlinks ignore this file/directory.
        Err(error) if os_is_not_exist(&error) || is_sys_err_path_not_found(&error) || is_sys_err_too_many_symlinks(&error) => {
            return Ok(None);
        }
        Err(error) => return Err(error),
    };

    // Ignore symlinked directories.
    if !follow_dir_symlink && is_symlink && file_info.is_dir() {
        return Ok(None);
    }

    Ok(Some(FileMode(FileMode::from_metadata(&file_info).0 & FileMode::TYPE.0)))
}

// The result of readDirFn for an error of reading the directory entries.
fn read_dir_fn_read_err(err: Error) -> Result<()> {
    if is_sys_err_not_dir(&err) {
        return Ok(());
    }
    let err = os_err_to_file_err(err).unwrap();
    if s3lite_errkit::has(&err, &StorageError::FileNotFound) {
        return Ok(());
    }
    Err(err)
}

// readDirFn applies the fn() function on each entries at dirPath, doesn't recurse into
// the directory itself, if the dirPath doesn't exist this function doesn't return
// an error.
pub fn read_dir_fn(host: &dyn XlStorageHost, dir_path: &str, mut f: impl FnMut(String, FileMode) -> Result<()>) -> Result<()> {
    let fd = match open_dir_fd(host, dir_path) {
        Ok(fd) => fd,
        // A directory that does not exist is an empty listing.
        Err(error) if s3lite_errkit::has(&error, &StorageError::FileNotFound) => return Ok(()),
        Err(error) => return Err(error),
    };
    let _close_fd = scopeguard::guard(fd, |fd| unsafe {
        libc::close(fd);
    });

    let mut bufg = scopeguard::guard(DIRENT_POOL.get_value(), |buffer| DIRENT_POOL.put(buffer));
    let buffer: &mut Vec<u8> = &mut *bufg;
    let mut current = DirentCursor::default();

    loop {
        match fill_dirent_buf(host, fd, &mut buffer[..], &mut current) {
            Ok(true) => {}
            Ok(false) => break, // EOF
            Err(error) => return read_dir_fn_read_err(error),
        }
        let Some((name, typ)) = take_dirent(&buffer[..], &mut current)? else {
            continue;
        };
        let Some(typ) = resolve_dirent_type(host, dir_path, &name, typ, false)? else {
            continue;
        };
        if let Err(error) = f(String::from_utf8_lossy(&name).to_string(), typ)
            && s3lite_errkit::has(&error, &StorageError::DoneForNow)
        {
            // fn() requested to return by caller.
            return Ok(());
        }
    }

    Ok(())
}

// The listed name of an entry: regular files as they are, directories with a trailing slash, others empty.
fn dirent_list_name(name: &[u8], typ: FileMode, temporary: &mut Vec<u8>) -> String {
    if typ.is_regular() {
        return String::from_utf8_lossy(name).to_string();
    }
    if !typ.is_dir() {
        return String::new();
    }
    // Use temp buffer to append a slash to avoid string concat.
    temporary.truncate(0);
    temporary.extend_from_slice(name);
    temporary.push(b'/'); // SlashSeparator
    String::from_utf8_lossy(&temporary[..]).to_string()
}

// The error of readDirWithOpts for an error of reading the directory entries.
fn read_dir_opts_read_err(err: Error) -> Error {
    if is_sys_err_not_dir(&err) {
        return anyhow::Error::new(StorageError::FileNotFound);
    }
    os_err_to_file_err(err).unwrap()
}

// Return count entries at the directory dirPath and all entries
// if count is set to -1
pub(crate) fn read_dir_with_opts(host: &dyn XlStorageHost, dir_path: &str, options: ReadDirOpts) -> Result<Vec<String>> {
    let mut entries: Vec<String> = Vec::new();
    let fd = open_dir_fd(host, dir_path)?;
    let _close_fd = scopeguard::guard(fd, |fd| unsafe {
        libc::close(fd);
    });

    let mut bufg = scopeguard::guard(DIRENT_POOL.get_value(), |buffer| DIRENT_POOL.put(buffer));
    let buffer: &mut Vec<u8> = &mut *bufg;

    let mut name_tmp = scopeguard::guard(DIRENT_NAME_POOL.get_value(), |buffer| DIRENT_NAME_POOL.put(buffer));
    let temporary: &mut Vec<u8> = &mut *name_tmp;

    let mut current = DirentCursor::default();
    let mut count = options.count;

    while count != 0 {
        match fill_dirent_buf(host, fd, &mut buffer[..], &mut current) {
            Ok(true) => {}
            Ok(false) => break,
            Err(error) => return Err(read_dir_opts_read_err(error)),
        }
        let Some((name, typ)) = take_dirent(&buffer[..], &mut current)? else {
            continue;
        };
        let Some(typ) = resolve_dirent_type(host, dir_path, &name, typ, options.follow_dir_symlink)? else {
            continue;
        };

        count -= 1;
        entries.push(dirent_list_name(&name, typ, temporary));
    }

    Ok(entries)
}

pub(crate) fn global_sync(host: &dyn XlStorageHost) {
    let _defer = scopeguard::guard(host.os_metrics().time(OS_METRIC_SYNC), |f| f());
    unsafe {
        libc::sync();
    }
}
