use s3lite_ports::ports::metadata::{Deleted, MetadataFormat, Renamed, VersionsFailure};
use s3lite_ports::ports::oldest::OldestFormat;
use s3lite_stored_model::{InlineData, Journal, MergeRule, MetadataError, Removal, Revision, StoredRecord, Version, VersionEntry, VersionId};
use s3lite_types::cmd::{FileInfo, FileInfoRequest, FileInfoVersions};

use crate::naming::V1Naming;
use crate::rules::seal::Sealer;
use crate::{delete, rules, stored, wire, write};

#[derive(Debug, Clone)]
pub struct V1MetadataFormat {
    pub(crate) naming: V1Naming,
    pub(crate) max_versions: usize,
    clock: fn() -> i64,
    pub(crate) writer_stamp: u64,
}

impl V1MetadataFormat {
    pub fn new(naming: V1Naming, max_versions: usize, clock: fn() -> i64) -> Self {
        Self {
            naming,
            max_versions,
            clock,
            writer_stamp: 0,
        }
    }

    /// The release stamp the versions this codec writes carry.
    pub fn written_by(self, writer_stamp: u64) -> Self {
        Self { writer_stamp, ..self }
    }

    pub(crate) fn sealer(&self) -> Sealer<'_> {
        Sealer {
            naming: &self.naming,
            now_ns: (self.clock)(),
        }
    }
}

impl OldestFormat for V1MetadataFormat {
    fn convert(&self, text: &[u8], converted: bool) -> Result<Journal, MetadataError> {
        crate::oldest::convert(&self.sealer(), text, converted)
    }
}

impl MetadataFormat for V1MetadataFormat {
    fn decode(&self, record: &[u8]) -> Result<Journal, MetadataError> {
        wire::container::decode(&self.sealer(), record)
    }

    fn encode(&self, journal: &Journal) -> Result<Vec<u8>, MetadataError> {
        Ok(wire::container::encode(&self.naming, journal))
    }

    fn seal(&self, version: Version, writer_stamp: u64) -> Result<VersionEntry, MetadataError> {
        self.sealer().seal(version, writer_stamp)
    }

    fn add(&self, journal: &mut Journal, entry: VersionEntry) -> Result<(), MetadataError> {
        rules::order::add(journal, entry, self.max_versions)
    }

    fn remove(&self, journal: &mut Journal, id: VersionId) -> Result<Option<Removal>, MetadataError> {
        rules::order::remove(journal, id)
    }

    fn revision(&self, entry: &VersionEntry) -> Revision {
        wire::revision::of(&self.naming, entry)
    }

    fn revisions(&self, record: &[u8]) -> Result<Vec<Revision>, MetadataError> {
        let (journal, held) = wire::container::decode_bodied(&self.sealer(), record)?;
        Ok(journal.versions.iter().map(|entry| wire::revision::of_loaded(&self.naming, entry, held)).collect())
    }

    fn merge(&self, lists: &[&[VersionEntry]], rule: MergeRule) -> Vec<VersionEntry> {
        rules::merge::merge(lists, rule)
    }

    fn inline_shard<'journal>(&self, journal: &'journal Journal, id: VersionId) -> Option<&'journal [u8]> {
        rules::inline::shard(journal, id)
    }

    fn set_inline_shard(&self, journal: &mut Journal, id: VersionId, shard: Vec<u8>) {
        rules::inline::set_shard(journal, id, shard);
    }

    fn keep_readable_inline(&self, journal: &mut Journal, held: &[InlineData], ignoring: Option<VersionId>) {
        rules::inline::restored(journal, held, ignoring);
    }

    fn protect_readers(&self, journal: &Journal, id: VersionId, incoming: Option<&[u8]>) -> Result<(), MetadataError> {
        if rules::inline::guarded(journal, &rules::inline::id_key(id), Some(id), incoming) {
            return Err(MetadataError::Invalid("a shard another version reads"));
        }
        Ok(())
    }

    fn remember_remote(
        &self,
        replaced: &Version,
        free_id: VersionId,
        writer_stamp: u64,
    ) -> Result<Option<VersionEntry>, MetadataError> {
        rules::free::remember(&self.naming, replaced, free_id)
            .map(|marker| self.sealer().seal(marker, writer_stamp))
            .transpose()
    }

    fn read_stored(&self, record: &[u8]) -> Result<StoredRecord, MetadataError> {
        stored::read(&self.naming, record)
    }

    fn stored_names(&self, record: &StoredRecord) -> Result<Vec<String>, MetadataError> {
        stored::names(record, self.naming.legacy_section())
    }

    fn drop_unreferenced(&self, record: &StoredRecord, names: &[String]) -> Option<Vec<u8>> {
        stored::without_unreferenced(record, names)
    }

    fn file_info(&self, record: &[u8], request: &FileInfoRequest<'_>, data: bool) -> anyhow::Result<FileInfo> {
        stored::file_info(&self.naming, record, request, data)
    }

    fn all_versions(
        &self,
        record: &[u8],
        volume: &str,
        path: &str,
        all_parts: bool,
    ) -> anyhow::Result<FileInfoVersions> {
        stored::all_versions(&self.naming, record, volume, path, all_parts)
    }

    fn file_info_versions(
        &self,
        record: &[u8],
        volume: &str,
        path: &str,
        incl_free_versions: bool,
    ) -> anyhow::Result<FileInfoVersions> {
        stored::file_info_versions(&self.naming, record, volume, path, incl_free_versions)
    }

    fn list_versions(
        &self,
        record: &[u8],
        volume: &str,
        path: &str,
        all_parts: bool,
    ) -> Result<Vec<FileInfo>, VersionsFailure> {
        stored::listed(&self.naming, record, volume, path, all_parts)
    }

    fn latest_is_delete_marker(&self, record: &[u8]) -> bool {
        stored::latest_is_delete_marker(&self.naming, record)
    }

    fn all_free_versions(&self, record: &[u8]) -> bool {
        stored::all_free_versions(&self.naming, record)
    }

    fn shows_in_listing(&self, record: &[u8]) -> bool {
        stored::shows_in_listing(record)
    }

    fn with_version(&self, record: &[u8], file_info: &FileInfo) -> anyhow::Result<Vec<u8>> {
        write::with_version(self, record, file_info)
    }

    fn with_updated_metadata(&self, record: &[u8], file_info: &FileInfo) -> anyhow::Result<Vec<u8>> {
        write::with_updated_metadata(self, record, file_info)
    }

    fn without_versions(&self, record: &[u8], file_infos: &[FileInfo], skip_missing: bool) -> anyhow::Result<Deleted> {
        delete::without_versions(self, record, file_infos, skip_missing)
    }

    fn with_renamed_version(&self, record: &[u8], file_info: &FileInfo, healing: bool) -> anyhow::Result<Renamed> {
        delete::with_renamed_version(self, record, file_info, healing)
    }
}
