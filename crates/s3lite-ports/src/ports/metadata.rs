use s3lite_stored_model::{Journal, MetadataError, Removal, Version, VersionEntry, VersionId};

pub trait MetadataFormat: Send + Sync {
    fn decode(&self, record: &[u8]) -> Result<Journal, MetadataError>;

    fn encode(&self, journal: &Journal) -> Result<Vec<u8>, MetadataError>;

    fn seal(&self, version: Version, writer_stamp: u64) -> Result<VersionEntry, MetadataError>;

    fn add(&self, journal: &mut Journal, entry: VersionEntry) -> Result<(), MetadataError>;

    fn remove(&self, journal: &mut Journal, id: VersionId) -> Option<Removal>;

    fn inline_shard<'journal>(&self, journal: &'journal Journal, id: VersionId) -> Option<&'journal [u8]>;

    fn set_inline_shard(&self, journal: &mut Journal, id: VersionId, shard: Vec<u8>);

    fn remember_remote(
        &self,
        replaced: &Version,
        free_id: VersionId,
        writer_stamp: u64,
    ) -> Result<Option<VersionEntry>, MetadataError>;
}
