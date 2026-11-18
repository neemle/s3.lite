//! Contract of `fsops`: creation modes, file-or-directory `remove`, forgiving `remove_all`, the flag word of `open_file`.
use super::*;
use crate::tests::TempDir;
use std::io::ErrorKind;

fn scratch(name: &str) -> TempDir {
    TempDir::new(name)
}

#[test]
fn mkdir_creates_one_level_and_refuses_existing_or_missing_parent() {
    let directory = scratch("mkdir");
    mkdir(directory.path().join("a"), 0o755).unwrap();
    assert!(directory.path().join("a").is_dir());
    assert_eq!(mkdir(directory.path().join("a"), 0o755).unwrap_err().kind(), ErrorKind::AlreadyExists);
    assert_eq!(mkdir(directory.path().join("x/y"), 0o755).unwrap_err().kind(), ErrorKind::NotFound);
    {
        use std::os::unix::fs::PermissionsExt;
        mkdir(directory.path().join("private"), 0o700).unwrap();
        assert_eq!(std::fs::metadata(directory.path().join("private")).unwrap().permissions().mode() & 0o777, 0o700);
    }
}

#[test]
fn remove_takes_files_symlinks_and_empty_directories_only() {
    let directory = scratch("remove");
    std::fs::write(directory.path().join("file"), b"x").unwrap();
    remove(directory.path().join("file")).unwrap();
    assert!(!directory.path().join("file").exists());
    std::fs::create_dir(directory.path().join("empty")).unwrap();
    remove(directory.path().join("empty")).unwrap();
    std::fs::create_dir_all(directory.path().join("full/inner")).unwrap();
    assert!(remove(directory.path().join("full")).is_err(), "a non-empty directory stays");
    assert!(directory.path().join("full/inner").is_dir());
    assert_eq!(remove(directory.path().join("missing")).unwrap_err().kind(), ErrorKind::NotFound);
    {
        std::os::unix::fs::symlink(directory.path().join("full"), directory.path().join("link")).unwrap();
        remove(directory.path().join("link")).unwrap();
        assert!(directory.path().join("full").is_dir(), "the target of a removed symlink is untouched");
    }
}

#[test]
fn remove_below_a_file_reports_the_error_of_the_file_removal() {
    let directory = scratch("remove-notdir");
    std::fs::write(directory.path().join("file"), b"x").unwrap();
    let error = remove(directory.path().join("file/child")).unwrap_err();
    assert_eq!(error.raw_os_error(), Some(libc::ENOTDIR));
}

#[test]
fn remove_all_is_forgiving_about_missing_paths_and_does_not_follow_symlinks() {
    let directory = scratch("remove_all");
    remove_all(directory.path().join("missing")).unwrap();
    remove_all(std::path::PathBuf::new()).unwrap();
    std::fs::create_dir_all(directory.path().join("tree/a/b")).unwrap();
    std::fs::write(directory.path().join("tree/a/b/file"), b"x").unwrap();
    remove_all(directory.path().join("tree")).unwrap();
    assert!(!directory.path().join("tree").exists());
    std::fs::write(directory.path().join("single"), b"x").unwrap();
    remove_all(directory.path().join("single")).unwrap();
    assert!(!directory.path().join("single").exists());
    {
        std::fs::create_dir_all(directory.path().join("keep")).unwrap();
        std::fs::write(directory.path().join("keep/file"), b"x").unwrap();
        std::os::unix::fs::symlink(directory.path().join("keep"), directory.path().join("link")).unwrap();
        remove_all(directory.path().join("link")).unwrap();
        assert!(directory.path().join("keep/file").exists());
    }
}

#[test]
fn remove_all_reports_errors_other_than_a_missing_path() {
    let directory = scratch("remove_all-notdir");
    std::fs::write(directory.path().join("file"), b"x").unwrap();
    let error = remove_all(directory.path().join("file/child")).unwrap_err();
    assert_eq!(error.raw_os_error(), Some(libc::ENOTDIR));
}

#[test]
fn open_file_maps_the_flag_word_to_open2_semantics() {
    use oflag::*;
    use std::io::{Read, Write};
    let directory = scratch("open_file");
    let path = directory.path().join("file");
    assert_eq!(open_file(&path, RDONLY, 0).unwrap_err().kind(), ErrorKind::NotFound);
    let mut file = open_file(&path, CREATE | WRONLY | EXCL, 0o644).unwrap();
    file.write_all(b"abc").unwrap();
    assert_eq!(open_file(&path, CREATE | WRONLY | EXCL, 0o644).unwrap_err().kind(), ErrorKind::AlreadyExists);
    open_file(&path, CREATE | WRONLY | APPEND, 0o644).unwrap().write_all(b"def").unwrap();
    let mut text = String::new();
    open_file(&path, RDONLY, 0).unwrap().read_to_string(&mut text).unwrap();
    assert_eq!(text, "abcdef");
    open_file(&path, CREATE | WRONLY | TRUNC, 0o644).unwrap();
    assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
    {
        use std::os::unix::fs::PermissionsExt;
        let private_path = directory.path().join("private");
        open_file(&private_path, CREATE | WRONLY, 0o600).unwrap();
        assert_eq!(std::fs::metadata(&private_path).unwrap().permissions().mode() & 0o777, 0o600);
    }
}

