use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{Journal, VersionEntry};
use s3lite_v1_meta::drive_format;
pub use s3lite_types::cmd::{RevisionKey, version_revision};

// VersionQuorum derives the read quorum of the metadata of a version of one object on the drives of a set.
pub struct VersionQuorum<'a> {
    pub erasure: &'a ErasureObjects,
    pub ctx: &'a Ctx,
    pub object: ObjectRef<'a>,
    pub drive_count: usize,
}

impl VersionQuorum<'_> {
    // versionReadQuorum returns the read quorum of the metadata of ver, as
    // objectQuorumFromMeta derives it when all drives of the set hold it, or
    // more than the drives when its metadata cannot be read. No drive has an error.
    pub fn read_quorum(&self, ver: &XlMetaV2ShallowVersion, meta_v: u8) -> usize {
        let mut version = XlMetaV2Version::default();
        if version.unmarshal_v(meta_v, &ver.meta).is_err() {
            return self.unreadable();
        }
        match version.to_file_info(self.object.bucket, self.object.object, false) {
            Ok(file_info) => self.quorum_of(file_info),
            Err(_) => self.unreadable(),
        }
    }

    // The read quorum of the metadata of the version the entry holds, as for the version of a record of its own.
    pub fn entry_read_quorum(&self, entry: &VersionEntry) -> usize {
        let format = drive_format(XlMetaSettings::default());
        let record = format.encode(&Journal { versions: vec![entry.clone()], ..Default::default() });
        let listed = record.ok().and_then(|record| format.list_versions(&record, self.object.bucket, self.object.object, false).ok());
        match listed.and_then(|mut versions| versions.pop()) {
            Some(file_info) => self.quorum_of(file_info),
            None => self.unreadable(),
        }
    }

    fn unreadable(&self) -> usize {
        self.drive_count + 1
    }

    fn quorum_of(&self, file_info: FileInfo) -> usize {
        let metas = vec![file_info; self.drive_count];
        let mut errs: Vec<Option<Error>> = (0..self.drive_count).map(|_| None).collect();
        match object_quorum_from_meta(self.ctx, &metas, &mut errs, self.erasure.default_parity_count as i64) {
            Ok((read_quorum, _)) => read_quorum as usize,
            Err(_) => self.unreadable(),
        }
    }
}
