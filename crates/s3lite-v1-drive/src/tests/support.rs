use super::fakes::{FakeLayout, FakeMetadata, FakeOldest, FakeShards, Fuse, SYSTEM};
use crate::files::{Entry, Files, Info, Mode};
use crate::local::LocalFiles;
use crate::{DriveSettings, Formats, V1Drive};
use s3lite_ports::ports::drive::Drive;
use s3lite_stored_model::{DrivePosition, InlineData, Journal, Location, NewVersion, Version};
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

/// The file system with a fuse, and a record of what was asked of it.
pub struct FaultyFiles {
    pub fuse: Fuse,
    pub kind: Mutex<ErrorKind>,
    pub log: Mutex<Vec<String>>,
    /// The calls that are left before a flag of cancellation is set, as when the caller gives up half way.
    pub trip: Mutex<Option<(isize, Arc<AtomicBool>)>>,
}

impl FaultyFiles {
    fn call(&self, what: &str, path: &Path) -> io::Result<()> {
        self.log.lock().unwrap().push(format!("{what} {}", path.display()));
        if let Some((left, flag)) = self.trip.lock().unwrap().as_mut() {
            if *left == 0 {
                flag.store(true, std::sync::atomic::Ordering::SeqCst);
            } else {
                *left -= 1;
            }
        }
        if self.fuse.blows() {
            return Err(io::Error::from(*self.kind.lock().unwrap()));
        }
        Ok(())
    }
}

impl Files for FaultyFiles {
    fn info(&self, path: &Path) -> io::Result<Info> {
        self.call("info", path).and_then(|()| LocalFiles.info(path))
    }

    fn entries(&self, path: &Path) -> io::Result<Vec<Entry>> {
        self.call("entries", path).and_then(|()| LocalFiles.entries(path))
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.call("read", path).and_then(|()| LocalFiles.read(path))
    }

    fn open(&self, path: &Path, offset: u64) -> io::Result<Box<dyn Read + Send>> {
        self.call("open", path)?;
        let inner = LocalFiles.open(path, offset)?;
        let fuse = self.fuse.clone();
        Ok(Box::new(FaultyReader { inner, fuse }))
    }

    fn write(&self, path: &Path, source: &mut dyn Read, mode: Mode) -> io::Result<u64> {
        self.call("write", path).and_then(|()| LocalFiles.write(path, source, mode))
    }

    fn sync(&self, path: &Path) -> io::Result<()> {
        self.call("sync", path).and_then(|()| LocalFiles.sync(path))
    }

    fn sync_file_systems(&self) {
        self.log.lock().unwrap().push("sync_file_systems".to_string());
        LocalFiles.sync_file_systems();
    }

    fn make_dir(&self, path: &Path) -> io::Result<()> {
        self.call("make_dir", path).and_then(|()| LocalFiles.make_dir(path))
    }

    fn make_dirs(&self, path: &Path) -> io::Result<()> {
        self.call("make_dirs", path).and_then(|()| LocalFiles.make_dirs(path))
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.call("rename", to).and_then(|()| LocalFiles.rename(from, to))
    }

    fn hard_link(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.call("hard_link", to).and_then(|()| LocalFiles.hard_link(from, to))
    }

    fn is_link(&self, path: &Path) -> io::Result<bool> {
        self.call("is_link", path).and_then(|()| LocalFiles.is_link(path))
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.call("remove_file", path).and_then(|()| LocalFiles.remove_file(path))
    }

    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        self.call("remove_dir", path).and_then(|()| LocalFiles.remove_dir(path))
    }

    fn remove_tree(&self, path: &Path) -> io::Result<()> {
        self.call("remove_tree", path).and_then(|()| LocalFiles.remove_tree(path))
    }

    fn attribute(&self, path: &Path, name: &str) -> io::Result<Option<Vec<u8>>> {
        self.call("attribute", path).and_then(|()| LocalFiles.attribute(path, name))
    }

    fn set_attribute(&self, path: &Path, name: &str, value: &[u8]) -> io::Result<()> {
        self.call("set_attribute", path).and_then(|()| LocalFiles.set_attribute(path, name, value))
    }
}

/// A file whose reads can be made to fail.
pub struct FaultyReader {
    pub inner: Box<dyn Read + Send>,
    pub fuse: Fuse,
}

