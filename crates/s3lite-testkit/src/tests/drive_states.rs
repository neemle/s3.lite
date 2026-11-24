//! States of the drives of a node that the object layer has to cope with: an `xl.meta` that is cut short, garbage, gone, or
//! has more bytes than it should, parts that are missing or have a flipped byte, a drive that was left behind by a newer
//! write, objects that live on too few drives. They are made on the files of the drives, so every layer above sees them as
//! what a crash or a failing disk left behind.
//!
//! This is test-support code: it lives under `tests/` like the tests themselves, which keeps it out of the coverage of the crate.
use std::path::{Path, PathBuf};

/// The drives of a node, in the order of its endpoints (a pool of four drives after another).
#[derive(Clone)]
pub struct Drives {
    paths: Vec<PathBuf>,
}

/// One thing that is done to the entry of an object on a drive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Damage {
    /// `xl.meta` keeps its first ten bytes.
    CutMeta,
    /// `xl.meta` is replaced by bytes that are no metadata.
    GarbleMeta,
    /// `xl.meta` is followed by bytes that belong to nothing.
    AppendToMeta,
    /// `xl.meta` is gone, the directory of the object stays.
    RemoveMeta,
    /// The whole directory of the object is gone.
    RemoveEntry,
    /// The part files are gone, `xl.meta` stays.
    RemoveParts,
    /// A byte of every part file is flipped.
    FlipPartBytes,
    /// The part files are cut to a tenth of their size.
    CutParts,
}

/// Every kind of damage, for a scenario that visits them all.
pub const ALL_DAMAGE: [Damage; 8] = [Damage::CutMeta, Damage::GarbleMeta, Damage::AppendToMeta, Damage::RemoveMeta, Damage::RemoveEntry, Damage::RemoveParts, Damage::FlipPartBytes, Damage::CutParts];

impl Drives {
    pub fn of(paths: &[String]) -> Drives {
        Drives { paths: paths.iter().map(PathBuf::from).collect() }
    }

    /// The drives `first..first + count` (one pool of the node).
    pub fn slice(&self, first: usize, count: usize) -> Drives {
        Drives { paths: self.paths[first..first + count].to_vec() }
    }

    pub fn len(&self) -> usize {
        self.paths.len()
    }

    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }

    /// The directory of the object on a drive.
    pub fn entry(&self, drive: usize, bucket: &str, object: &str) -> PathBuf {
        self.paths[drive].join(bucket).join(object)
    }

    pub fn meta(&self, drive: usize, bucket: &str, object: &str) -> PathBuf {
        self.entry(drive, bucket, object).join("xl.meta")
    }

    /// Whether the drive keeps an entry of the object.
    pub fn has_entry(&self, drive: usize, bucket: &str, object: &str) -> bool {
        self.meta(drive, bucket, object).exists()
    }

    /// The part files of the object on a drive (`<data dir>/part.N`).
    pub fn parts(&self, drive: usize, bucket: &str, object: &str) -> Vec<PathBuf> {
        let mut found = Vec::new();
        collect_parts(&self.entry(drive, bucket, object), &mut found);
        found.sort();
        found
    }

    /// Does the damage to the object on each of the drives; what is not there is left as it is. Whether anything changed.
    pub fn damage(&self, damage: Damage, drives: &[usize], bucket: &str, object: &str) -> bool {
        let mut changed = false;
        for &drive in drives {
            changed |= self.damage_one(damage, drive, bucket, object);
        }
        changed
    }

    fn damage_one(&self, damage: Damage, drive: usize, bucket: &str, object: &str) -> bool {
        let meta = self.meta(drive, bucket, object);
        match damage {
            Damage::CutMeta => rewrite(&meta, |bytes| bytes.truncate(10)),
            Damage::GarbleMeta => rewrite(&meta, |bytes| *bytes = b"this is not the metadata of an object".to_vec()),
            Damage::AppendToMeta => rewrite(&meta, |bytes| bytes.extend_from_slice(b"\xde\xad\xbe\xef trailing bytes")),
            Damage::RemoveMeta => std::fs::remove_file(&meta).is_ok(),
            Damage::RemoveEntry => std::fs::remove_dir_all(self.entry(drive, bucket, object)).is_ok(),
            Damage::RemoveParts => self.parts(drive, bucket, object).iter().fold(false, |changed, part| std::fs::remove_file(part).is_ok() || changed),
            Damage::FlipPartBytes => self.parts(drive, bucket, object).iter().fold(false, |changed, part| rewrite(part, |bytes| flip_middle(bytes)) || changed),
            Damage::CutParts => self.parts(drive, bucket, object).iter().fold(false, |changed, part| rewrite(part, |bytes| bytes.truncate(bytes.len() / 10)) || changed),
        }
    }

    /// The entries of every object under the bucket on a drive, as paths relative to the bucket (the objects that have an
    /// `xl.meta`, nothing for a directory that only holds other objects).
    pub fn objects(&self, drive: usize, bucket: &str) -> Vec<String> {
        let root = self.paths[drive].join(bucket);
        let mut found = Vec::new();
        collect_objects(&root, &root, &mut found);
        found.sort();
        found
    }

    /// Puts a file below the bucket on each of the drives (the directories are made): a legacy `xl.json`, a stray file, an
    /// `xl.meta` that was written by hand.
    pub fn plant(&self, drives: &[usize], bucket: &str, path: &str, bytes: &[u8]) {
        for &drive in drives {
            let file = self.paths[drive].join(bucket).join(path);
            if let Some(parent) = file.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(file, bytes);
        }
    }

    /// Does the damage to every object of the bucket on the drives.
    pub fn damage_all(&self, damage: Damage, drives: &[usize], bucket: &str) -> bool {
        let mut changed = false;
        for &drive in drives {
            for object in self.objects(drive, bucket) {
                changed |= self.damage_one(damage, drive, bucket, &object);
            }
        }
        changed
    }

    /// Keeps the entry of the object on the drives, to put it back after a newer write: the drive was left behind.
    pub fn snapshot(&self, drives: &[usize], bucket: &str, object: &str) -> Snapshot {
        let entries = drives.iter().map(|&drive| (self.entry(drive, bucket, object), read_tree(&self.entry(drive, bucket, object)))).collect();
        Snapshot { entries }
    }
}

