use crate::version::{DataDirId, Fingerprint, Version, VersionId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VersionFlags {
    pub free_version: bool,
    pub data_on_drive: bool,
    pub inline_data: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionEntry {
    pub version: Version,
    pub fingerprint: Fingerprint,
    pub flags: VersionFlags,
    pub writer_stamp: u64,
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
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Removal {
    pub entry: VersionEntry,
    pub unreferenced_data_dir: Option<DataDirId>,
}

impl Journal {
    pub fn find(&self, id: VersionId) -> Option<&VersionEntry> {
        self.versions.iter().find(|entry| entry.version.id() == id)
    }
}