impl Read for FaultyReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.fuse.blows() {
            return Err(io::Error::other("fuse"));
        }
        self.inner.read(buffer)
    }
}

/// A formatted drive in a temporary directory with a volume `bucket`.
pub struct Rig {
    pub base: TempDir,
    pub fuse: Fuse,
    pub files: Arc<FaultyFiles>,
    pub drive: V1Drive,
}

pub const AT_A: DrivePosition = DrivePosition { set: 0, drive: 0 };

pub fn formats(fuse: &Fuse) -> Formats {
    Formats {
        layout: Arc::new(FakeLayout::new(fuse.clone())),
        metadata: Arc::new(FakeMetadata::new(fuse.clone())),
        shards: Arc::new(FakeShards::new(fuse.clone())),
        oldest: Arc::new(FakeOldest::new(fuse.clone())),
    }
}

pub fn faulty(fuse: &Fuse) -> Arc<FaultyFiles> {
    Arc::new(FaultyFiles {
        fuse: fuse.clone(),
        kind: Mutex::new(ErrorKind::Other),
        log: Mutex::new(Vec::new()),
        trip: Mutex::new(None),
    })
}

pub fn settings(root: PathBuf) -> DriveSettings {
    DriveSettings {
        root,
        position: Some(AT_A),
        writer_stamp: 7,
        global_sync: false,
    }
}

pub fn put_file(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

impl Rig {
    pub fn new() -> Self {
        Self::formatted(b"drive:a")
    }

    /// A drive that is laid out as the first servers laid theirs, which may still hold objects of the oldest form.
    pub fn first() -> Self {
        Self::formatted(b"drive:a;CRCMOD")
    }

    fn formatted(format: &[u8]) -> Self {
        let base = tempfile::tempdir().unwrap();
        let root = base.path().join("drive");
        put_file(&root.join(SYSTEM).join("format.json"), format);
        let fuse = Fuse::quiet();
        let files = faulty(&fuse);
        let drive = V1Drive::open_on(files.clone(), settings(root), formats(&fuse)).unwrap();
        drive.make_volume("bucket").unwrap();
        Self {
            base,
            fuse,
            files,
            drive,
        }
    }

    pub fn path(&self, below: &str) -> PathBuf {
        self.base.path().join("drive").join(below)
    }

    pub fn exists(&self, below: &str) -> bool {
        self.path(below).exists()
    }

    pub fn put(&self, below: &str, bytes: &[u8]) {
        put_file(&self.path(below), bytes);
    }

    pub fn entries(&self, below: &str) -> usize {
        std::fs::read_dir(self.path(below)).map_or(0, Iterator::count)
    }

    pub fn write(&self, key: &str, version: Version) {
        self.write_inline(key, version, None);
    }

    pub fn write_inline(&self, key: &str, version: Version, inline: Option<&[u8]>) {
        let write = NewVersion {
            version,
            inline: inline.map(<[u8]>::to_vec),
            first: false,
        };
        self.drive.write_version(at(key), write, &live()).unwrap();
    }

    pub fn logged(&self) -> Vec<String> {
        self.files.log.lock().unwrap().clone()
    }

    pub fn forget_log(&self) {
        self.files.log.lock().unwrap().clear();
    }
}

pub fn at(path: &str) -> Location<'_> {
    Location::new("bucket", path)
}

pub fn live() -> AtomicBool {
    AtomicBool::new(false)
}

pub fn abandoned() -> AtomicBool {
    AtomicBool::new(true)
}

impl Rig {
    /// Changes the record of `key` behind the back of the drive.
    pub fn doctor(&self, key: &str, change: impl FnOnce(&mut Journal)) {
        let format = &self.drive.formats.metadata;
        let record = format!("bucket/{key}/xl.meta");
        let mut journal = format.decode(&std::fs::read(self.path(&record)).unwrap()).unwrap();
        change(&mut journal);
        self.put(&record, &format.encode(&journal).unwrap());
    }

    /// Leaves an inline entry that no version of `key` reads.
    pub fn orphan_inline(&self, key: &str) {
        self.doctor(key, |journal| {
            journal.inline.push(InlineData {
                key: vec![9; 16],
                shard: b"orphan".to_vec(),
            });
        });
    }
}