/// What is done to the blocks of a listing cache that the drives hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheDamage {
    /// The block files are gone.
    Remove,
    /// The block files are replaced by bytes that are no block.
    Garble,
    /// The block files are cut to a tenth of their size.
    Cut,
}

impl Drives {
    /// The files of the listing caches on a drive: everything below a `.metacache` directory.
    pub fn cache_files(&self, drive: usize) -> Vec<PathBuf> {
        let mut found = Vec::new();
        collect_cache_files(&self.paths[drive], false, &mut found);
        found.sort();
        found
    }

    /// Does the damage to the cache files on each of the drives; whether anything changed.
    pub fn damage_cache(&self, damage: CacheDamage, drives: &[usize]) -> bool {
        let mut changed = false;
        for &drive in drives {
            for file in self.cache_files(drive) {
                changed |= match damage {
                    CacheDamage::Remove => std::fs::remove_file(&file).is_ok(),
                    CacheDamage::Garble => rewrite(&file, |bytes| *bytes = b"not a block of a listing".to_vec()),
                    CacheDamage::Cut => rewrite(&file, |bytes| bytes.truncate(bytes.len() / 10)),
                };
            }
        }
        changed
    }
}

fn collect_cache_files(directory: &Path, inside: bool, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(directory).into_iter().flatten().flatten() {
        let path = entry.path();
        let in_cache = inside || entry.file_name() == ".metacache";
        if path.is_dir() {
            collect_cache_files(&path, in_cache, found);
        } else if in_cache {
            found.push(path);
        }
    }
}

/// What a drive held for an object at one moment.
pub struct Snapshot {
    entries: Vec<(PathBuf, Vec<(PathBuf, Vec<u8>)>)>,
}

impl Snapshot {
    /// The entries are what they were: the drives forget the writes since.
    pub fn restore(&self) {
        for (entry, files) in &self.entries {
            let _ = std::fs::remove_dir_all(entry);
            for (path, bytes) in files {
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let _ = std::fs::write(path, bytes);
            }
        }
    }
}

fn rewrite(path: &Path, change: impl FnOnce(&mut Vec<u8>)) -> bool {
    let Ok(mut bytes) = std::fs::read(path) else { return false };
    change(&mut bytes);
    std::fs::write(path, bytes).is_ok()
}

fn flip_middle(bytes: &mut [u8]) {
    if let Some(byte) = bytes.get_mut(bytes.len() / 2) {
        *byte ^= 0xff;
    }
}

fn collect_parts(directory: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(directory).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_parts(&path, found);
        } else if entry.file_name().to_string_lossy().starts_with("part.") {
            found.push(path);
        }
    }
}

fn collect_objects(root: &Path, directory: &Path, found: &mut Vec<String>) {
    if directory.join("xl.meta").exists() {
        found.push(directory.strip_prefix(root).unwrap_or(directory).to_string_lossy().replace('\\', "/"));
    }
    for entry in std::fs::read_dir(directory).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() && !directory.join("xl.meta").exists() {
            collect_objects(root, &path, found);
        }
    }
}

fn read_tree(directory: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(directory).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files.extend(read_tree(&path));
        } else if let Ok(bytes) = std::fs::read(&path) {
            files.push((path, bytes));
        }
    }
    files
}
