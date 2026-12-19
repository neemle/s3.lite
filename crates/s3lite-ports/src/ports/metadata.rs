use s3lite_stored_model::{InlineData, Journal, MergeRule, MetadataError, Removal, Revision, StoredRecord, Version, VersionEntry, VersionId};
use s3lite_types::cmd::{FileInfo, FileInfoRequest, FileInfoVersions};

/// Why the versions of a record cannot be listed: the record cannot be loaded, or a version of it cannot be read.
#[derive(Debug)]
pub enum VersionsFailure {
    Load(anyhow::Error),
    List(anyhow::Error),
}

impl VersionsFailure {
    pub fn into_error(self) -> anyhow::Error {
        match self {
            Self::Load(error) | Self::List(error) => error,
        }
    }
}

/// What is left of a record after versions were deleted from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deleted {
    /// The record without the versions; none when no version is left, which is no record to keep.
    pub record: Option<Vec<u8>>,
    /// The data directories the deleted versions left behind, in the order the versions were deleted.
    pub data_dirs: Vec<String>,
}

/// A record after a version was renamed into place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Renamed {
    pub record: Vec<u8>,
    /// The data directory of the version that was replaced and is no longer held by any version, empty when there is none
    /// to hand back.
    pub old_data_dir: String,
    /// How many versions the record holds.
    pub versions: usize,
}

pub trait MetadataFormat: Send + Sync {
    fn decode(&self, record: &[u8]) -> Result<Journal, MetadataError>;

    fn encode(&self, journal: &Journal) -> Result<Vec<u8>, MetadataError>;

    fn seal(&self, version: Version, writer_stamp: u64) -> Result<VersionEntry, MetadataError>;

    fn add(&self, journal: &mut Journal, entry: VersionEntry) -> Result<(), MetadataError>;

    fn remove(&self, journal: &mut Journal, id: VersionId) -> Result<Option<Removal>, MetadataError>;

    fn merge(&self, lists: &[&[VersionEntry]], rule: MergeRule) -> Vec<VersionEntry>;

    /// The revision of the version the entry holds, as the quorum of a read tells the versions of one object apart.
    fn revision(&self, entry: &VersionEntry) -> Revision;

    /// The revisions of the versions of a record, in the order of the record, as the quorum of a read tells them apart. The
    /// server hashes the bytes of a version as the form of the bodies of its record says (the times of a delete marker of
    /// the first forms are read as UTC again), which only the record knows: use this where the record is at hand.
    fn revisions(&self, record: &[u8]) -> Result<Vec<Revision>, MetadataError>;

