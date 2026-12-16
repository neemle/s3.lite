use s3lite_stored_model::{Journal, MergeRule, MetadataError, Removal, StoredRecord, Version, VersionEntry, VersionId};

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

    /// The record as it is stored, with the words of the server for one it refuses. None for a record of an older
    /// form, or one that is written again while it is loaded: that one stays with the caller.
    fn read_stored(&self, record: &[u8]) -> Result<Option<StoredRecord>, MetadataError>;

    /// The names of the data the versions hold on a drive: data directories and keys of inline data.
    fn stored_names(&self, record: &StoredRecord) -> Result<Vec<String>, MetadataError>;

    /// The record without the inline entries that none of `names` names, when that drops any.
    fn drop_unreferenced(&self, record: &StoredRecord, names: &[String]) -> Option<Vec<u8>>;
}