#[test]
fn close_reports_success_for_an_open_file() {
    let directory = scratch("close");
    let file = open_file(directory.path().join("file"), oflag::CREATE | oflag::WRONLY, 0o644).unwrap();
    close(file).unwrap();
}

#[test]
fn read_at_fills_the_buffer_and_reports_a_short_count_at_the_end() {
    let directory = scratch("read_at");
    std::fs::write(directory.path().join("file"), b"0123456789").unwrap();
    let file = std::fs::File::open(directory.path().join("file")).unwrap();
    let mut buffer = [0u8; 4];
    assert_eq!(read_at(&file, &mut buffer, 3).unwrap(), 4);
    assert_eq!(&buffer, b"3456");
    assert_eq!(read_at(&file, &mut buffer, 8).unwrap(), 2);
    assert_eq!(&buffer[..2], b"89");
    assert_eq!(read_at(&file, &mut buffer, 10).unwrap(), 0);
}

#[test]
fn open_file_read_write_mode_and_passed_through_flags() {
    use std::os::unix::io::AsRawFd;
    let directory = scratch("open_file_rdwr");
    let path = directory.path().join("file");
    std::fs::write(&path, b"abc").unwrap();
    let mut file = open_file(&path, oflag::RDWR, 0).unwrap();
    let mut text = String::new();
    std::io::Read::read_to_string(&mut file, &mut text).unwrap();
    std::io::Write::write_all(&mut file, b"def").unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"abcdef");
    // SAFETY: F_GETFD takes no pointer.
    let descriptor_flags = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETFD) };
    assert_ne!(descriptor_flags & libc::FD_CLOEXEC, 0, "descriptors are close-on-exec");
    std::os::unix::fs::symlink(&path, directory.path().join("link")).unwrap();
    let error = open_file(directory.path().join("link"), oflag::RDONLY | libc::O_NOFOLLOW, 0).unwrap_err();
    assert_eq!(error.raw_os_error(), Some(libc::ELOOP), "bits outside oflag reach open(2)");
}

#[test]
fn close_descriptor_reports_the_os_error_of_a_bad_descriptor() {
    assert_eq!(close_descriptor(i32::MAX - 1).unwrap_err().raw_os_error(), Some(libc::EBADF));
}

/// A `FileExt` that answers `read_at` from a script, one entry per call.
struct Scripted(std::cell::RefCell<std::collections::VecDeque<io::Result<&'static [u8]>>>);

impl FileExt for Scripted {
    fn read_at(&self, buffer: &mut [u8], _offset: u64) -> io::Result<usize> {
        let answer = self.0.borrow_mut().pop_front().expect("the script is long enough")?;
        buffer[..answer.len()].copy_from_slice(answer);
        Ok(answer.len())
    }

    fn write_at(&self, _buffer: &[u8], _offset: u64) -> io::Result<usize> {
        unreachable!("read_at never writes")
    }
}

#[test]
fn read_at_retries_an_interrupted_read_and_collects_partial_reads() {
    let script = [Err(io::Error::from(ErrorKind::Interrupted)), Ok(&b"ab"[..]), Ok(&b"cd"[..]), Ok(&b""[..])];
    let file = Scripted(std::cell::RefCell::new(script.into()));
    let mut buffer = [0u8; 8];
    assert_eq!(read_at(&file, &mut buffer, 0).unwrap(), 4);
    assert_eq!(&buffer[..4], b"abcd");
}

#[test]
fn read_at_stops_reading_when_the_buffer_is_full() {
    let file = Scripted(std::cell::RefCell::new([Ok(&b"ab"[..]), Ok(&b"cd"[..])].into()));
    let mut buffer = [0u8; 4];
    assert_eq!(read_at(&file, &mut buffer, 0).unwrap(), 4);
    assert_eq!(&buffer, b"abcd");
    assert!(file.0.borrow().is_empty(), "no read past the full buffer");
}

#[test]
fn read_at_returns_the_error_of_the_read() {
    let file = Scripted(std::cell::RefCell::new([Ok(&b"ab"[..]), Err(io::Error::from(ErrorKind::PermissionDenied))].into()));
    let mut buffer = [0u8; 8];
    assert_eq!(read_at(&file, &mut buffer, 0).unwrap_err().kind(), ErrorKind::PermissionDenied);
}
