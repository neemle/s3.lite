use s3lite_stored_model::{Journal, MergeRule, MetadataError, Removal, Version, VersionEntry, VersionId};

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

    /// The journal of a record that is byte for byte what this format writes, and the names of the data its versions
    /// hold on a drive (data directories and keys of inline data). None for every other record.
    fn decode_written(&self, record: &[u8]) -> Option<(Journal, Vec<Vec<u8>>)>;
}
