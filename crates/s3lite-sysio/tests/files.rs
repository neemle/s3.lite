//! The file operations on a directory of the test: creating, opening by flags, reading at a place, removing.

use std::io::{ErrorKind, Write};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use s3lite_sysio::fsmode::FileMode;
use s3lite_sysio::fsops::{close, mkdir, oflag, open_file, read_at, remove, remove_all};

/// A new directory that is removed with its content at the end.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let path = std::env::temp_dir().join(format!("s3lite-sysio-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&path).expect("a scratch directory");
        Scratch(path)
    }

    fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn mode_of(path: &Path) -> FileMode {
    FileMode::from_metadata(&std::fs::symlink_metadata(path).expect("metadata"))
}

#[test]
fn the_mode_of_a_file_names_its_permissions() {
    let scratch = Scratch::new("modes");
    let directory = scratch.join("directory");
    mkdir(&directory, 0o700).expect("made");
    assert!(mode_of(&directory).is_dir() && !mode_of(&directory).is_regular());
    assert_eq!(
        mkdir(&directory, 0o700).expect_err("twice").kind(),
        ErrorKind::AlreadyExists
    );
    let file = scratch.join("file");
    std::fs::write(&file, b"x").expect("written");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o7640)).expect("set");
    let mode = mode_of(&file);
    // set-user, set-group and sticky are kept beside the permissions, in bits of their own
    assert_eq!(mode.0, 0o640 | (1 << 23) | (1 << 22) | (1 << 20));
    assert!(mode.is_regular() && !mode.is_dir());
}

#[test]
fn the_mode_of_a_link_a_socket_a_pipe_and_a_device_names_its_type() {
    let scratch = Scratch::new("types");
    let file = scratch.join("file");
    std::fs::write(&file, b"x").expect("written");
    let link = scratch.join("link");
    symlink(&file, &link).expect("a link");
    let socket = scratch.join("socket");
    let _listener = std::os::unix::net::UnixListener::bind(&socket).expect("a socket");
    let pipe = scratch.join("pipe");
    let made = std::process::Command::new("mkfifo")
        .arg(&pipe)
        .status()
        .expect("mkfifo");
    assert!(made.success());
    for (path, bit) in [(link, 1 << 27), (socket, 1 << 24), (pipe, 1 << 25)] {
        assert_eq!(mode_of(&path).0 & FileMode::TYPE.0, bit, "{}", path.display());
    }
    assert_eq!(
        mode_of(Path::new("/dev/null")).0 & FileMode::TYPE.0,
        (1 << 26) | (1 << 21)
    );
}

#[test]
fn a_file_is_opened_as_its_flags_say() {
    let scratch = Scratch::new("open");
    let path = scratch.join("file");
    let missing = open_file(&path, oflag::RDONLY, 0).expect_err("not there");
    assert_eq!(missing.kind(), ErrorKind::NotFound);
    let new = oflag::WRONLY | oflag::CREATE | oflag::EXCL;
    let mut file = open_file(&path, new, 0o600).expect("created");
    file.write_all(b"hello").expect("written");
    close(file).expect("closed");
    assert_eq!(
        open_file(&path, new, 0o600).expect_err("twice").kind(),
        ErrorKind::AlreadyExists
    );
    let mut file = open_file(&path, oflag::WRONLY | oflag::APPEND | oflag::CREATE, 0o600).expect("opened");
    file.write_all(b" world").expect("appended");
    let file = open_file(&path, oflag::RDONLY, 0).expect("opened");
    let mut buffer = [0u8; 8];
    assert_eq!(read_at(&file, &mut buffer, 6).expect("read"), 5);
    assert_eq!(&buffer[..5], b"world");
    assert!(read_at(&std::fs::File::open(&scratch.0).expect("a directory"), &mut buffer, 0).is_err());
    let truncating = oflag::WRONLY | oflag::TRUNC;
    close(open_file(&path, truncating, 0).expect("truncated")).expect("closed");
    assert_eq!(std::fs::metadata(&path).expect("metadata").len(), 0);
}

#[test]
fn removing_takes_files_empty_directories_and_whole_trees() {
    let scratch = Scratch::new("remove");
    let (directory, file) = (scratch.join("directory"), scratch.join("directory/file"));
    mkdir(&directory, 0o700).expect("made");
    std::fs::write(&file, b"x").expect("written");
    assert_eq!(
        remove(&directory).expect_err("not empty").kind(),
        ErrorKind::DirectoryNotEmpty
    );
    // a path through a file: the reason of the file removal is the one told
    assert_eq!(
        remove(file.join("below")).expect_err("no directory").kind(),
        ErrorKind::NotADirectory
    );
    remove(&file).expect("the file");
    remove(&directory).expect("the empty directory");
    assert_eq!(remove(&directory).expect_err("gone").kind(), ErrorKind::NotFound);
    std::fs::create_dir_all(scratch.join("tree/branch")).expect("a tree");
    std::fs::write(scratch.join("tree/branch/leaf"), b"x").expect("written");
    remove_all(scratch.join("tree")).expect("the tree");
    assert!(!scratch.join("tree").exists());
    remove_all(scratch.join("tree")).expect("already gone");
    remove_all("").expect("nothing named");
}

#[test]
fn removing_a_tree_that_is_a_single_file() {
    let scratch = Scratch::new("single");
    std::fs::write(scratch.join("single"), b"x").expect("written");
    remove_all(scratch.join("single")).expect("a file");
    std::fs::write(scratch.join("single"), b"x").expect("written");
    assert!(remove_all(scratch.join("single/below")).is_err());
}
