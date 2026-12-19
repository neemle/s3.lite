use super::Fuse;
use s3lite_ports::ports::metadata::{Deleted, MetadataFormat, Renamed, VersionsFailure};
use s3lite_stored_model::{
    DataDirectory, DeleteMarker, InlineData, Journal, Listed, MergeRule, MetadataError, Removal, Revision, StoredRecord,
    Version, VersionEntry, VersionFlags, VersionId,
};
use s3lite_types::cmd::{FileInfo, FileInfoRequest, FileInfoVersions};
use std::sync::Mutex;

pub const TRANSITION: &[u8] = b"x-test-internal-transition-status";
pub const MOST_VERSIONS: usize = 8;

/// As the real codec flags it: data moved away is on the drive only while a restored copy is.
fn on_drive(version: &Version) -> bool {
    let moved = version.system().iter().any(|(key, value)| key == TRANSITION && value == b"complete");
    let restored = match version {
        Version::Object(object) => object.user.iter().flatten().any(|(key, _)| key == b"x-amz-restore"),
        _ => false,
    };
    !moved || restored
}

pub fn entry_of(version: Version, writer_stamp: u64) -> VersionEntry {
    let free = version.system().iter().any(|(key, _)| key == b"free");
    VersionEntry {
        listed: Listed::of(&version),
        fingerprint: [0; 4],
        flags: VersionFlags {
            free_version: free,
            data_on_drive: on_drive(&version),
            inline_data: version.system().iter().any(|(key, _)| key.ends_with(b"inline-data")),
            unknown: 0,
        },
        shards: Default::default(),
        writer_stamp,
        carried: None,
        version,
    }
}

/// Records are kept in memory and named by their number.
pub struct FakeMetadata {
    fuse: Fuse,
    records: Mutex<Vec<Journal>>,
}

impl FakeMetadata {
    pub fn new(fuse: Fuse) -> Self {
        Self {
            fuse,
            records: Mutex::new(Vec::new()),
        }
    }

    fn check(&self, error: MetadataError) -> Result<(), MetadataError> {
        if self.fuse.blows() {
            return Err(error);
        }
        Ok(())
    }
}

impl MetadataFormat for FakeMetadata {
    fn decode(&self, record: &[u8]) -> Result<Journal, MetadataError> {
        self.check(MetadataError::OlderForm)?;
        let Some(rest) = record.strip_prefix(b"XL") else {
            return Err(MetadataError::Unrecognized);
        };
        let number = std::str::from_utf8(rest).ok();
        let number = number.and_then(|number| number.parse::<usize>().ok());
        let records = self.records.lock().unwrap();
        let journal = number.and_then(|number| records.get(number).cloned());
        journal.ok_or(MetadataError::Corrupt("fake"))
    }

    fn encode(&self, journal: &Journal) -> Result<Vec<u8>, MetadataError> {
        self.check(MetadataError::Invalid("fuse"))?;
        let mut records = self.records.lock().unwrap();
        records.push(journal.clone());
        Ok(format!("XL{}", records.len() - 1).into_bytes())
    }

    fn seal(&self, version: Version, writer_stamp: u64) -> Result<VersionEntry, MetadataError> {
        self.check(MetadataError::Invalid("fuse"))?;
        Ok(entry_of(version, writer_stamp))
    }

    fn add(&self, journal: &mut Journal, entry: VersionEntry) -> Result<(), MetadataError> {
        self.check(MetadataError::TooManyVersions)?;
        let id = entry.listed.id;
        if let Some(at) = journal.versions.iter().position(|old| old.listed.id == id) {
            if journal.versions[at].version.data_dir() != entry.version.data_dir() {
                journal.inline.retain(|item| item.key != id.0);
            }
            journal.versions[at] = entry;
            return Ok(());
        }
        if journal.versions.len() >= MOST_VERSIONS {
            return Err(MetadataError::TooManyVersions);
        }
        let newer = entry.listed.modified_ns;
        let at = journal.versions.iter().position(|old| old.listed.modified_ns <= newer);
        journal.versions.insert(at.unwrap_or(journal.versions.len()), entry);
        Ok(())
    }

    fn remove(&self, journal: &mut Journal, id: VersionId) -> Result<Option<Removal>, MetadataError> {
        self.check(MetadataError::Corrupt("fuse"))?;
        let Some(at) = journal.versions.iter().position(|old| old.listed.id == id) else {
            return Ok(None);
        };
        let entry = journal.versions.remove(at);
        journal.inline.retain(|item| item.key != id.0);
        Ok(Some(Removal {
            entry,
            unreferenced_data_dir: None,
        }))
    }

    fn merge(&self, _: &[&[VersionEntry]], _: MergeRule) -> Vec<VersionEntry> {
        Vec::new()
    }

