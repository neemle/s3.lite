//! O_DIRECT helpers, fdatasync and fadvise (Linux build of the module).
use super::super::*;
use crate::tests::TempDir;
use std::fs::File;
use std::io::{Read, Write};
use std::mem::ManuallyDrop;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::{AsRawFd, FromRawFd};

fn fd_flags(f: &File) -> i32 {
    unsafe { libc::fcntl(f.as_raw_fd(), libc::F_GETFL, 0) }
}

// A descriptor number no process can have open (above any RLIMIT_NOFILE), never closed by us.
fn bad_fd() -> ManuallyDrop<File> {
    ManuallyDrop::new(unsafe { File::from_raw_fd(i32::MAX - 1) })
}

// An O_PATH descriptor: F_GETFL works, F_SETFL / fdatasync / fadvise fail with EBADF.
fn path_only(path: &str) -> File {
    std::fs::OpenOptions::new().read(true).custom_flags(libc::O_PATH).open(path).unwrap()
}

fn errno(e: &anyhow::Error) -> Option<i32> {
    e.downcast_ref::<std::io::Error>().unwrap().raw_os_error()
}

// Some filesystems (tmpfs before Linux 6.6) refuse O_DIRECT at open time with EINVAL.
fn open_direct(path: &str, flag: i32, perm: u32) -> Option<File> {
    match OpenFileDirectIO(path, flag, perm) {
        Ok(f) => Some(f),
        Err(e) => {
            assert_eq!(errno(&e), Some(libc::EINVAL), "only 'O_DIRECT unsupported' may be tolerated: {e}");
            None
        }
    }
}

#[test]
fn o_direct_is_available_on_unix() {
    let supported = ODirectPlatform;
    assert!(supported);
}

#[test]
fn direct_open_reads_an_existing_file_with_the_direct_flag_set() {
    let d = TempDir::new("direct-r");
    let p = d.write("f", &"x".repeat(4096));
    if let Some(mut f) = open_direct(&p, libc::O_RDONLY, 0o644) {
        assert_ne!(fd_flags(&f) & libc::O_DIRECT, 0, "O_DIRECT is added on Linux");
        let mut buf = AlignedBlock(4096);
        assert_eq!(f.read(&mut buf).unwrap(), 4096);
        assert!(buf.iter().all(|&b| b == b'x'));
    }
}

#[test]
fn direct_open_creates_and_writes_aligned_blocks() {
    let d = TempDir::new("direct-w");
    let p = d.join("new");
    if let Some(mut f) = open_direct(&p, libc::O_WRONLY | libc::O_CREAT, 0o640) {
        let mut buf = AlignedBlock(4096);
        buf.iter_mut().for_each(|b| *b = 0xAB);
        f.write_all(&buf).unwrap();
        drop(f);
        assert_eq!(std::fs::read(&p).unwrap(), vec![0xAB; 4096]);
    }
}

#[test]
fn direct_open_reports_missing_files() {
    let d = TempDir::new("direct-missing");
    let e = OpenFileDirectIO(&d.join("absent"), libc::O_RDONLY, 0o644).unwrap_err();
    assert_eq!(e.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::NotFound);
}

#[test]
fn disable_direct_io_clears_the_flag_and_keeps_the_rest() {
    let d = TempDir::new("direct-off");
    let p = d.write("f", "data");
    let f = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_DIRECT | libc::O_NONBLOCK).open(&p);
    let f = match f {
        Ok(f) => f,
        Err(e) => {
            assert_eq!(e.raw_os_error(), Some(libc::EINVAL));
            return;
        }
    };
    assert_ne!(fd_flags(&f) & libc::O_DIRECT, 0);
    DisableDirectIO(&f).unwrap();
    assert_eq!(fd_flags(&f) & libc::O_DIRECT, 0);
    assert_ne!(fd_flags(&f) & libc::O_NONBLOCK, 0, "other status flags survive");
    DisableDirectIO(&f).unwrap();
}

#[test]
fn disable_direct_io_on_a_plain_file_is_a_noop() {
    let d = TempDir::new("direct-plain");
    let f = File::open(d.write("f", "x")).unwrap();
    let before = fd_flags(&f);
    DisableDirectIO(&f).unwrap();
    assert_eq!(fd_flags(&f), before);
}

#[test]
fn disable_direct_io_reports_bad_descriptors() {
    let e = DisableDirectIO(&bad_fd()).unwrap_err();
    assert_eq!(errno(&e), Some(libc::EBADF));
}

#[test]
fn disable_direct_io_reports_a_failing_set_flags() {
    let d = TempDir::new("direct-opath");
    let f = path_only(&d.write("f", "x"));
    let e = DisableDirectIO(&f).unwrap_err();
    assert_eq!(errno(&e), Some(libc::EBADF));
}

#[test]
fn aligned_block_is_an_aligned_zeroed_buffer_of_the_requested_size() {
    let b = AlignedBlock(16384);
    assert_eq!((b.len(), b.as_ptr() as usize % 4096), (16384, 0));
    assert!(b.iter().all(|&x| x == 0));
}

#[test]
fn fdatasync_flushes_written_data() {
    let d = TempDir::new("fdatasync");
    let p = d.join("f");
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).open(&p).unwrap();
    f.write_all(b"hello").unwrap();
    Fdatasync(&f).unwrap();
    assert_eq!(std::fs::read(&p).unwrap(), b"hello");
}

#[test]
fn fdatasync_reports_bad_descriptors() {
    let e = Fdatasync(&bad_fd()).unwrap_err();
    assert_eq!(errno(&e), Some(libc::EBADF));
    let d = TempDir::new("fdatasync-opath");
    let e = Fdatasync(&path_only(&d.write("f", "x"))).unwrap_err();
    assert_eq!(errno(&e), Some(libc::EBADF));
}

#[test]
fn fadvise_dont_need_accepts_regular_files() {
    let d = TempDir::new("fadvise");
    let f = File::open(d.write("f", "cached")).unwrap();
    FadviseDontNeed(&f).unwrap();
}

#[test]
fn fadvise_dont_need_reports_bad_descriptors_and_pipes() {
    let e = FadviseDontNeed(&bad_fd()).unwrap_err();
    assert_eq!(errno(&e), Some(libc::EBADF));
    let mut fds = [0i32; 2];
    assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
    let (r, w) = unsafe { (File::from_raw_fd(fds[0]), File::from_raw_fd(fds[1])) };
    let e = FadviseDontNeed(&r).unwrap_err();
    assert_eq!(errno(&e), Some(libc::ESPIPE));
    drop(w);
}