    fn inline_shard<'journal>(&self, journal: &'journal Journal, id: VersionId) -> Option<&'journal [u8]>;

    fn set_inline_shard(&self, journal: &mut Journal, id: VersionId, shard: Vec<u8>);

    /// Puts back the entries of `held` that the journal has lost and a version of it still reads by any lookup it makes
    /// (under its id, or through its data directory). Call it after a version was removed or replaced, with the inline
    /// entries the journal had before: whether a shard goes with a version is told by the codec and nothing else. The
    /// version `ignoring` does not count as a reader: it is the one that was replaced, or that lost its data.
    fn keep_readable_inline(&self, journal: &mut Journal, held: &[InlineData], ignoring: Option<VersionId>);

    /// Refuses a write of the version `id` that replaces the shard under its id while another version reads that shard
    /// and the write does not keep its bytes (`incoming` are the bytes the write carries).
    fn protect_readers(&self, journal: &Journal, id: VersionId, incoming: Option<&[u8]>) -> Result<(), MetadataError>;

    fn remember_remote(
        &self,
        replaced: &Version,
        free_id: VersionId,
        writer_stamp: u64,
    ) -> Result<Option<VersionEntry>, MetadataError>;

    /// The record as the server holds it after loading it, with the words of the server for one it refuses.
    fn read_stored(&self, record: &[u8]) -> Result<StoredRecord, MetadataError>;

    /// The names of the data the versions hold on a drive: data directories and keys of inline data.
    fn stored_names(&self, record: &StoredRecord) -> Result<Vec<String>, MetadataError>;

    /// The record without the inline entries that none of `names` names, when that drops any.
    fn drop_unreferenced(&self, record: &StoredRecord, names: &[String]) -> Option<Vec<u8>>;

    /// The version a read asks for as the server answers it, with its errors; `data` asks for its inline data too.
    fn file_info(&self, record: &[u8], request: &FileInfoRequest<'_>, data: bool) -> anyhow::Result<FileInfo>;

    /// Every version of the record with its parts as asked for, newest first, as the server lists them; a record that
    /// holds none lists as one delete marker of the epoch.
    fn all_versions(
        &self,
        record: &[u8],
        volume: &str,
        path: &str,
        all_parts: bool,
    ) -> anyhow::Result<FileInfoVersions>;

    /// The versions of the record, the free versions of tiered data apart from them unless `incl_free_versions`.
    fn file_info_versions(
        &self,
        record: &[u8],
        volume: &str,
        path: &str,
        incl_free_versions: bool,
    ) -> anyhow::Result<FileInfoVersions>;

    /// The versions of a record loaded as the server loads it, with the phase that failed; none for a record without any.
    fn list_versions(
        &self,
        record: &[u8],
        volume: &str,
        path: &str,
        all_parts: bool,
    ) -> Result<Vec<FileInfo>, VersionsFailure>;

    /// Whether an entry of a listing holds a delete marker as its latest version; true for one that cannot be read.
    fn latest_is_delete_marker(&self, record: &[u8]) -> bool;

    /// Whether an entry of a listing holds free versions only; true for one that cannot be read.
    fn all_free_versions(&self, record: &[u8]) -> bool;

    /// Whether the walk of a drive counts the record as an object: it is indexed and shows a version.
    fn shows_in_listing(&self, record: &[u8]) -> bool;

    /// The record with the version `file_info` stands for added, as a write of the server does it: a version of the same
    /// id is replaced where it stands, its inline data is the data `file_info` carries, and the limit of versions of one
    /// object holds. An empty `record` starts a new one that holds the version alone; a `record` that cannot be loaded is
    /// refused, never replaced: what to do about it is the decision of the caller. Nothing is made when it fails.
    fn with_version(&self, record: &[u8], file_info: &FileInfo) -> anyhow::Result<Vec<u8>>;

    /// The record with the metadata and the modification time of the object version `file_info` names updated, as an
    /// update of the server does it. Nothing is made when it fails, and a record that cannot be loaded is no starting point.
    fn with_updated_metadata(&self, record: &[u8], file_info: &FileInfo) -> anyhow::Result<Vec<u8>>;

    /// The record with the versions the `file_infos` stand for deleted, one after the other, as the deletes of the server do
    /// them: the version is removed, or only changed where the delete asks to keep the state of a replication or a tier, the
    /// free version of tiered content is added, and the inline data of a removed version goes with it. A version that is not
    /// there is skipped when `skip_missing` is set and the delete leaves no marker of it. Nothing is made when it fails, and
    /// a record that cannot be loaded is no starting point.
    fn without_versions(&self, record: &[u8], file_infos: &[FileInfo], skip_missing: bool) -> anyhow::Result<Deleted>;

    /// The record with the version `file_info` stands for renamed into place, as the rename of the server does it: the free
    /// version that tracks the tiered content of the null version it replaces is added, the data of the version it replaces
    /// is dropped from the record unless another version holds it (when `healing`, the directory stays), and the version is
    /// added. An empty `record` starts a new one, and a `record` that cannot be loaded is refused: what to do about it is the
    /// decision of the caller. Nothing is made when it fails.
    fn with_renamed_version(&self, record: &[u8], file_info: &FileInfo, healing: bool) -> anyhow::Result<Renamed>;
}