    fn inline_shard<'journal>(&self, journal: &'journal Journal, id: VersionId) -> Option<&'journal [u8]> {
        let under = |key: [u8; 16]| journal.inline.iter().find(|item| item.key == key);
        let item = under(id.0).or_else(|| match journal.find(id)?.version.data_dir()? {
            DataDirectory::Id(data) => under(data.0),
            DataDirectory::Named(_) => None,
        });
        item.map(|item| item.shard.as_slice())
    }

    fn set_inline_shard(&self, journal: &mut Journal, id: VersionId, shard: Vec<u8>) {
        let key = id.0.to_vec();
        journal.inline.retain(|item| item.key != key);
        journal.inline.push(InlineData { key, shard });
    }

    fn keep_readable_inline(&self, journal: &mut Journal, held: &[InlineData], ignoring: Option<VersionId>) {
        for item in held {
            let lost = !journal.inline.iter().any(|kept| kept.key == item.key);
            let readers = journal.versions.iter().filter(|entry| Some(entry.listed.id) != ignoring);
            if lost && readers.into_iter().any(|entry| reads(journal, entry, &item.key)) {
                journal.inline.push(item.clone());
            }
        }
    }

    fn protect_readers(&self, journal: &Journal, id: VersionId, incoming: Option<&[u8]>) -> Result<(), MetadataError> {
        let held = journal.inline.iter().find(|item| item.key == id.0).filter(|item| !item.shard.is_empty());
        let read = journal.versions.iter().filter(|entry| entry.listed.id != id).any(|entry| reads(journal, entry, &id.0));
        match held {
            Some(held) if read && incoming != Some(held.shard.as_slice()) => Err(MetadataError::Invalid("readers")),
            _ => Ok(()),
        }
    }

    fn remember_remote(
        &self,
        replaced: &Version,
        free_id: VersionId,
        writer_stamp: u64,
    ) -> Result<Option<VersionEntry>, MetadataError> {
        self.check(MetadataError::Invalid("fuse"))?;
        let moved = replaced.system().iter().any(|(key, value)| key == TRANSITION && value == b"complete");
        if !moved {
            return Ok(None);
        }
        let mut marker = DeleteMarker::new(free_id, replaced.modified_ns());
        marker.system = Some(vec![(b"free".to_vec(), Vec::new())]);
        Ok(Some(entry_of(Version::DeleteMarker(marker), writer_stamp)))
    }

    fn revisions(&self, record: &[u8]) -> Result<Vec<Revision>, MetadataError> {
        let journal = self.decode(record)?;
        Ok(journal.versions.iter().map(|entry| self.revision(entry)).collect())
    }

    fn revision(&self, entry: &VersionEntry) -> Revision {
        Revision {
            id: entry.listed.id,
            modified_ns: entry.listed.modified_ns,
            kind: 0,
            fingerprint: entry.fingerprint,
            flags: 0,
            shards: Default::default(),
            digest: [0; 32],
        }
    }

    fn read_stored(&self, _: &[u8]) -> Result<StoredRecord, MetadataError> {
        Err(MetadataError::Invalid("unused"))
    }

    fn stored_names(&self, _: &StoredRecord) -> Result<Vec<String>, MetadataError> {
        Err(MetadataError::Invalid("unused"))
    }

    fn drop_unreferenced(&self, _: &StoredRecord, _: &[String]) -> Option<Vec<u8>> {
        None
    }

    fn file_info(&self, _: &[u8], _: &FileInfoRequest<'_>, _: bool) -> anyhow::Result<FileInfo> {
        Err(anyhow::anyhow!("unused"))
    }

    fn all_versions(&self, _: &[u8], _: &str, _: &str, _: bool) -> anyhow::Result<FileInfoVersions> {
        Err(anyhow::anyhow!("unused"))
    }

    fn file_info_versions(&self, _: &[u8], _: &str, _: &str, _: bool) -> anyhow::Result<FileInfoVersions> {
        Err(anyhow::anyhow!("unused"))
    }

    fn list_versions(&self, _: &[u8], _: &str, _: &str, _: bool) -> Result<Vec<FileInfo>, VersionsFailure> {
        Err(VersionsFailure::Load(anyhow::anyhow!("unused")))
    }

    fn latest_is_delete_marker(&self, _: &[u8]) -> bool {
        false
    }

    fn all_free_versions(&self, _: &[u8]) -> bool {
        false
    }

    fn shows_in_listing(&self, _: &[u8]) -> bool {
        false
    }

    fn with_version(&self, _: &[u8], _: &FileInfo) -> anyhow::Result<Vec<u8>> {
        Err(anyhow::anyhow!("unused"))
    }

    fn with_updated_metadata(&self, _: &[u8], _: &FileInfo) -> anyhow::Result<Vec<u8>> {
        Err(anyhow::anyhow!("unused"))
    }

    fn without_versions(&self, _: &[u8], _: &[FileInfo], _: bool) -> anyhow::Result<Deleted> {
        Err(anyhow::anyhow!("unused"))
    }

    fn with_renamed_version(&self, _: &[u8], _: &FileInfo, _: bool) -> anyhow::Result<Renamed> {
        Err(anyhow::anyhow!("unused"))
    }
}

/// Whether the version reads the entry under the key: by its id, or through its data directory when it has no entry.
fn reads(journal: &Journal, entry: &VersionEntry, key: &[u8]) -> bool {
    let own = journal.inline.iter().any(|item| item.key == entry.listed.id.0);
    let through = matches!(entry.version.data_dir(), Some(DataDirectory::Id(data)) if data.0 == key);
    entry.listed.id.0 == key || (through && !own)
}
