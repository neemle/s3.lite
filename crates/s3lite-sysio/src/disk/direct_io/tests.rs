//! O_DIRECT opens and fdatasync.
use super::*;
use crate::disk::aligned_block;
use crate::tests::TempDir;
use std::io::{Read, Write};
use std::mem::ManuallyDrop;
use std::os::unix::io::FromRawFd;

fn fd_flags(file: &File) -> i32 {
    // SAFETY: F_GETFL takes no pointer.
    unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETFL, 0) }
}

/// A descriptor number no process can have open (above any RLIMIT_NOFILE), never closed by us.
fn bad_fd() -> ManuallyDrop<File> {
    // SAFETY: the descriptor is not open, so nothing else owns it; ManuallyDrop keeps it from being closed.
    ManuallyDrop::new(unsafe { File::from_raw_fd(i32::MAX - 1) })
}

/// An O_PATH descriptor: F_GETFL works, F_SETFL and fdatasync fail with EBADF.
fn path_only(path: &str) -> File {
    std::fs::OpenOptions::new().read(true).custom_flags(libc::O_PATH).open(path).unwrap()
}

fn errno(error: &anyhow::Error) -> Option<i32> {
    error.downcast_ref::<std::io::Error>().unwrap().raw_os_error()
}

/// Some file systems (tmpfs before Linux 6.6) refuse O_DIRECT at open time with EINVAL.
fn open_direct(path: &str, flag: i32, perm: u32) -> Option<File> {
    match open_file_direct_io(path, flag, perm) {
        Ok(file) => Some(file),
        Err(error) => {
            assert_eq!(errno(&error), Some(libc::EINVAL), "only 'O_DIRECT unsupported' may be tolerated: {error}");
            None
        }
    }
}

#[test]
fn a_direct_open_reads_an_existing_file_with_the_direct_flag_set() {
    let directory = TempDir::new("direct-r");
    let path = directory.write("f", &"x".repeat(4096));
    if let Some(mut file) = open_direct(&path, libc::O_RDONLY, 0o644) {
        assert_ne!(fd_flags(&file) & libc::O_DIRECT, 0);
        let mut buffer = aligned_block(4096);
        assert_eq!(file.read(&mut buffer).unwrap(), 4096);
        assert!(buffer.iter().all(|&byte| byte == b'x'));
    }
}

#[test]
fn a_direct_open_creates_and_writes_aligned_blocks() {
    let directory = TempDir::new("direct-w");
    let path = directory.join("new");
    if let Some(mut file) = open_direct(&path, libc::O_WRONLY | libc::O_CREAT, 0o640) {
        let mut buffer = aligned_block(4096);
        buffer.iter_mut().for_each(|byte| *byte = 0xAB);
        file.write_all(&buffer).unwrap();
        drop(file);
        assert_eq!(std::fs::read(&path).unwrap(), vec![0xAB; 4096]);
    }
}

#[test]
fn a_direct_open_reports_a_missing_file() {
    let directory = TempDir::new("direct-missing");
    let error = open_file_direct_io(&directory.join("absent"), libc::O_RDONLY, 0o644).unwrap_err();
    assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::NotFound);
}

#[test]
fn disabling_direct_io_clears_the_flag_and_keeps_the_rest() {
    let directory = TempDir::new("direct-off");
    let path = directory.write("f", "data");
    let opened = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_DIRECT | libc::O_NONBLOCK).open(&path);
    let file = match opened {
        Ok(file) => file,
        Err(error) => {
            assert_eq!(error.raw_os_error(), Some(libc::EINVAL));
            return;
        }
    };
    assert_ne!(fd_flags(&file) & libc::O_DIRECT, 0);
    disable_direct_io(&file).unwrap();
    assert_eq!(fd_flags(&file) & libc::O_DIRECT, 0);
    assert_ne!(fd_flags(&file) & libc::O_NONBLOCK, 0, "other status flags survive");
}

#[test]
fn disabling_direct_io_on_a_plain_file_changes_nothing() {
    let directory = TempDir::new("direct-plain");
    let file = File::open(directory.write("f", "x")).unwrap();
    let before = fd_flags(&file);
    disable_direct_io(&file).unwrap();
    assert_eq!(fd_flags(&file), before);
}

#[test]
fn disabling_direct_io_reports_a_bad_descriptor_and_a_failing_set_flags() {
    assert_eq!(errno(&disable_direct_io(&bad_fd()).unwrap_err()), Some(libc::EBADF));
    let directory = TempDir::new("direct-opath");
    assert_eq!(errno(&disable_direct_io(&path_only(&directory.write("file", "x"))).unwrap_err()), Some(libc::EBADF));
}

#[test]
fn fdatasync_flushes_written_data_and_reports_bad_descriptors() {
    let directory = TempDir::new("fdatasync");
    let path = directory.join("f");
    let mut file = std::fs::OpenOptions::new().write(true).create(true).truncate(true).open(&path).unwrap();
    file.write_all(b"hello").unwrap();
    fdatasync(&file).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"hello");
    assert_eq!(errno(&fdatasync(&bad_fd()).unwrap_err()), Some(libc::EBADF));
    assert_eq!(errno(&fdatasync(&path_only(&path)).unwrap_err()), Some(libc::EBADF));
}
