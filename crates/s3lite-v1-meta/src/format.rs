use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{Journal, MergeRule, MetadataError, Removal, Version, VersionEntry, VersionId};

use crate::naming::V1Naming;
use crate::rules::seal::Sealer;
use crate::{rules, wire};

#[derive(Debug, Clone)]
pub struct V1MetadataFormat {
    naming: V1Naming,
    max_versions: usize,
    clock: fn() -> i64,
}

impl V1MetadataFormat {
    pub fn new(naming: V1Naming, max_versions: usize, clock: fn() -> i64) -> Self {
        Self {
            naming,
            max_versions,
            clock,
        }
    }

    fn sealer(&self) -> Sealer<'_> {
        Sealer {
            naming: &self.naming,
            now_ns: (self.clock)(),
        }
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

    fn merge(&self, lists: &[&[VersionEntry]], rule: MergeRule) -> Vec<VersionEntry> {
        rules::merge::merge(lists, rule)
    }

    fn inline_shard<'journal>(&self, journal: &'journal Journal, id: VersionId) -> Option<&'journal [u8]> {
        rules::inline::shard(journal, id)
    }

    fn set_inline_shard(&self, journal: &mut Journal, id: VersionId, shard: Vec<u8>) {
        rules::inline::set_shard(journal, id, shard);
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

    fn decode_written(&self, record: &[u8]) -> Option<(Journal, Vec<Vec<u8>>)> {
        let journal = self.decode(record).ok()?;
        let names = rules::referenced::data(&journal)?;
        let same = self.encode(&journal).is_ok_and(|written| written == record);
        same.then_some((journal, names))
    }
}
