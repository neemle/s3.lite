//! What is asked of one drive and what it answers, as values no on-disk format owns.

use crate::version::{DataDirId, DeleteMarker, Version, VersionId};
use std::time::SystemTime;

/// A volume and a `/`-separated path inside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Location<'name> {
    pub volume: &'name str,
    pub path: &'name str,
}

impl<'name> Location<'name> {
    pub fn new(volume: &'name str, path: &'name str) -> Self {
        Self { volume, path }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeInfo {
    pub name: String,
    pub created: Option<SystemTime>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileStat {
    pub name: String,
    pub size: u64,
    pub directory: bool,
    pub mode: u32,
    pub modified: Option<SystemTime>,
}

/// The writes committed and versions removed on a drive since it was formatted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DriveCounters {
    pub writes: u64,
    pub deletes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Removing {
    pub recursive: bool,
    /// The trash entry is purged in the call instead of later.
    pub immediate: bool,
}

/// One version of a record, and its place among the versions that are not free versions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadVersion {
    pub version: Version,
    /// The drive's shard of the data, when asked for and small enough to come with the record.
    pub data: Option<Vec<u8>>,
    pub latest: bool,
    pub versions: usize,
    pub successor_modified_ns: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewVersion {
    pub version: Version,
    pub inline: Option<Vec<u8>>,
    /// The first write of a record known to be new: it is written in place, not by rename.
    pub first: bool,
}

/// A staged upload directory and the object it is committed into.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadCommit<'name> {
    pub staged: Location<'name>,
    pub object: Location<'name>,
    pub version: Version,
    pub inline: Option<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Deletion {
    /// Removes a version. `restore` names a replaced data directory whose record copy comes back when nothing else
    /// remains, which takes an upload commit back.
    Remove { id: VersionId, restore: Option<DataDirId> },
    /// Adds a delete marker; `create` allows it for an object without a record.
    Mark { marker: DeleteMarker, create: bool },
    /// Ends the restored copy of a version whose data was moved to a tier: its restore headers and its local data go,
    /// the version stays.
    ExpireRestored { id: VersionId },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectDeletions {
    pub path: String,
    pub deletions: Vec<Deletion>,
}

/// The answer for one part, with the codes servers exchange.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartState {
    Unknown = 0,
    Sound = 1,
    DriveNotFound = 2,
    VolumeNotFound = 3,
    FileNotFound = 4,
    FileCorrupt = 5,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WalkRequest {
    pub volume: String,
    /// The directory walked; empty for the whole volume.
    pub base: String,
    pub recursive: bool,
    /// Applies to the names directly in the base.
    pub filter_prefix: String,
    /// The reported name to start from; empty for the beginning.
    pub forward_to: String,
    /// The number of objects with a visible version after which the walk ends; 0 for no limit.
    pub limit: usize,
    pub report_not_found: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WalkKind {
    Object,
    FolderObject,
    Prefix,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WalkEntry {
    pub name: String,
    pub kind: WalkKind,
    /// The record without inline data; empty for a prefix.
    pub record: Vec<u8>,
}
