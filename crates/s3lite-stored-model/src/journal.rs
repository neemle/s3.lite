use crate::version::{DataDirectory, Fingerprint, Version, VersionId, VersionKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VersionFlags {
    pub free_version: bool,
    pub data_on_drive: bool,
    pub inline_data: bool,
    /// The bits of the stored flags that no rule here knows: a record that has them keeps them when it is written again.
    pub unknown: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ShardCounts {
    pub parity: u8,
    pub data: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Listed {
    pub id: VersionId,
    pub modified_ns: i64,
    pub kind: VersionKind,
}

impl Listed {
    pub fn of(version: &Version) -> Self {
        Self {
            id: version.id(),
            modified_ns: version.modified_ns(),
            kind: version.kind(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionEntry {
    pub version: Version,
    pub listed: Listed,
    pub fingerprint: Fingerprint,
    pub flags: VersionFlags,
    pub shards: ShardCounts,
    pub writer_stamp: u64,
    pub carried: Option<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineData {
    pub key: Vec<u8>,
    pub shard: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Journal {
    pub versions: Vec<VersionEntry>,
    pub inline: Vec<InlineData>,
    pub inline_tail: Vec<u8>,
}

impl Journal {
    pub fn find(&self, id: VersionId) -> Option<&VersionEntry> {
        self.versions.iter().find(|entry| entry.listed.id == id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Removal {
    pub entry: VersionEntry,
    pub unreferenced_data_dir: Option<DataDirectory>,
}
