use s3lite_stored_model::{Journal, MergeRule, MetadataError, Removal, StoredRecord, Version, VersionEntry, VersionId};
use s3lite_types::cmd::{FileInfo, FileInfoRequest};

pub trait MetadataFormat: Send + Sync {
    fn decode(&self, record: &[u8]) -> Result<Journal, MetadataError>;

    fn encode(&self, journal: &Journal) -> Result<Vec<u8>, MetadataError>;

    fn seal(&self, version: Version, writer_stamp: u64) -> Result<VersionEntry, MetadataError>;

    fn add(&self, journal: &mut Journal, entry: VersionEntry) -> Result<(), MetadataError>;

    fn remove(&self, journal: &mut Journal, id: VersionId) -> Result<Option<Removal>, MetadataError>;

    fn merge(&self, lists: &[&[VersionEntry]], rule: MergeRule) -> Vec<VersionEntry>;

    fn inline_shard<'journal>(&self, journal: &'journal Journal, id: VersionId) -> Option<&'journal [u8]>;

    fn set_inline_shard(&self, journal: &mut Journal, id: VersionId, shard: Vec<u8>);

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
}
