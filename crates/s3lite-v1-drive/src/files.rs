//! The file system as the drive uses it, so that every call of it can be made to fail.

use std::io::{self, Read};
use std::path::Path;
use std::time::SystemTime;

#[derive(Debug, Clone, Copy)]
pub(crate) struct Info {
    pub directory: bool,
    pub file: bool,
    pub length: u64,
    pub mode: u32,
    pub modified: Option<SystemTime>,
}

#[derive(Debug, Clone)]
pub(crate) struct Entry {
    pub name: String,
    pub directory: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// The file must not exist.
    New,
    Replace,
    Append,
}

pub(crate) trait Files: Send + Sync {
    fn info(&self, path: &Path) -> io::Result<Info>;

    /// Names that are UTF-8, links to directories left out.
    fn entries(&self, path: &Path) -> io::Result<Vec<Entry>>;

    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;

    fn open(&self, path: &Path, offset: u64) -> io::Result<Box<dyn Read + Send>>;

    fn write(&self, path: &Path, source: &mut dyn Read, mode: Mode) -> io::Result<u64>;

    /// Flushes a file or a directory.
    fn sync(&self, path: &Path) -> io::Result<()>;

    /// Flushes every file system of this server.
    fn sync_file_systems(&self);

    fn make_dir(&self, path: &Path) -> io::Result<()>;

    fn make_dirs(&self, path: &Path) -> io::Result<()>;

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;

    /// Gives a file a second name; both stay valid.
    fn hard_link(&self, from: &Path, to: &Path) -> io::Result<()>;

    /// Whether the path itself is a symbolic link; what is not there is none.
    fn is_link(&self, path: &Path) -> io::Result<bool>;

    fn remove_file(&self, path: &Path) -> io::Result<()>;

    fn remove_dir(&self, path: &Path) -> io::Result<()>;

    fn remove_tree(&self, path: &Path) -> io::Result<()>;

    fn attribute(&self, path: &Path, name: &str) -> io::Result<Option<Vec<u8>>>;

    fn set_attribute(&self, path: &Path, name: &str, value: &[u8]) -> io::Result<()>;
}
