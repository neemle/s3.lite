//! The reference bit layout of `FileMode` and the translation of POSIX modes and real files.
use super::*;
use crate::tests::TempDir;
use std::os::unix::fs::PermissionsExt;

#[test]
fn the_type_bits_have_the_reference_layout() {
    assert_eq!(FileMode::DIR.0, 0x8000_0000);
    assert_eq!(FileMode::SYMLINK.0, 0x0800_0000);
    assert_eq!(FileMode::DEVICE.0, 0x0400_0000);
    assert_eq!(FileMode::NAMED_PIPE.0, 0x0200_0000);
    assert_eq!(FileMode::SOCKET.0, 0x0100_0000);
    assert_eq!(FileMode::TYPE.0, 0x8000_0000 | 0x0800_0000 | 0x0400_0000 | 0x0200_0000 | 0x0100_0000 | 0x0020_0000);
}

#[test]
fn predicates_look_at_the_type_bits_only() {
    assert!(FileMode(FileMode::DIR.0 | 0o755).is_dir());
    assert!(!FileMode(0o755).is_dir());
    assert!(FileMode(0o644).is_regular());
    assert!(FileMode(FileMode::SETUID.0 | 0o755).is_regular(), "setuid is not a type");
    assert!(!FileMode::SYMLINK.is_regular());
    assert!(!FileMode(FileMode::CHAR_DEVICE.0).is_regular());
}

#[test]
fn every_posix_file_type_maps_to_its_reference_type_bits() {
    let cases = [
        (libc::S_IFREG, 0),
        (libc::S_IFDIR, FileMode::DIR.0),
        (libc::S_IFLNK, FileMode::SYMLINK.0),
        (libc::S_IFBLK, FileMode::DEVICE.0),
        (libc::S_IFCHR, FileMode::DEVICE.0 | FileMode::CHAR_DEVICE.0),
        (libc::S_IFIFO, FileMode::NAMED_PIPE.0),
        (libc::S_IFSOCK, FileMode::SOCKET.0),
    ];
    for (posix, reference) in cases {
        assert_eq!(FileMode::from_posix(posix | 0o640), FileMode(reference | 0o640), "st_mode {posix:#o}");
    }
}

#[test]
fn setuid_setgid_and_sticky_are_translated_and_the_permission_bits_kept() {
    assert_eq!(FileMode::from_posix(libc::S_IFREG | libc::S_ISUID | 0o755), FileMode(FileMode::SETUID.0 | 0o755));
    assert_eq!(FileMode::from_posix(libc::S_IFREG | libc::S_ISGID | 0o755), FileMode(FileMode::SETGID.0 | 0o755));
    assert_eq!(FileMode::from_posix(libc::S_IFDIR | libc::S_ISVTX | 0o777), FileMode(FileMode::DIR.0 | FileMode::STICKY.0 | 0o777));
    assert_eq!(FileMode::from_posix(libc::S_IFREG | libc::S_ISUID | libc::S_ISGID | libc::S_ISVTX | 0o777), FileMode(FileMode::SETUID.0 | FileMode::SETGID.0 | FileMode::STICKY.0 | 0o777));
}

#[test]
fn real_files_report_their_type_and_permissions() {
    let directory = TempDir::new("fsmode");
    let file = directory.write("file", "x");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640)).unwrap();
    assert_eq!(FileMode::from_metadata(&std::fs::metadata(&file).unwrap()), FileMode(0o640));
    assert_eq!(FileMode::from_metadata(&std::fs::metadata(directory.path()).unwrap()).0 & FileMode::TYPE.0, FileMode::DIR.0);
    let link = directory.join("link");
    std::os::unix::fs::symlink(&file, &link).unwrap();
    assert_eq!(FileMode::from_metadata(&std::fs::symlink_metadata(&link).unwrap()).0 & FileMode::TYPE.0, FileMode::SYMLINK.0);
    let fifo = std::ffi::CString::new(directory.join("fifo")).unwrap();
    // SAFETY: `fifo` is a NUL terminated path.
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    assert_eq!(FileMode::from_metadata(&std::fs::metadata(directory.join("fifo")).unwrap()).0 & FileMode::TYPE.0, FileMode::NAMED_PIPE.0);
    let _socket = std::os::unix::net::UnixListener::bind(directory.join("socket")).unwrap();
    assert_eq!(FileMode::from_metadata(&std::fs::metadata(directory.join("socket")).unwrap()).0 & FileMode::TYPE.0, FileMode::SOCKET.0);
    assert_eq!(FileMode::from_metadata(&std::fs::metadata("/dev/null").unwrap()).0 & FileMode::TYPE.0, FileMode::DEVICE.0 | FileMode::CHAR_DEVICE.0);
}

#[test]
fn a_mode_is_copyable_comparable_printable_and_zero_by_default() {
    let mode = FileMode(0o644);
    let copy = mode;
    assert_eq!(mode, copy.clone());
    assert_eq!(FileMode::default(), FileMode(0));
    assert_eq!(format!("{mode:?}"), "FileMode(420)");
}
